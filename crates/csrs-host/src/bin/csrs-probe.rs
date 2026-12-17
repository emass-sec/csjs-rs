// SPDX-License-Identifier: GPL-3.0-or-later
//! `csrs-probe`: the headless client (`csrs-probe` crate) over a WebSocket, against any server with the engine's
//! listener (the C engine's or `csrs-server`).
//!
//! Usage: `csrs-probe --connect host:port --delta <delta.lst> [--seconds 20] [--out run.jsonl] [--name probe]
//! [--walk] [--root <game-data root>] [--cmd <text>]... [--cmd-at <s>:<text>]... [--attack <s0>:<s1>]...
//! [--aim body|head[:<s0>]...] [--face <degrees>[:<s0>]...] [--interp <ms>] [--strafe] [--nodelay] [--ping]`
//!
//! Writes one JSON line per server message (`seq`, `frag`, `name`, `debug`), then a summary line. With `--walk`
//! the probe walks once it is in the game: forward, then turning, then backward, then standing, in 2-second steps.
//! With `--root` the probe answers a consistency list with its own files' hashes (without, it answers zeros).
//! Each `--cmd` is a string command sent, in order, once the probe is in the game (`--cmd "jointeam 2" --cmd
//! "joinclass 1"`: Counter-Strike keeps a new player an observer until it picks a team and a class).
//! `--cmd-at 80:kill` sends a command that many seconds after the probe is in the game; `--attack 5:7` holds the
//! attack button over that window (S4 6c part 5: rounds that end by a death, and weapon events). Each line of
//! `--out` then also carries `t`, seconds since the probe was in the game (negative before).
//! `--aim body` (S4 M3; instead of `--walk`) stands still and aims from its eye (client data `origin + view_ofs`) at
//! the nearest other player in its packet entities: at its origin, or with `head` 24 units above it (the head bone
//! is 20 units up on a standing player). `--aim head:120` switches to that target height from that second on.
//! `--face 90:20` (S4 6e; instead of `--walk` and `--aim`) stands level and faces the nearest other player turned by
//! that many degrees (counter-clockwise seen from above; 0 faces it, 180 turns its back) from that second on.
//! `--interp 100` (S4-R R3) makes `--aim` interpolation-aware, as the real client draws other players: each packet's
//! entity origins are kept with the packet's server time (`svc_time`); the client clock runs on from the newest packet
//! (held between the two newest packet times, as `cl.time` is) and the target is aimed at where it was `<ms>` before
//! that clock, interpolated between the two packets around that time. Every command also carries `lerp_msec <ms>`,
//! which the server's rewind reads. Without it the probe aims at the newest origin read and sends `lerp_msec 0`.
//! `--strafe` (S4-R R3; with `--face`) moves sideways while it faces: right at full speed for a second, left for a
//! second, then stands for a second, over and over (seconds since it was in the game), so facing the shooter it
//! crosses the shooter's line of sight.
//! `--nodelay` (S4-R R8) sets `TCP_NODELAY` on its socket, so each command leaves when it is made. Without it the
//! kernel holds a small write while an earlier one is unacknowledged (Nagle), which ties the commands to the server's
//! packets that carry the acknowledgements.
//! `--ping` (S4-R R8) sends a WebSocket ping every second and reports the pong times in the summary (`pong_ms`: median,
//! 90th percentile, count): how soon the server's side services the socket, measured the same way on any server.
//! Without `--walk` or `--aim` the probe stands and keeps the view the server last set (`svc_setangle`), firing
//! during the `--attack` windows.

use std::io::{ErrorKind, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

use csrs_delta::Tables;
use csrs_probe::{name, Command, Probe};
use csrs_ws::frame;
use csrs_ws::handshake;
use csrs_ws::parse::{Event, Parser, Side};

const IN_FORWARD: u16 = 1 << 3;
const IN_BACK: u16 = 1 << 4;
const IN_ATTACK: u16 = 1 << 0;
const IN_MOVELEFT: u16 = 1 << 9;
const IN_MOVERIGHT: u16 = 1 << 10;

fn main() {
    let mut args = std::env::args().skip(1);
    let (mut connect, mut delta, mut seconds, mut out, mut pname, mut walk) = (String::new(), String::new(), 20.0f64, None::<String>, "probe".to_owned(), false);
    let mut root: Option<String> = None;
    let mut cmds: Vec<String> = Vec::new();
    let mut timed: Vec<(f64, String)> = Vec::new();
    let mut attack: Vec<(f64, f64)> = Vec::new();
    let mut times: Vec<f64> = Vec::new();
    // (from second, height above the target's origin), in order.
    let mut aim: Vec<(f64, f32)> = Vec::new();
    let mut face: Vec<(f64, f32)> = Vec::new();
    // The view angles of the last `--face`/`--aim` command (kept when no target can be read).
    let mut last_view = [0.0f32; 3];
    let mut interp_ms: i16 = 0;
    let mut strafe = false;
    let mut nodelay = false;
    let mut ping = false;
    while let Some(a) = args.next() {
        let mut val = || args.next().unwrap_or_else(|| die(&format!("{a} needs a value")));
        match a.as_str() {
            "--connect" => connect = val(),
            "--delta" => delta = val(),
            "--seconds" => seconds = val().parse().unwrap_or_else(|_| die("bad --seconds")),
            "--out" => out = Some(val()),
            "--name" => pname = val(),
            "--walk" => walk = true,
            "--root" => root = Some(val()),
            "--aim" => {
                let v = val();
                let (what, from) = v.split_once(':').map_or((v.as_str(), 0.0), |(w, t)| (w, t.parse().unwrap_or_else(|_| die("bad --aim time"))));
                let dz = match what {
                    "body" => 0.0,
                    "head" => 24.0,
                    _ => die("--aim wants body or head"),
                };
                aim.push((from, dz));
            }
            "--face" => {
                let v = val();
                let (deg, from) = v.split_once(':').map_or((v.as_str(), "0"), |(d, t)| (d, t));
                face.push((from.parse().unwrap_or_else(|_| die("bad --face time")), deg.parse().unwrap_or_else(|_| die("bad --face degrees"))));
            }
            "--strafe" => strafe = true,
            "--nodelay" => nodelay = true,
            "--ping" => ping = true,
            "--interp" => interp_ms = val().parse().unwrap_or_else(|_| die("bad --interp")),
            "--cmd" => cmds.push(val()),
            "--cmd-at" => {
                let v = val();
                let (t, c) = v.split_once(':').unwrap_or_else(|| die("--cmd-at wants <seconds>:<command>"));
                timed.push((t.parse().unwrap_or_else(|_| die("bad --cmd-at time")), c.to_owned()));
            }
            "--attack" => {
                let v = val();
                let (a, b) = v.split_once(':').unwrap_or_else(|| die("--attack wants <s0>:<s1>"));
                attack.push((a.parse().unwrap_or_else(|_| die("bad --attack")), b.parse().unwrap_or_else(|_| die("bad --attack"))));
            }
            _ => die(&format!("unknown argument {a}")),
        }
    }
    let tables = Tables::from_delta_lst(&std::fs::read(&delta).unwrap_or_else(|e| die(&format!("{delta}: {e}")))).unwrap_or_else(|e| die(&format!("{e:?}")));
    let mut s = TcpStream::connect(&connect).unwrap_or_else(|e| die(&format!("connect {connect}: {e}")));
    let (req, key) = handshake::client_request(&connect, "/ws", *b"csrs-probe-nonce");
    s.write_all(&req).unwrap();
    // The response head, read byte by byte so no frame byte is consumed with it.
    let mut head = Vec::new();
    let mut b = [0u8; 1];
    while !head.ends_with(b"\r\n\r\n") {
        if s.read(&mut b).unwrap_or(0) == 0 {
            die("connection closed during the handshake");
        }
        head.push(b[0]);
    }
    if !handshake::client_accepts(&head, &key) {
        die(&format!("upgrade refused: {}", String::from_utf8_lossy(&head).lines().next().unwrap_or("")));
    }
    s.set_nonblocking(true).unwrap();
    if nodelay {
        s.set_nodelay(true).unwrap_or_else(|e| die(&format!("TCP_NODELAY: {e}")));
    }
    let mut parser = Parser::new(Side::Server);
    parser.push(&head, &mut Vec::new());
    let userinfo = format!("\\name\\{pname}\\rate\\25000\\cl_updaterate\\60\\cl_lw\\1\\cl_lc\\1\\model\\gign\\topcolor\\0\\bottomcolor\\0");
    let mut p = Probe::new(&userinfo, tables, 4242);
    if let Some(r) = root {
        let files = csrs_host::files::DirResources::open(std::path::Path::new(&r)).unwrap_or_else(|e| die(&e.to_string()));
        p.set_files(Box::new(move |path| csrs_engine::Resources::load(&files, path)));
    }
    let mask = |n: u64| -> [u8; 4] { (n as u32).wrapping_mul(2654435761).to_le_bytes() };
    let mut sent = 0u64;
    // A frame of opcode `op`: binary, a ping (`--ping`), or the answer to the server's ping (RFC 6455 5.5.3: the C
    // engine's listener sends one after 300 s and hangs up 10 s later without it, as a browser's WebSocket answers by
    // itself).
    let started = Instant::now();
    let mut last_ping = Instant::now();
    let mut pongs: Vec<f64> = Vec::new();
    let mut send = |s: &mut TcpStream, d: Vec<u8>, op: u8| {
        sent += 1;
        let f = frame::encode(op, &d, Some(mask(sent)));
        let mut at = 0;
        while at < f.len() {
            match s.write(&f[at..]) {
                Ok(n) => at += n,
                Err(e) if e.kind() == ErrorKind::WouldBlock => std::thread::sleep(Duration::from_millis(1)),
                Err(e) => die(&format!("write: {e}")),
            }
        }
    };
    for d in p.start() {
        send(&mut s, d, frame::OP_BINARY);
    }
    let start = Instant::now();
    let mut last_resend = start;
    let mut last_tick = start;
    let mut active_at: Option<f64> = None;
    let (mut was_active, mut activations) = (false, Vec::<f64>::new());
    let mut buf = vec![0u8; 1 << 16];
    let mut closed = false;
    let mut last_origin: Option<[f32; 3]> = None;
    let mut path = 0.0f32;
    // `--interp`: (server time, players' origins) per packet read, oldest first; where the log was scanned to.
    let mut history: History = Default::default();
    let (mut scanned, mut newest_at) = (0usize, Instant::now());
    while start.elapsed().as_secs_f64() < seconds && !closed {
        let mut events = Vec::new();
        loop {
            match s.read(&mut buf) {
                Ok(0) => {
                    closed = true;
                    break;
                }
                Ok(n) => parser.push(&buf[..n], &mut events),
                Err(e) if e.kind() == ErrorKind::WouldBlock => break,
                Err(e) => die(&format!("read: {e}")),
            }
        }
        for ev in events {
            match ev {
                Event::Binary(d) => {
                    let connecting = matches!(p.state(), csrs_signon::client::State::Connecting(_));
                    let replies = p.receive(&d);
                    // A handshake datagram sent from here (`bandwidth`, `connect`) restarts the resend timer.
                    if connecting && !replies.is_empty() {
                        last_resend = Instant::now();
                    }
                    for r in replies {
                        send(&mut s, r, frame::OP_BINARY);
                    }
                }
                Event::Control { opcode: frame::OP_CLOSE, .. } => closed = true,
                Event::Control { opcode: frame::OP_PING, payload } => send(&mut s, payload, frame::OP_PONG),
                Event::Control { opcode: frame::OP_PONG, payload } if payload.len() == 8 => {
                    let at = u64::from_le_bytes(payload[..8].try_into().expect("8 bytes"));
                    pongs.push((started.elapsed().as_nanos() as u64).saturating_sub(at) as f64 / 1e6);
                }
                Event::Error(e) => die(&format!("frame error: {e}")),
                _ => {}
            }
        }
        if interp_ms > 0 {
            if let Some(t) = p.log[scanned..].iter().rev().find_map(|r| match r.msg {
                csrs_msg::svc::Svc::Time(t) => Some(f64::from(t)),
                _ => None,
            }) {
                let players = p.entities().into_iter().filter(|e| (1..=32).contains(&e.number)).map(|e| (e.number, e.origin)).collect();
                history.push_back((t, players));
                newest_at = Instant::now();
                while history.len() > 64 {
                    history.pop_front();
                }
            }
            scanned = p.log.len();
        }
        let now = start.elapsed().as_secs_f64();
        // The client machine's resend timer (`CL_CheckForResend`): 2 s during the bandwidth test, else 6 s.
        let due = match p.resend_delay() {
            csrs_signon::client::Resend::Never => false,
            csrs_signon::client::Resend::Now => true,
            csrs_signon::client::Resend::After(s) => last_resend.elapsed() > Duration::from_secs_f32(s),
        };
        if due {
            last_resend = Instant::now();
            for d in p.resend() {
                send(&mut s, d, frame::OP_BINARY);
            }
        }
        times.resize(p.log.len(), now);
        // The `--cmd` commands at each sign-on's end: the first, and again after a level change's reconnect (as a
        // player joins a team again on the next map). `t` and `--cmd-at` count from the first.
        let active = p.active();
        if active && !was_active {
            active_at.get_or_insert(now);
            activations.push(now);
            for c in &cmds {
                p.queue_command(c);
            }
        }
        was_active = active;
        if let Some(t0) = active_at {
            timed.retain(|(t, c)| {
                let due = now - t0 >= *t;
                if due {
                    p.queue_command(c);
                }
                !due
            });
        }
        if let (true, Some(o)) = (p.active(), p.clientdata_origin()) {
            if let Some(l) = last_origin {
                let d: f32 = (0..3).map(|k: usize| (o[k] - l[k]) * (o[k] - l[k])).sum::<f32>().sqrt();
                // Ignore teleport-sized jumps (the first frame after spawn).
                if d < 64.0 {
                    path += d;
                }
            }
            last_origin = Some(o);
        }
        // `cl_cmdrate 60`: a packet every 1/60 s.
        if last_tick.elapsed() >= Duration::from_micros(16_667) {
            let dt = last_tick.elapsed().as_secs_f64();
            last_tick = Instant::now();
            if let (true, Some(t0)) = (walk, active_at) {
                let phase = ((now - t0) / 2.0) as u32 % 4;
                let yaw = if phase == 1 { ((now - t0) * 45.0) as f32 % 360.0 } else { 0.0 };
                let (fwd, buttons) = match phase {
                    0 | 1 => (250.0, IN_FORWARD),
                    2 => (-250.0, IN_BACK),
                    _ => (0.0, 0),
                };
                let firing = attack.iter().any(|&(a, b)| (a..b).contains(&(now - t0)));
                let buttons = if firing { buttons | IN_ATTACK } else { buttons };
                p.set_command(Command { msec: (dt * 1000.0).round().clamp(1.0, 255.0) as u8, viewangles: [0.0, yaw, 0.0], forwardmove: fwd, buttons, ..Command::default() });
            } else if let (false, Some(t0)) = (face.is_empty(), active_at) {
                let firing = attack.iter().any(|&(a, b)| (a..b).contains(&(now - t0)));
                let turn = face.iter().rev().find(|(from, _)| now - t0 >= *from).map_or(face[0].1, |f| f.1);
                // No target this tick (the clientdata or the entity list not read yet, as around a respawn's full
                // update): keep the last view, as a real client does; snapping to yaw 0 here made the victim's gait
                // after a respawn depend on that timing (s4-results 6e-10).
                let viewangles = aim_at(&p, 0.0, None).map_or(last_view, |a| [0.0, a[1] + turn, 0.0]);
                last_view = viewangles;
                let (sidemove, side) = match (strafe, ((now - t0) as u32) % 3) {
                    (true, 0) => (250.0, IN_MOVERIGHT),
                    (true, 1) => (-250.0, IN_MOVELEFT),
                    _ => (0.0, 0),
                };
                let buttons = side | if firing { IN_ATTACK } else { 0 };
                p.set_command(Command { msec: (dt * 1000.0).round().clamp(1.0, 255.0) as u8, viewangles, sidemove, buttons, ..Command::default() });
            } else if let (false, Some(t0)) = (aim.is_empty(), active_at) {
                let firing = attack.iter().any(|&(a, b)| (a..b).contains(&(now - t0)));
                let dz = aim.iter().rev().find(|(from, _)| now - t0 >= *from).map_or(aim[0].1, |a| a.1);
                let seen = (interp_ms > 0).then(|| (&history, newest_at.elapsed().as_secs_f64(), f64::from(interp_ms) / 1000.0));
                let viewangles = aim_at(&p, dz, seen).unwrap_or(last_view);
                last_view = viewangles;
                p.set_command(Command { msec: (dt * 1000.0).round().clamp(1.0, 255.0) as u8, viewangles, buttons: if firing { IN_ATTACK } else { 0 }, lerp_msec: interp_ms, ..Command::default() });
            } else {
                // Standing: the view the server last set (`svc_setangle`, as the client's `CL_ParseSetAngle` does), with
                // the attack windows.
                let firing = active_at.is_some_and(|t0| attack.iter().any(|&(a, b)| (a..b).contains(&(now - t0))));
                let viewangles = set_angle(&p).unwrap_or_default();
                p.set_command(Command { msec: (dt * 1000.0).round().clamp(1.0, 255.0) as u8, viewangles, buttons: if firing { IN_ATTACK } else { 0 }, ..Command::default() });
            }
            if let Some(d) = p.tick() {
                send(&mut s, d, frame::OP_BINARY);
            }
        }
        if ping && last_ping.elapsed() >= Duration::from_secs(1) {
            last_ping = Instant::now();
            send(&mut s, (started.elapsed().as_nanos() as u64).to_le_bytes().to_vec(), frame::OP_PING);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let mut w: Box<dyn Write> = match &out {
        Some(path) => Box::new(std::io::BufWriter::new(std::fs::File::create(path).unwrap_or_else(|e| die(&format!("{path}: {e}"))))),
        None => Box::new(std::io::sink()),
    };
    let t0 = active_at.unwrap_or(f64::INFINITY);
    for (k, r) in p.log.iter().enumerate() {
        let debug = format!("{:?}", r.msg).replace('\\', "\\\\").replace('"', "\\\"");
        let t = times.get(k).map_or(0.0, |t| t - t0);
        let t = if t.is_finite() { format!("{t:.3}") } else { "null".into() };
        writeln!(w, "{{\"seq\":{},\"frag\":{},\"t\":{t},\"name\":\"{}\",\"debug\":\"{}\"}}", r.sequence, r.fragment, name(&r.msg), debug).unwrap();
    }
    let ents = p.entities();
    let names = p.names();
    let count = |n: &str| names.iter().filter(|x| *x == n).count();
    let summary = format!(
        "{{\"summary\":true,\"active\":{},\"active_at\":{},\"activations\":{:?},\"messages\":{},\"packetentities\":{},\"deltapacketentities\":{},\"clientdata\":{},\"moves\":{},\"read_errors\":{},\"refused\":{},\"entities_last_frame\":{},\"player_origin\":{:?},\"path\":{:.1},\"sent\":{:?},\"pong_ms\":{}}}",
        p.active(),
        active_at.map_or("null".into(), |t| format!("{t:.3}")),
        activations.iter().map(|t| (t * 1000.0).round() / 1000.0).collect::<Vec<_>>(),
        p.log.len(),
        p.log.iter().filter(|r| matches!(&r.msg, csrs_msg::svc::Svc::PacketEntities(pe) if pe.delta_from.is_none())).count(),
        p.log.iter().filter(|r| matches!(&r.msg, csrs_msg::svc::Svc::PacketEntities(pe) if pe.delta_from.is_some())).count(),
        count("ClientData"),
        p.moves,
        p.read_errors.len(),
        p.refused,
        ents.len(),
        p.clientdata_origin().unwrap_or_default(),
        path,
        p.sent_commands,
        pong_summary(&mut pongs),
    );
    writeln!(w, "{summary}").unwrap();
    println!("{summary}");
    for e in p.read_errors.iter().take(5) {
        eprintln!("read error: {e}");
    }
}

/// `--interp`: (server time, players' numbers and origins) per packet read, oldest first.
type History = std::collections::VecDeque<(f64, Vec<(i32, [f32; 3])>)>;
/// (packets kept, seconds since the newest arrived, interpolation time): see `--interp`.
type Seen<'a> = (&'a History, f64, f64);

/// Where player `n` is drawn with interpolation: the client clock is the newest packet's time plus the time since it
/// arrived, held between the two newest packet times; the target is where it was `interp` before that, interpolated
/// between the packets around it (the oldest kept if none is older).
fn drawn(n: i32, (h, since, interp): Seen) -> Option<[f32; 3]> {
    let newest = h.back()?.0;
    let oldest_clock = if h.len() > 1 { h[h.len() - 2].0 } else { newest };
    let t = (newest + since).clamp(oldest_clock, newest) - interp;
    let at = |k: usize| h[k].1.iter().find(|(m, _)| *m == n).map(|(_, o)| *o);
    let after = h.iter().position(|(pt, _)| *pt >= t).unwrap_or(h.len() - 1);
    if after == 0 {
        return at(0);
    }
    let (t0, t1) = (h[after - 1].0, h[after].0);
    let (a, b) = (at(after - 1)?, at(after)?);
    let f = if t1 > t0 { ((t - t0) / (t1 - t0)).clamp(0.0, 1.0) as f32 } else { 1.0 };
    Some([a[0] + f * (b[0] - a[0]), a[1] + f * (b[1] - a[1]), a[2] + f * (b[2] - a[2])])
}

/// The view angles from the probe's eye to `dz` units above the nearest other player's origin (`--aim`), as the
/// engine reads them (pitch positive down); with `seen`, at that player's interpolated origin (`--interp`).
fn aim_at(p: &Probe, dz: f32, seen: Option<Seen>) -> Option<[f32; 3]> {
    let me = p.player_number()?;
    let (o, v) = (p.clientdata_origin()?, p.clientdata_view_ofs()?);
    let eye = [o[0] + v[0], o[1] + v[1], o[2] + v[2]];
    let target = p
        .entities()
        .into_iter()
        .filter(|e| (1..=32).contains(&e.number) && e.number != me && e.modelindex != 0)
        .min_by(|a, b| dist2(a.origin, eye).total_cmp(&dist2(b.origin, eye)))?;
    let origin = match seen {
        Some(s) => drawn(target.number, s)?,
        None => target.origin,
    };
    let (dx, dy, dz) = (origin[0] - eye[0], origin[1] - eye[1], origin[2] + dz - eye[2]);
    Some([-dz.atan2((dx * dx + dy * dy).sqrt()).to_degrees(), dy.atan2(dx).to_degrees(), 0.0])
}

/// The angles of the last `svc_setangle` read (16-bit angles, `MSG_ReadBitAngle`).
fn set_angle(p: &Probe) -> Option<[f32; 3]> {
    p.log.iter().rev().find_map(|r| match &r.msg {
        csrs_msg::svc::Svc::SetAngle(a) => Some(a.map(|x| f32::from(x) * (360.0 / 65536.0))),
        _ => None,
    })
}

fn dist2(a: [f32; 3], b: [f32; 3]) -> f32 {
    (0..3).map(|k| (a[k] - b[k]) * (a[k] - b[k])).sum()
}

fn die(msg: &str) -> ! {
    eprintln!("csrs-probe: {msg}");
    std::process::exit(2)
}

/// `[median, 90th percentile, count]` of the pong times in milliseconds, `null` without any.
fn pong_summary(v: &mut [f64]) -> String {
    if v.is_empty() {
        return "null".into();
    }
    v.sort_by(f64::total_cmp);
    let q = |f: f64| v[((v.len() as f64 * f) as usize).min(v.len() - 1)];
    format!("[{:.2},{:.2},{}]", q(0.5), q(0.9), v.len())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pong_summary_is_median_p90_and_count() {
        assert_eq!(super::pong_summary(&mut []), "null");
        let mut v: Vec<f64> = (1..=10).rev().map(f64::from).collect();
        assert_eq!(super::pong_summary(&mut v), "[6.00,10.00,10]");
    }

    #[test]
    fn drawn_interpolates_interp_behind_the_client_clock() {
        let h: std::collections::VecDeque<_> = [(1.0, vec![(2, [0.0, 0.0, 0.0])]), (1.1, vec![(2, [10.0, 0.0, 0.0])]), (1.2, vec![(2, [20.0, 0.0, 0.0])])].into();
        // The clock held at the newest packet (1.2), 0.15 behind: halfway between the first two packets.
        assert_eq!(drawn(2, (&h, 0.5, 0.15)), Some([5.0, 0.0, 0.0]));
        // A clock below the second newest packet is held there (1.1): 0.05 behind it, halfway again.
        assert_eq!(drawn(2, (&h, -0.5, 0.05)), Some([5.0, 0.0, 0.0]));
        // Older than every packet: the oldest.
        assert_eq!(drawn(2, (&h, 0.0, 1.0)), Some([0.0, 0.0, 0.0]));
        assert_eq!(drawn(3, (&h, 0.0, 0.1)), None);
    }
}
