// SPDX-License-Identifier: GPL-3.0-or-later
//! Writes the synthetic seed corpora to `corpus/<target>/` (gitignored): every seed is built here
//! from the repository's synthetic fixtures, none comes from a capture or from game files.
//!   cargo run -p csrs-fuzz-common --bin seeds
use csrs_fuzz_common::*;
use csrs_signon::oob::{ClientOob, Connect, ServerOob};
use std::fs;
use std::path::Path;

fn write(target: &str, name: &str, bytes: &[u8]) {
    let dir = Path::new("corpus").join(target);
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join(name), bytes).unwrap();
}

fn main() {
    let (sign, sn) = signon();
    let (frame, fnb) = frame_msgs();
    let sign = masked(&sign, sn);
    let frame = masked(&frame, fnb);
    let (clc, cn) = clc_msgs();
    let clc = masked(&clc, cn);

    // lzss: plain bytes, and LZSS buffers of them.
    write("lzss", "signon", &sign);
    write("lzss", "signon.lzss", &csrs_lzss::compress(&sign).unwrap());
    write("lzss", "repeat.lzss", &csrs_lzss::compress(&[7u8; 300]).unwrap());

    // msg_svc: mode byte 0 = fresh client, 1 = signed on.
    write("msg_svc", "signon", &[[0].as_slice(), &sign].concat());
    write("msg_svc", "frame", &[[1].as_slice(), &frame].concat());
    write("msg_clc", "all", &clc);

    // delta_lst: the synthetic fixture.
    write("delta_lst", "synthetic", SYNTHETIC_DELTA_LST);

    // delta_fields: a few bytes per table.
    for m in 0..16u8 {
        write("delta_fields", &format!("t{m}"), &[m, 0xff, 0x13, 0x55, 0, 0xaa, 0x01, 0x80, 0x7f]);
    }

    // netchan and combined: the sign-on as fragments (LZSS) with frames, with and without the cookie.
    for (cookie, frag) in [(true, 128), (true, 1024), (false, 256)] {
        let dg = server_datagrams(&sign, &frame, cookie, frag);
        let name = format!("signon-{}-{frag}", if cookie { "cookie" } else { "plain" });
        write("netchan", &name, &[[if cookie { 2 } else { 0 }].as_slice(), &frame_bytes(&dg)].concat());
        if cookie {
            write("combined", &name, &frame_bytes(&dg));
        }
    }

    // signon_oob: every handshake datagram, without the 0xffffffff header, plus command text.
    let conn = Connect {
        protocol: 49,
        challenge: 7,
        protinfo: "\\d\\0\\v\\0.21\\uuid\\0123456789abcdef0123456789abcdef\\qport\\777\\ext\\3\\cookie\\123456789abcdef0".into(),
        userinfo: "\\name\\player\\password\\pw".into(),
    };
    let client = [
        ClientOob::GetChallenge,
        ClientOob::Info { protocol: 49 },
        ClientOob::Bandwidth { protocol: 49, size: 1400, challenge: Some(7) },
        ClientOob::Connect(conn),
    ];
    let server = [
        ServerOob::Challenge { challenge: 7, bandwidth_test: true },
        ServerOob::ClientConnect("\\ext\\3\\cheats\\0\\challenge\\7\\cookie\\123456789abcdef0".into()),
        signon::test_packet(64),
    ];
    for (i, m) in client.iter().enumerate() {
        write("signon_oob", &format!("c{i}"), &m.encode().unwrap()[4..]);
    }
    for (i, m) in server.iter().enumerate() {
        write("signon_oob", &format!("s{i}"), &m.encode().unwrap()[4..]);
    }
    for (i, m) in ServerOob::rejection("server is full\n").iter().enumerate() {
        write("signon_oob", &format!("r{i}"), &m.encode().unwrap()[4..]);
    }
    write("signon_oob", "cmd", b"say \"a // b\" {x} 'y',z // c\nreconnect;new\n");

    // signon_state: honest runs (deliver everything), with a level change, with faults.
    let honest: Vec<u8> = std::iter::once(1).chain(std::iter::repeat_n(0, 40)).collect();
    write("signon_state", "honest", &honest);
    let mut lc = honest.clone();
    lc.push(12);
    lc.extend(std::iter::repeat_n(0, 30));
    lc.extend([6, 0, 4, 0, 4, 0, 4, 0, 4, 0, 4]);
    write("signon_state", "levelchange", &lc);
    write("signon_state", "faults", &[3, 0, 4, 7, 1, 6, 0, 4, 8, 4, 4, 10, 2, 5, 9, 9, 99, 104, 97, 108, 108, 101, 110, 103, 101, 11, 5, 115, 112, 97, 119, 110, 13, 1, 14, 0, 15, 6]);

    // bsp_load: mode byte (bit 0: not a world, bit 1: entity patch), then a synthetic map from csrs-bsp's
    // testkit: the minimal world, its Blue Shift layout, animated textures, and a node reached twice.
    use csrs_bsp::testkit::{name16, Builder, DNode};
    let minimal = Builder::minimal();
    let mut blue = minimal.clone();
    blue.blue_shift = true;
    let mut anim = minimal.clone();
    anim.textures = vec![Some((name16("+0lava"), 16, 16)), Some((name16("+1lava"), 16, 16)), Some((name16("+alava"), 16, 16)), None];
    let mut dag = minimal.clone();
    dag.nodes.push(DNode { plane: 2, children: [-2, -1], ..DNode::default() });
    dag.nodes[0].children = [1, 2];
    dag.nodes[1].children = [2, -3];
    for (name, b) in [("minimal", &minimal), ("blueshift", &blue), ("anim", &anim), ("dag", &dag)] {
        for mode in 0..4u8 {
            write("bsp_load", &format!("{name}-{mode}"), &[[mode].as_slice(), &b.bytes()].concat());
        }
    }
}

fn frame_bytes(d: &[Vec<u8>]) -> Vec<u8> {
    frame(d)
}
