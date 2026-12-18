// SPDX-License-Identifier: GPL-3.0-or-later
//! A headless client: the browser client's network behaviour without rendering, built only from S3's client-side
//! code (the sign-on machine of `csrs-signon`, a client netchan, `csrs-msg`'s server-message reader with
//! `csrs-delta`'s frame state). It is transport-free: the caller moves datagrams (over memory in tests, over a
//! WebSocket in `csrs-host`'s `csrs-probe` binary).
//!
//! What it does each [`Probe::tick`], as `CL_WritePacket` does (`client/cl_main.c:900-1060`):
//! - before it is active: an empty packet carrying the reliable stream (sign-on commands);
//! - once active: `clc_move` with one new command from the caller's [`Probe::set_command`], its checksum over the
//!   whole bytes after the checksum byte keyed by the outgoing sequence, then `clc_delta` with the last frame it
//!   decoded (`cl.validsequence`), so the server sends deltas against what the client really has.
//!
//! Every server message is kept in [`Probe::log`] with the netchan sequence it came in, for the reference
//! comparison; entity states are read back from the decoded frames ([`Probe::entities`]).
#![forbid(unsafe_code)]

use csrs_bitio::{BitReader, BitWriter};
use csrs_delta::layout::{layout, StructId};
use csrs_delta::{NoEncoder, Tables};
use csrs_msg::client::ClientState;
use csrs_msg::svc::Svc;
use csrs_msg::{clc, Text};
use csrs_netchan::chan::{BlockSizes, Config as ChanConfig, Netchan, Sock, DEFAULT_SEQUENCE_WINDOW};
use csrs_netchan::packet::{self, Class};
use csrs_netchan::random::EngineRandom;
use csrs_signon::client::{Client, Config, Local, Out, SignonEvent, State};
use csrs_signon::oob::ServerOob;

/// One received server message.
#[derive(Clone, Debug, PartialEq)]
pub struct Received {
    /// The netchan's incoming sequence of the packet (0 for out-of-band).
    pub sequence: u32,
    /// Whether it came in a reassembled fragment buffer (sign-on payloads do).
    pub fragment: bool,
    pub msg: Svc,
}

/// A decoded entity, the fields the checks read.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EntityView {
    pub number: i32,
    pub modelindex: i32,
    pub origin: [f32; 3],
    pub angles: [f32; 3],
}

/// A user command, as `usercmd_t` holds it (the probe's own copy, to stay independent of the engine crates).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Command {
    pub msec: u8,
    pub viewangles: [f32; 3],
    pub forwardmove: f32,
    pub sidemove: f32,
    pub upmove: f32,
    pub buttons: u16,
    /// The client's interpolation time in ms (`ex_interp * 1000`); the server's rewind reads it (0: one update
    /// interval, `sv_pmove.c`).
    pub lerp_msec: i16,
}

impl Command {
    /// The 52-byte `usercmd_t` image (`csrs_delta::layout`, `UserCmd`).
    fn image(&self) -> Vec<u8> {
        let l = layout(StructId::UserCmd);
        let mut b = vec![0u8; l.size];
        let off = |name: &str| l.members.iter().find(|m| m.name == name).map(|m| m.offset).expect("usercmd member");
        b[off("msec")] = self.msec;
        for (k, v) in self.viewangles.iter().enumerate() {
            let o = off(&format!("viewangles[{k}]"));
            b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        }
        for (name, v) in [("forwardmove", self.forwardmove), ("sidemove", self.sidemove), ("upmove", self.upmove)] {
            let o = off(name);
            b[o..o + 4].copy_from_slice(&v.to_le_bytes());
        }
        let o = off("buttons");
        b[o..o + 2].copy_from_slice(&self.buttons.to_le_bytes());
        let o = off("lerp_msec");
        b[o..o + 2].copy_from_slice(&self.lerp_msec.to_le_bytes());
        b[off("lightlevel")] = 128;
        b
    }
}

/// Reads a game file by game path (`sound/...`, `models/...`); `None` when the file is missing.
pub type FileReader = Box<dyn Fn(&str) -> Option<Vec<u8>>>;

/// The client.
pub struct Probe {
    signon: Client,
    chan: Option<Netchan>,
    pub cl: ClientState,
    tables: Tables,
    rng: EngineRandom,
    reliable: Vec<String>,
    spawn_pending: Option<i32>,
    /// `cl.need_force_consistency_response`: the answer to the last consistency list, sent before `spawn`.
    consistency: Option<Vec<clc::Reply>>,
    /// Game files for honest hash answers (`None`: the probe has no files and answers zeros).
    files: Option<FileReader>,
    command: Command,
    /// Every server message, in order.
    pub log: Vec<Received>,
    /// Out-of-band datagrams and sign-on string commands sent, for checks.
    pub sent_commands: Vec<String>,
    /// Packets the netchan refused, and reads that failed.
    pub refused: u32,
    pub read_errors: Vec<String>,
    /// Moves sent.
    pub moves: u32,
}

impl Probe {
    /// `tables`: the delta tables of the game's `delta.lst` (the probe encodes `clc_move` with them; the server
    /// sends the same descriptions, which `cl` reads for everything else). `seed` drives the cookie draw.
    pub fn new(userinfo: &str, tables: Tables, seed: i32) -> Self {
        Probe {
            signon: Client::new(Config {
                ident: "\\d\\5\\v\\0.21\\b\\0\\o\\linux\\a\\i386\\uuid\\0123456789abcdef0123456789abcdef".into(),
                qport: 27005,
                userinfo: userinfo.into(),
                // `cl_test_bandwidth 1`, the real client's default (`cl_main.c:53`), so a capture of the probe reads as the browser's does
                // to S3's sign-on verifier (S4 6c: off, the verifier expected a `bandwidth` the probe never sent).
                test_bandwidth: true,
                require_challenge_echo: false,
            }),
            chan: None,
            cl: ClientState::new(),
            tables,
            rng: EngineRandom::seeded(seed),
            reliable: Vec::new(),
            spawn_pending: None,
            consistency: None,
            files: None,
            command: Command { msec: 16, ..Command::default() },
            log: Vec::new(),
            sent_commands: Vec::new(),
            refused: 0,
            read_errors: Vec::new(),
            moves: 0,
        }
    }

    /// Gives the probe game files, read by game path (`sound/...`, `models/...`), for its consistency answers.
    pub fn set_files(&mut self, f: FileReader) {
        self.files = Some(f);
    }

    /// `CL_SendConsistencyInfo` (`cl_parse.c:1581-1690`) for a received list: per checked resource its index, then
    /// for an exact file the first four bytes of its MD5 (the previous file's when this one is missing, as the C
    /// client's reused buffer gives), for a model with a box its bounds. A real client computes those from the
    /// model's animations (`Mod_GetStudioBounds`); the probe has no studio code and answers the box itself, the
    /// largest answer the server accepts. The real client's answers are checked in the browser runs.
    fn answer_consistency(&mut self, l: &csrs_msg::svc::ResourceList) {
        if l.consistency.is_none() {
            return;
        }
        let mut md5 = [0u8; 16];
        let mut out = Vec::new();
        for i in l.checked() {
            let Some(r) = l.resources.get(i as usize) else { break };
            match r.reserved {
                Some(b) if b[0] != 0 => {
                    let mut bounds = [0u8; 24];
                    bounds.copy_from_slice(&b[1..25]);
                    out.push(clc::Reply::Bounds { index: i, bounds });
                }
                _ => {
                    let name = String::from_utf8_lossy(&r.name.bytes).into_owned();
                    let path = if r.kind == 0 { format!("sound/{name}") } else { name };
                    if let Some(bytes) = self.files.as_ref().and_then(|f| f(&path)) {
                        md5 = csrs_msg::md5::md5(&bytes);
                    }
                    out.push(clc::Reply::Hash { index: i, value: u32::from_le_bytes([md5[0], md5[1], md5[2], md5[3]]) });
                }
            }
        }
        self.consistency = Some(out);
    }

    /// A datagram through the probe's own netchan carrying arbitrary bytes: `reliable` as the reliable message
    /// (when none is in flight), `unreliable` after it. For fuzzing and protocol tests: the bytes reach the server's
    /// `clc` reader as a spawned client's would. `None` before the netchan is up.
    pub fn transmit_raw(&mut self, reliable: &[u8], unreliable: &[u8]) -> Option<Vec<u8>> {
        let ch = self.chan.as_mut()?;
        if !reliable.is_empty() && ch.reliable_length == 0 {
            ch.message().write_bytes(reliable);
        }
        ch.transmit(unreliable, unreliable.len() * 8, BlockSizes { frag: 1400, split: 0, unreliable: 1400 })
    }

    /// Queues a string command for the next packet's reliable part, as the client's console sends one
    /// (`cmd jointeam 2`); for scripted sessions.
    pub fn queue_command(&mut self, s: &str) {
        self.reliable.push(s.to_owned());
    }

    /// The first datagrams (`getchallenge`).
    pub fn start(&mut self) -> Vec<Vec<u8>> {
        let outs = self.signon.start(&mut self.rng);
        self.apply(outs)
    }

    /// The datagrams for a resend, when the handshake is waiting (`CL_CheckForResend`).
    pub fn resend(&mut self) -> Vec<Vec<u8>> {
        let outs = self.signon.resend(&mut self.rng);
        self.apply(outs)
    }

    pub fn state(&self) -> &State {
        &self.signon.state
    }

    /// When the handshake's next resend is due ([`Probe::resend`]).
    pub fn resend_delay(&self) -> csrs_signon::client::Resend {
        self.signon.resend_delay()
    }

    pub fn active(&self) -> bool {
        matches!(self.signon.state, State::Active(_))
    }

    /// The command sent with each following move.
    pub fn set_command(&mut self, c: Command) {
        self.command = c;
    }

    fn apply(&mut self, outs: Vec<Out>) -> Vec<Vec<u8>> {
        let mut now = Vec::new();
        for o in outs {
            match o {
                Out::Oob(m) => {
                    if let Ok(b) = m.encode() {
                        now.push(b);
                    }
                }
                Out::SetupNetchan { cookie } => {
                    let cfg = ChanConfig { sock: Sock::Client, qport: 27005, use_lzss: true, use_cookie: cookie.is_some(), local: false, sequence_window: DEFAULT_SEQUENCE_WINDOW };
                    let mut ch = Netchan::setup(cfg, &mut self.rng);
                    if let Some(k) = cookie {
                        ch.set_cookie(k);
                    }
                    self.chan = Some(ch);
                    self.cl = ClientState::new();
                }
                Out::ClearNetchan => self.chan = None,
                Out::StringCmd(s) => self.reliable.push(s),
                Out::Spawn { servercount, .. } => self.spawn_pending = Some(servercount),
                // `CL_SendDisconnectMessage` (`cl_main.c`): `disconnect` at once, three times as unreliable netchan
                // data, then the channel is no more (a handshake datagram may follow in the same list: the reconnect).
                Out::Disconnect => {
                    if let Some(ch) = self.chan.as_mut() {
                        let mut w = BitWriter::new(64);
                        clc::write(&mut w, &self.tables, &clc::Clc::StringCmd(Text::new(b"disconnect")));
                        let sizes = BlockSizes { frag: 1400, split: 0, unreliable: 1400 };
                        for _ in 0..3 {
                            now.extend(ch.transmit(w.data(), w.pos(), sizes));
                        }
                        self.sent_commands.push("disconnect".into());
                    }
                    self.chan = None;
                    self.reliable.clear();
                    self.spawn_pending = None;
                }
            }
        }
        now
    }

    /// One received datagram.
    pub fn receive(&mut self, d: &[u8]) -> Vec<Vec<u8>> {
        if packet::classify(d) == Class::OutOfBand {
            let mut outs = match ServerOob::parse(d) {
                Some(m) => self.signon.on_oob(&m, d.len(), &mut self.rng),
                None => Vec::new(),
            };
            // `CL_CheckForResend` runs every client frame: a resend due now (`connect` after a passed bandwidth
            // test) goes at once, not at the next timed resend, which would let the challenge's 5-second window
            // pass (`sv_client.c:133-147`).
            if self.signon.resend_delay() == csrs_signon::client::Resend::Now {
                outs.extend(self.signon.resend(&mut self.rng));
            }
            return self.apply(outs);
        }
        let Some(ch) = self.chan.as_mut() else { return Vec::new() };
        let Ok(a) = ch.process(d) else {
            self.refused += 1;
            return Vec::new();
        };
        let mut bufs = Vec::new();
        if let Some(m) = a.message {
            bufs.push((m.data, m.start_bit, m.end_bit, false));
        }
        while let Some(Ok(asm)) = ch.copy_normal_fragments() {
            let n = asm.data.len() * 8;
            bufs.push((asm.data, 0, n, true));
        }
        let seq = ch.incoming_sequence;
        let local = Local { map_crc: None, missing_resources: false };
        let mut outs = Vec::new();
        for (data, start, end, fragment) in bufs {
            self.cl.begin(seq);
            let mut r = BitReader::with_bits(&data, end);
            if r.seek(start).is_err() {
                continue;
            }
            let (msgs, failed, _) = self.cl.read_all(&mut r);
            if let Some(f) = failed {
                self.read_errors.push(format!("seq {seq}: {f:?}"));
            }
            for m in msgs {
                if let Svc::ResourceList(l) = &m.msg {
                    self.answer_consistency(l);
                }
                if let Some(ev) = SignonEvent::from_svc(&m.msg) {
                    outs.extend(self.signon.on_svc(&ev, &local));
                }
                self.log.push(Received { sequence: seq, fragment, msg: m.msg });
            }
        }
        self.apply(outs)
    }

    /// One client frame's packet (`CL_WritePacket`), if the netchan is up.
    pub fn tick(&mut self) -> Option<Vec<u8>> {
        let mut rel = BitWriter::new(1 << 14);
        for s in self.reliable.drain(..) {
            self.sent_commands.push(s.trim().to_owned());
            clc::write(&mut rel, &self.tables, &clc::Clc::StringCmd(Text::new(s.as_bytes())));
        }
        // `CL_RegisterResources` (`cl_main.c:3332-3346`): the consistency answer first, then the `spawn` command, in a
        // buffer of their own sent as netchan fragments (`Netchan_CreateFragments`, `Netchan_FragSend`), as the real
        // client does and S3's sign-on verifier expects.
        let mut reg = BitWriter::new(1 << 14);
        if let Some(count) = self.spawn_pending.take() {
            if let Some(replies) = self.consistency.take() {
                self.sent_commands.push(format!("fileconsistency {}", replies.len()));
                clc::write(&mut reg, &self.tables, &clc::Clc::FileConsistency { replies, unplaced: None });
            }
            let s = format!("spawn {count}");
            self.sent_commands.push(s.clone());
            clc::write(&mut reg, &self.tables, &clc::Clc::StringCmd(Text::new(s.as_bytes())));
        }
        let active = self.active();
        let validsequence = self.cl.frames.as_ref().map_or(0, |f| f.validsequence);
        let ch = self.chan.as_mut()?;
        if rel.pos() > 0 {
            let w = &rel;
            let bits = w.pos();
            ch.message().write_bits(&w.data()[..bits.div_ceil(8)], bits);
        }
        if reg.pos() > 0 {
            // The fragment size the bandwidth test settled on (1,400 when it passed at the first size).
            ch.create_fragments(&reg, 1400);
        }
        let sizes = BlockSizes { frag: 1400, split: 0, unreliable: 1400 };
        let mut w = BitWriter::new(1400);
        if active {
            self.moves += 1;
            w.write_byte(i32::from(clc::MOVE));
            for b in [0u8, 0, 0, 1] {
                w.write_byte(i32::from(b));
            }
            let null = vec![0u8; layout(StructId::UserCmd).size];
            csrs_delta::codec::write_usercmd(&mut w, &self.tables, &mut NoEncoder, &null, &self.command.image()).ok()?;
            // The checksum covers the whole bytes after the checksum byte (`MSG_GetRealBytesWritten` drops the last
            // partial byte), keyed by the outgoing sequence; the bits run on unpadded into `clc_delta`.
            let bits = w.pos();
            let data = w.data()[..bits.div_ceil(8)].to_vec();
            let crc = clc::block_sequence_crc(&data[2..bits / 8], ch.outgoing_sequence as i32);
            let mut fixed = BitWriter::new(1400);
            fixed.write_byte(i32::from(clc::MOVE));
            fixed.write_byte(i32::from(crc));
            fixed.write_bits(&data[2..], bits - 16);
            w = fixed;
            if validsequence != 0 {
                w.write_byte(i32::from(clc::DELTA));
                w.write_byte(validsequence & 0xff);
            }
        }
        let bits = w.pos();
        ch.transmit(&w.data()[..bits.div_ceil(8)], bits, sizes)
    }

    /// The entities of the last frame decoded.
    pub fn entities(&self) -> Vec<EntityView> {
        let Some(f) = self.cl.frames.as_ref() else { return Vec::new() };
        let frame = &f.frames[f.validsequence as usize & (f.frames.len() - 1)];
        if !frame.valid {
            return Vec::new();
        }
        let l = layout(StructId::EntityState);
        let off = |name: &str| l.members.iter().find(|m| m.name == name).map(|m| m.offset).expect("entity_state member");
        let f32_at = |b: &[u8], o: usize| f32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        let i32_at = |b: &[u8], o: usize| i32::from_le_bytes(b[o..o + 4].try_into().unwrap());
        f.frame_entities(frame)
            .iter()
            .map(|b| EntityView {
                number: i32_at(b, off("number")),
                modelindex: i32_at(b, off("modelindex")),
                origin: [f32_at(b, off("origin[0]")), f32_at(b, off("origin[1]")), f32_at(b, off("origin[2]"))],
                angles: [f32_at(b, off("angles[0]")), f32_at(b, off("angles[1]")), f32_at(b, off("angles[2]"))],
            })
            .collect()
    }

    /// The player's own entity number: `svc_serverdata`'s `playernum` plus one (`cl.playernum + 1`), from the last one
    /// read.
    pub fn player_number(&self) -> Option<i32> {
        self.log.iter().rev().find_map(|r| match &r.msg {
            Svc::ServerData(d) => Some(i32::from(d.playernum) + 1),
            _ => None,
        })
    }

    /// The client data's `view_ofs` in the last frame decoded (the eye above the origin).
    pub fn clientdata_view_ofs(&self) -> Option<[f32; 3]> {
        let f = self.cl.frames.as_ref()?;
        let frame = &f.frames[f.validsequence as usize & (f.frames.len() - 1)];
        let l = layout(StructId::ClientData);
        let off = |name: &str| l.members.iter().find(|m| m.name == name).map(|m| m.offset).expect("clientdata member");
        let f32_at = |o: usize| f32::from_le_bytes(frame.clientdata[o..o + 4].try_into().unwrap());
        Some([f32_at(off("view_ofs[0]")), f32_at(off("view_ofs[1]")), f32_at(off("view_ofs[2]"))])
    }

    /// The client data of the last frame decoded: `origin` and `velocity`.
    pub fn clientdata_origin(&self) -> Option<[f32; 3]> {
        let f = self.cl.frames.as_ref()?;
        let frame = &f.frames[f.validsequence as usize & (f.frames.len() - 1)];
        let l = layout(StructId::ClientData);
        let off = |name: &str| l.members.iter().find(|m| m.name == name).map(|m| m.offset).expect("clientdata member");
        let f32_at = |o: usize| f32::from_le_bytes(frame.clientdata[o..o + 4].try_into().unwrap());
        Some([f32_at(off("origin[0]")), f32_at(off("origin[1]")), f32_at(off("origin[2]"))])
    }

    /// The names of the messages received, in order.
    pub fn names(&self) -> Vec<String> {
        self.log.iter().map(|r| name(&r.msg)).collect()
    }
}

/// A message's variant name (`ServerData`, `PacketEntities`, ...).
pub fn name(m: &Svc) -> String {
    let d = format!("{m:?}");
    d.split(['(', ' ', '{']).next().unwrap_or("").to_owned()
}
