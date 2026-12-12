// SPDX-License-Identifier: GPL-3.0-or-later
//! S4 task 5c: the server's network input. A scripted client (S3's sign-on machine) first connects honestly over
//! the memory transport, so the input reaches the in-band code; then the input interleaves raw datagrams from the
//! client's address and from strangers, arbitrary payloads inside the client's own netchan (unreliable and
//! reliable, so they reach the `clc` decoder, the sign-on machine and `client_move`), and clock jumps (timeouts,
//! challenge windows). Invariants: no panic, bounded output, and the engine stays consistent (its state hash is
//! computable after every frame).
#![no_main]
use csrs_delta::Tables;
use csrs_engine::net::{MemoryTransport, NetServer, Peer};
use csrs_engine::time::HostTimer;
use csrs_engine::{Engine, Settings};
use csrs_game::{ClientId, NativeStore};
use csrs_game_synth::Synth;
use csrs_netchan::chan::{BlockSizes, Config as ChanConfig, Netchan, Sock, DEFAULT_SEQUENCE_WINDOW};
use csrs_netchan::packet::{self, Class};
use csrs_netchan::random::Scripted;
use csrs_signon::client::{Client, Config, Out};
use csrs_signon::oob::ServerOob;
use libfuzzer_sys::fuzz_target;

const DELTA_LST: &[u8] = include_bytes!("../../crates/csrs-delta/tests/fixtures/synthetic-delta.lst");
const SIZES: BlockSizes = BlockSizes { frag: 1400, split: 0, unreliable: 1400 };

fn chunk<'a>(it: &mut &'a [u8]) -> &'a [u8] {
    let Some((&n, rest)) = it.split_first() else { return &[] };
    let n = (n as usize).min(rest.len());
    let (a, b) = rest.split_at(n);
    *it = b;
    a
}

fn byte(it: &mut &[u8]) -> u8 {
    let Some((&b, rest)) = it.split_first() else { return 0 };
    *it = rest;
    b
}

fn map() -> Vec<u8> {
    let mut b = csrs_bsp::testkit::Builder::minimal();
    b.entities = br#"{ "classname" "worldspawn" }"#.to_vec();
    while b.entities.len() < 40 {
        b.entities.push(b'\n');
    }
    b.entities.push(0);
    b.bytes()
}

struct Rig {
    e: Engine<NativeStore>,
    g: Synth,
    net: NetServer,
    tr: MemoryTransport,
    timer: HostTimer,
    now: f64,
    chan: Option<Netchan>,
}

impl Rig {
    fn frame(&mut self) {
        self.now += 0.0100001;
        if let Some(f) = self.timer.poll(self.now) {
            self.net.frame(&mut self.e, &mut self.g, &mut self.tr, f);
            let _ = self.e.state_hash();
        }
    }
    /// The server's answers: out of band to `oob`, in band through the client's netchan (keeps acks moving).
    fn drain(&mut self, oob: &mut Vec<ServerOob>) {
        let out = std::mem::take(&mut self.tr.outbox);
        assert!(out.len() <= 64, "unbounded output: {}", out.len());
        for (_, d) in out {
            if packet::classify(&d) == Class::OutOfBand {
                if let Some(m) = ServerOob::parse(&d) {
                    oob.push(m);
                }
            } else if let Some(ch) = self.chan.as_mut() {
                if ch.process(&d).is_ok() {
                    while let Some(Ok(_)) = ch.copy_normal_fragments() {}
                }
            }
        }
    }
}

fuzz_target!(|data: &[u8]| {
    let mut it = data;
    let tables = Tables::from_delta_lst(DELTA_LST).expect("fixture");
    let mut e = Engine::new(NativeStore::new(256), Settings { max_clients: 2, ..Settings::default() }, i32::from(byte(&mut it)));
    let mut g = Synth::default();
    e.load_map(&mut g, "fuzz", &map()).expect("testkit map");
    let now = 10.0;
    let mut rig = Rig { e, g, net: NetServer::new(tables, 2), tr: MemoryTransport::default(), timer: HostTimer::new(now, 100.0), now, chan: None };
    let peer = Peer { id: 1, addr: [10, 0, 0, 1] };
    let mut cl = Client::new(Config { ident: "\\d\\5\\v\\0.21\\b\\0\\o\\linux\\a\\i386".into(), qport: 77, userinfo: "\\name\\f".into(), test_bandwidth: false, require_challenge_echo: false });
    let mut rng = Scripted::new(&[1, 2, 3, 4]);
    // The honest handshake: getchallenge, connect, the netchan.
    let mut outs = cl.start(&mut rng);
    for _ in 0..8 {
        for o in outs.drain(..) {
            match o {
                Out::Oob(m) => rig.tr.inbox.push_back((peer, m.encode().expect("sendable"))),
                Out::SetupNetchan { cookie } => {
                    let cfg = ChanConfig { sock: Sock::Client, qport: 77, use_lzss: true, use_cookie: cookie.is_some(), local: false, sequence_window: DEFAULT_SEQUENCE_WINDOW };
                    let mut ch = Netchan::setup(cfg, &mut Scripted::new(&[]));
                    if let Some(k) = cookie {
                        ch.set_cookie(k);
                    }
                    rig.chan = Some(ch);
                }
                _ => {}
            }
        }
        rig.frame();
        let mut oob = Vec::new();
        rig.drain(&mut oob);
        for m in oob {
            outs.extend(cl.on_oob(&m, 0, &mut rng));
        }
    }
    // The harness must really have connected, or the input below would only reach the rejection path.
    assert!(rig.chan.is_some() && rig.net.slot(ClientId(0)).is_some(), "handshake did not connect");
    let mut ops = 0;
    while !it.is_empty() && ops < 300 {
        ops += 1;
        match byte(&mut it) % 6 {
            0 => rig.tr.inbox.push_back((peer, chunk(&mut it).to_vec())),
            1 => {
                let a = [10, 0, 0, byte(&mut it) % 4];
                rig.tr.inbox.push_back((Peer { id: u64::from(a[3]) + 2, addr: a }, chunk(&mut it).to_vec()));
            }
            2 => {
                let payload = chunk(&mut it).to_vec();
                if let Some(ch) = rig.chan.as_mut() {
                    if let Some(d) = ch.transmit(&payload, payload.len() * 8, SIZES) {
                        rig.tr.inbox.push_back((peer, d));
                    }
                }
            }
            3 => {
                let payload = chunk(&mut it).to_vec();
                if let Some(ch) = rig.chan.as_mut() {
                    if ch.reliable_length == 0 {
                        ch.message().write_bytes(&payload);
                    }
                    if let Some(d) = ch.transmit(&[], 0, SIZES) {
                        rig.tr.inbox.push_back((peer, d));
                    }
                }
            }
            4 => {
                let jump = f64::from(byte(&mut it)) * 0.5;
                rig.now += jump;
            }
            _ => {}
        }
        rig.frame();
        let mut oob = Vec::new();
        rig.drain(&mut oob);
    }
});
