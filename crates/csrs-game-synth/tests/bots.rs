// SPDX-License-Identifier: GPL-3.0-or-later
//! Fake clients (S4 task 6a, `csrs-engine/src/bot.rs`): `SV_FakeConnect` and `pfnRunPlayerMove` with the synthetic
//! game. The generator part is the point: the C engine draws a bot command's seed before its clock gate can refuse
//! the command (`sv_game.c:3822`), and the traced C sessions showed those refused seeds are the draws task 5c-4
//! could not place. The same draws must happen here, at the same point, one step each.

mod common;

use common::{engine, map};
use csrs_engine::bot::{BotMove, NotRun};
use csrs_game::{ClientId, EntFlags, EntityStore, Record};
use csrs_game_synth::Synth;

const LUMP: &str = r#"{ "classname" "worldspawn" }
{ "classname" "info_player_start" "origin" "0 0 40" }
{ "classname" "info_player_start" "origin" "40 0 40" }"#;

fn cmdstarts(e: &csrs_engine::Engine<csrs_game::NativeStore>) -> usize {
    e.calllog().lines.iter().filter(|l| l.name == "dll.CmdStart").count()
}

#[test]
fn a_fake_client_is_spawned_marked_and_named_like_c() {
    let mut e = engine(4);
    let mut g = Synth::default();
    e.init(&mut g);
    e.load_map(&mut g, "synth", &map(LUMP)).unwrap();
    let a = e.fake_connect(&mut g, "").expect("a free slot");
    let b = e.fake_connect(&mut g, "Bot").expect("a second slot");
    assert_eq!((a.index(), b.index()), (1, 2));
    let flags = e.store().get(1).unwrap().flags();
    assert!(flags.contains(EntFlags::CLIENT) && flags.contains(EntFlags::FAKECLIENT));
    // An empty name is `Bot`; a second `Bot` is numbered, as for any spawned duplicate.
    assert_eq!((e.clients()[0].name.as_str(), e.clients()[1].name.as_str()), ("Bot", "Bot (1)"));
    assert!(e.clients()[0].fake && e.clients()[0].spawned());
    // A network slot is never taken by a fake client: the next free one is the third.
    assert_eq!(e.find_empty_slot(), Some(ClientId(2)));
}

#[test]
fn refused_bot_commands_still_take_one_generator_step_each() {
    let mut e = engine(4);
    let mut g = Synth::default();
    e.init(&mut g);
    e.load_map(&mut g, "synth", &map(LUMP)).unwrap();
    e.set_calllog(true);
    for _ in 0..10 {
        e.frame(&mut g);
    }
    let c = ClientId(0);
    e.fake_connect(&mut g, "bot").unwrap();
    e.client_connect(&mut g, c, "bot").unwrap();
    e.game_put_in_server(&mut g, c);
    let mv = BotMove { msec: 10, forwardmove: 100.0, ..BotMove::default() };
    let mut refused = Vec::new();
    for n in 0..200 {
        e.frame(&mut g);
        let before = e.rng().clone();
        let starts = cmdstarts(&e);
        e.run_player_move(&mut g, c, &mv).unwrap();
        if cmdstarts(&e) == starts {
            // Refused by the gate: the seed was drawn and nothing else.
            let mut expect = before.clone();
            expect.next_raw();
            assert_eq!(e.rng().state(), expect.state(), "command {n}");
            refused.push(n);
        } else {
            assert_ne!(e.rng().state(), before.state(), "command {n} ran without drawing its seed");
        }
    }
    // The bot joined at host time 0.1 and ran 10 ms a frame; the first clock check (host time 1.0) starts its
    // clock and finds it 0.9 s ahead, more than the 0.5 s window: half a second of commands is refused, in a row.
    assert_eq!(refused.len(), 50, "{refused:?}");
    assert!(refused.windows(2).all(|w| w[1] == w[0] + 1));
}

#[test]
fn only_a_spawned_fake_client_moves_and_otherwise_nothing_is_drawn() {
    let mut e = engine(4);
    let mut g = Synth::default();
    e.init(&mut g);
    e.load_map(&mut g, "synth", &map(LUMP)).unwrap();
    e.connect(&mut g, ClientId(0), "human").unwrap();
    let before = e.rng().state().0;
    let mv = BotMove { msec: 10, ..BotMove::default() };
    assert_eq!(e.run_player_move(&mut g, ClientId(0), &mv), Err(NotRun::NotFake));
    assert_eq!(e.run_player_move(&mut g, ClientId(3), &mv), Err(NotRun::NotSpawned));
    assert_eq!(e.rng().state().0, before);
}

/// The engine's own generator calls in C order (S4 task 6a, from the traced C sessions): the `Netchan_Init` qport
/// at host start, the 16 challenge salts at `SV_SpawnServer`, one `Netchan_Setup` sequence per real join, and one
/// command seed per bot command, refused or not. Nothing else in between; no advancing to realign.
#[test]
fn the_engines_own_draws_follow_the_c_order_and_nothing_else() {
    use csrs_delta::{NoEncoder, Tables};
    use csrs_engine::net::{MemoryTransport, NetServer, Peer};
    use csrs_engine::time::{Clock, HostTimer, ManualClock};
    use csrs_game::XashRng;
    use csrs_probe::Probe;

    let mut expect = XashRng::new(1234);
    let mut e = engine(4);
    expect.random_long(1, 65535);
    assert_eq!(e.rng().state(), expect.state(), "Netchan_Init's qport is the first draw");

    let tables = Tables::from_delta_lst(include_bytes!("../../csrs-delta/tests/fixtures/synthetic-delta.lst")).unwrap();
    e.set_delta(tables.clone(), Box::new(NoEncoder));
    let mut g = Synth::default();
    e.init(&mut g);
    e.load_map(&mut g, "synth", &map(LUMP)).unwrap();
    for _ in 0..16 {
        expect.random_long(0, 0x7FFF_FFFE);
    }
    // Then the game's own draws, in `ServerActivate` (after the salts in C too): the synthetic game throws two
    // crates and a missile with random speeds.
    for (lo, hi) in [(-40.0, 40.0), (-40.0, 40.0), (150.0, 250.0), (-30.0, 30.0), (-300.0, 300.0), (-300.0, 300.0)] {
        expect.random_float(lo, hi);
    }
    assert_eq!(e.rng().state(), expect.state(), "the 16 salts at SV_SpawnServer, then the game's activation draws");

    // A real client joins over the transport: one draw, its channel's first outgoing sequence.
    let mut net = NetServer::new(tables.clone(), 4);
    let mut tr = MemoryTransport::default();
    let peer = Peer { id: 1, addr: [10, 0, 0, 1], port: 27005 };
    let mut clock = ManualClock(1.0);
    let mut timer = HostTimer::new(clock.now(), 100.0);
    let mut p = Probe::new("\\name\\probe\\rate\\100000\\cl_updaterate\\60", tables, 3);
    for d in p.start() {
        tr.inbox.push_back((peer, d));
    }
    for _ in 0..150 {
        if let Some(d) = p.tick() {
            tr.inbox.push_back((peer, d));
        }
        clock.advance(0.01);
        if let Some(f) = timer.poll(clock.now()) {
            net.frame(&mut e, &mut g, &mut tr, f);
        }
        for (_, d) in std::mem::take(&mut tr.outbox) {
            for r in p.receive(&d) {
                tr.inbox.push_back((peer, r));
            }
        }
    }
    assert!(p.active(), "the probe joined");
    expect.random_long(1, (1 << 27) - 1);
    assert_eq!(e.rng().state(), expect.state(), "one Netchan_Setup draw for the real join, nothing for its commands");

    // A standing bot: every command draws its seed first, refused or not, and its movement draws nothing more.
    let c = e.fake_connect(&mut g, "bot").map(|id| ClientId((id.index() - 1) as u8)).unwrap();
    e.client_connect(&mut g, c, "bot").unwrap();
    e.game_put_in_server(&mut g, c);
    let mv = BotMove { msec: 10, ..BotMove::default() };
    for _ in 0..120 {
        e.frame(&mut g);
        e.run_player_move(&mut g, c, &mv).unwrap();
        expect.random_long(0, 0x7FFF_FFFF);
    }
    assert_eq!(e.rng().state(), expect.state(), "one seed per bot command");
}

/// S4-R R9, the bot-command contract (`docs/bot-commands.md`): a native game's bot walks with no legacy hooks and no
/// `RunPlayerMove`. The synthetic game returns the same command for its bot each frame (`Game::bot_commands`); the
/// engine runs it after `StartFrame`, through the same path as `RunPlayerMove` (the seed drawn first, the clock gate).
#[test]
fn a_native_bot_walks_by_the_bot_command_contract() {
    let run = || {
        let mut e = engine(4);
        let mv = BotMove { msec: 10, forwardmove: 250.0, ..BotMove::default() };
        let mut g = Synth::default();
        e.init(&mut g);
        e.load_map(&mut g, "synth", &map(LUMP)).unwrap();
        e.set_calllog(true);
        let c = ClientId(0);
        e.fake_connect(&mut g, "bot").unwrap();
        e.client_connect(&mut g, c, "bot").unwrap();
        e.game_put_in_server(&mut g, c);
        // The game names its bot once it has one (the map's settle frames ran before).
        g.bot_move = Some((c, mv));
        let start = e.store().get(1).unwrap().origin();
        for _ in 0..300 {
            e.frame(&mut g);
        }
        let order: Vec<String> = e.calllog().lines.iter().map(|l| l.name).filter(|n| matches!(*n, "dll.StartFrame" | "dll.BotCommands" | "dll.CmdStart")).take(6).map(String::from).collect();
        let rng = format!("{:?}", e.rng().state());
        (start, e.store().get(1).unwrap().origin(), cmdstarts(&e), e.take_messages(), order, rng)
    };
    let (start, end, starts, messages, order, rng) = run();
    // Each frame: StartFrame, then the bot's command run inside the contract's step, before entity physics.
    assert_eq!(order[..3], ["dll.StartFrame", "dll.BotCommands", "dll.CmdStart"], "{order:?}");
    assert!((200..=300).contains(&starts), "{starts} commands ran; {messages:?} {order:?}");
    assert!(end[0] - start[0] > 100.0 && end[1] == start[1], "the bot did not walk: {start:?} -> {end:?}");
    assert!(!messages.iter().any(|m| m.contains("not run") || m.contains("refused")), "{messages:?}");
    // The same inputs, the same walk and the same generator: deterministic.
    let again = run();
    assert_eq!((again.1, again.2, again.5), (end, starts, rng));
}
