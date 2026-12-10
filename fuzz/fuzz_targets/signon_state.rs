// SPDX-License-Identifier: GPL-3.0-or-later
//! Stateful sign-on: the client machine and a server slot run against each other (see
//! `common::signon::Pair`), while the input interleaves honest steps with faults: lost or
//! duplicated datagrams, arbitrary server datagrams and sign-on events, arbitrary string commands,
//! level changes, kicks and timeouts. Invariants: no panic, the client never sends a defective
//! message, `ca_active` only after the sign-on, `cs_spawned` only after `cs_spawning`, bounded
//! output; and from wherever the input left them, the two machines sign on again.
#![no_main]
use common::signon::Pair;
use csrs_signon::client::{Local, SignonEvent};
use csrs_signon::oob::{ServerOob, HEADER};
use libfuzzer_sys::fuzz_target;

/// Takes a length byte and that many bytes.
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

fn i32_(it: &mut &[u8]) -> i32 {
    i32::from_le_bytes([byte(it), byte(it), byte(it), byte(it)])
}

fuzz_target!(|data: &[u8]| {
    let mut it = data;
    let mut p = Pair::new(i32::from(byte(&mut it)) + 1);
    let out = p.cl.start(&mut p.rng);
    p.push(out);
    let mut ops = 0;
    while !it.is_empty() && ops < 400 {
        ops += 1;
        match byte(&mut it) % 16 {
            0..=3 => {
                p.deliver();
            }
            4..=5 => {
                p.deliver_oob();
            }
            6 => p.tick(),
            7 => {
                // Lost datagram, either direction.
                if byte(&mut it) & 1 == 0 {
                    p.queue.pop_front();
                } else {
                    p.to_client.pop_front();
                }
            }
            8 => {
                // Duplicated server datagram.
                if let Some(m) = p.to_client.front().cloned() {
                    p.to_client.push_back(m);
                }
            }
            9 => {
                let mut d = HEADER.to_vec();
                d.extend_from_slice(chunk(&mut it));
                if let Some(m) = ServerOob::parse(&d) {
                    p.oob(&m, d.len());
                }
            }
            10 => {
                let e = match byte(&mut it) % 6 {
                    0 => SignonEvent::ServerData { protocol: i32::from(byte(&mut it)), spawncount: i32_(&mut it), map_crc: i32_(&mut it) as u32, playernum: byte(&mut it), maxclients: byte(&mut it) },
                    1 => SignonEvent::ResourceList { consistency: byte(&mut it) & 1 != 0 },
                    2 => SignonEvent::SignonNum(byte(&mut it)),
                    3 => SignonEvent::StuffText(chunk(&mut it).to_vec()),
                    4 => SignonEvent::Frame,
                    _ => SignonEvent::Disconnect,
                };
                p.svc(&e);
            }
            11 => {
                let t = chunk(&mut it).to_vec();
                let w = p.world;
                let _ = p.slot.string_cmd(&t, &w);
            }
            12 => p.level_change(),
            13 => {
                p.slot.drop_client();
                if byte(&mut it) & 1 == 0 {
                    p.slot.free();
                }
            }
            14 => {
                let b = byte(&mut it);
                let out = match b % 4 {
                    0 => p.cl.reconnect(),
                    1 => p.cl.disconnect(),
                    2 => p.cl.resources_ready(b & 4 != 0),
                    _ => p.cl.start(&mut p.rng),
                };
                p.push(out);
            }
            _ => {
                let b = byte(&mut it);
                p.local = Local { map_crc: (b & 1 == 0).then_some(if b & 2 == 0 { common::signon::MAP_CRC } else { 1 }), missing_resources: b & 4 != 0 };
            }
        }
        p.check();
    }
    p.recover();
});
