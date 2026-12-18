// SPDX-License-Identifier: GPL-3.0-or-later
//! The spike's checks: the same engine code drives both games to the same result and the same call structure.

use game_interface_spike::cabi::{fake_c_game, CGame, CHooks, CStore, REFUSED};
use game_interface_spike::engine::{Cx, Log, Server};
use game_interface_spike::native::{Movers, NativeHooks, NativeStore};
use game_interface_spike::{EntityId, EntityStore, Game, Record};

const CAP: usize = 64;
const RESERVED: u32 = 2; // world and one player slot
const DT: f64 = 0.01;

/// Origins and abs boxes of the live entities, and the slot serials: what both runs must agree on.
fn state<S: EntityStore>(store: &S, slots: &[game_interface_spike::engine::Slot]) -> Vec<String> {
    (0..store.len() as u32)
        .map(|i| {
            let s = slots[i as usize];
            let r = store.rec(i);
            format!("{i}.{} free={} o={:?} abs={:?}", s.serial, s.free, r.origin(), r.abs_box())
        })
        .collect()
}

fn run_native(frames: usize) -> (Vec<String>, Log, Movers) {
    let mut sv = Server::new(NativeStore::new(CAP), NativeHooks, RESERVED);
    let mut game = Movers { life: 3, ..Movers::default() };
    for _ in 0..4 {
        sv.spawn(&mut game).unwrap();
    }
    for _ in 0..frames {
        sv.frame(&mut game, DT);
    }
    (state(&sv.store, &sv.slots), sv.log, game)
}

fn run_c(frames: usize, misbehave: bool) -> (Vec<String>, Log) {
    let store = CStore::new(CAP);
    let (mut game, hooks): (CGame, CHooks) = CGame::new(&store);
    // The store must not move after the C game got pointers into it: box the server and re-point the adapter.
    let mut sv = Box::new(Server::new(store, hooks, RESERVED));
    let (g2, h2) = CGame::new(&sv.store);
    game.game = g2.game;
    sv.hooks = h2;
    fake_c_game::LIFE.set(3);
    fake_c_game::MISBEHAVE.set(misbehave);
    for _ in 0..4 {
        sv.spawn(&mut game).unwrap();
    }
    for _ in 0..frames {
        sv.frame(&mut game, DT);
    }
    fake_c_game::MISBEHAVE.set(false);
    (state(&sv.store, &sv.slots), std::mem::take(&mut sv.log))
}

/// The call structure: depth and service, without arguments.
fn shape(log: &Log) -> Vec<String> {
    log.iter().map(|(d, s)| format!("{d} {}", s.split(' ').next().unwrap())).collect()
}

#[test]
fn both_games_reach_the_same_state() {
    let (n, _, game) = run_native(60);
    let (c, _) = run_c(60, false);
    assert_eq!(n, c);
    assert_eq!(game.stale_seen, 0);
    assert_eq!(REFUSED.get(), 0);
    // Four movers lived three thinks each, then each left one child: 4 children alive, 4 private entries left.
    assert_eq!(game.private.len(), 4);
    assert_eq!(fake_c_game::private_count(), 4);
}

#[test]
fn nesting_matches_the_measured_shape() {
    let (_, nlog, _) = run_native(60);
    let (_, clog) = run_c(60, false);
    // Think > set_origin > abs_box (SetOrigin > SetAbsBox) and remove > on_free (RemoveEntity > OnFreeEntPrivateData),
    // at the same depths in both, from the first spawn to the last think.
    assert_eq!(shape(&nlog), shape(&clog));
    let f = shape(&nlog);
    assert!(f.windows(3).any(|w| w == ["0 spawn", "1 set_size", "2 abs_box"]));
    assert!(f.windows(3).any(|w| w == ["0 think", "1 set_origin", "2 abs_box"]));
    assert!(f.windows(2).any(|w| w == ["1 remove", "2 on_free"]));
}

#[test]
fn stale_handles_and_the_reuse_rule() {
    let mut sv = Server::new(NativeStore::new(CAP), NativeHooks, RESERVED);
    let mut game = Movers { life: 1000, ..Movers::default() };
    let a = sv.spawn(&mut game).unwrap();
    sv.time = 5.0;
    {
        let mut cx = sv.cx();
        cx.remove(a);
        assert!(cx.resolve(a).is_none(), "a freed handle is stale");
        // Within 0.5 s of the free (and after 2 s of server time) the slot is not reused.
        let b = cx.create().unwrap();
        assert_ne!(b.index, a.index);
    }
    sv.time = 5.6;
    let mut cx = sv.cx();
    let c = cx.create().unwrap();
    assert_eq!(c.index, a.index, "reused after 0.5 s");
    assert_eq!(c.serial, a.serial + 1);
    assert!(cx.resolve(a).is_none(), "the old handle stays stale after reuse");
    assert!(cx.ent(EntityId { index: a.index, serial: a.serial }).is_none());
    assert!(cx.ent(c).is_some());
}

#[test]
fn early_reuse_during_the_first_two_seconds() {
    let mut sv = Server::new(NativeStore::new(CAP), NativeHooks, RESERVED);
    let mut cx = sv.cx();
    // At load time (free time under 2 s) a freed slot is reused at once: 50 times on one slot in the call logs.
    let a = cx.create().unwrap();
    cx.remove(a);
    let b = cx.create().unwrap();
    assert_eq!((b.index, b.serial), (a.index, a.serial + 1));
}

#[test]
fn a_hook_cannot_reenter_the_engine() {
    let (_, _) = run_c(30, true);
    assert!(REFUSED.get() > 0, "set_abs_box tried to call set_origin and was refused");
}

/// Thinks once per entity; the first think creates one more entity that is due at once.
#[derive(Default)]
struct Spawner {
    thinks: Vec<(u32, f64)>,
}

impl Game<NativeStore, NativeHooks> for Spawner {
    fn spawn(&mut self, cx: &mut Cx<'_, NativeStore, NativeHooks>, e: EntityId) {
        cx.ent_mut(e).unwrap().set_nextthink(0.05);
    }
    fn think(&mut self, cx: &mut Cx<'_, NativeStore, NativeHooks>, e: EntityId) {
        self.thinks.push((e.index, cx.time));
        if self.thinks.len() == 1 {
            let c = cx.create().unwrap();
            let now = cx.time as f32;
            cx.ent_mut(c).unwrap().set_nextthink(now);
        }
    }
}

#[test]
fn entities_created_in_a_frame_think_in_that_frame() {
    let mut sv = Server::new(NativeStore::new(CAP), NativeHooks, RESERVED);
    let mut game = Spawner::default();
    sv.spawn(&mut game).unwrap();
    for _ in 0..10 {
        sv.frame(&mut game, DT);
    }
    // The child (a higher slot) thought in the frame that created it, because the frame reads the slot count again.
    assert_eq!(game.thinks.len(), 2);
    assert_eq!(game.thinks[0].1, game.thinks[1].1);
    assert!(game.thinks[1].0 > game.thinks[0].0);
}
