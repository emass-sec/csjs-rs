// SPDX-License-Identifier: GPL-3.0-or-later
//! The C boundary under Miri (S4 task 5b): what a C game can hand the engine that is not a live record, and what
//! must happen. These tests are written to be run with `cargo miri test` (experiments/miri/run.sh), where an
//! out-of-bounds read, a use of freed memory or an aliasing violation is an error; they also run natively.
//! They check the adapter's pointer handling, not ReGameDLL: Miri cannot run the i386 library, and this is no
//! substitute for the M1 integration test.

use game_interface_spike::cabi::{fake_c_game, CEntVars, CGame, CHooks, CStore, REFUSED};
use game_interface_spike::engine::Server;
use game_interface_spike::native::{Movers, NativeHooks, NativeStore};
use game_interface_spike::{EntityStore, Record};

const CAP: usize = 32;

fn c_server() -> (Box<Server<CStore, CHooks>>, CGame) {
    let store = CStore::new(CAP);
    let mut sv = Box::new(Server::new(store, CHooks { game: dummy_table() }, 2));
    let (game, hooks) = CGame::new(&sv.store);
    sv.hooks = hooks;
    (sv, game)
}

fn dummy_table() -> game_interface_spike::cabi::GameFuncs {
    let (g, _) = CGame::new(&CStore::new(1));
    g.game
}

fn reset() {
    fake_c_game::LIFE.set(3);
    fake_c_game::MISBEHAVE.set(false);
    fake_c_game::BAD_POINTERS.set(false);
    fake_c_game::KEEP_DEAD_POINTER.set(false);
    fake_c_game::DEAD.set(std::ptr::null_mut());
}

fn origins<S: EntityStore>(store: &S) -> Vec<[f32; 3]> {
    (0..store.len() as u32).map(|i| store.rec(i).origin()).collect()
}

#[test]
fn pointers_that_name_no_record_are_ignored_without_being_read() {
    reset();
    let mut native = Server::new(NativeStore::new(CAP), NativeHooks, 2);
    let mut movers = Movers { life: 3, ..Movers::default() };
    let (mut sv, mut game) = c_server();
    fake_c_game::BAD_POINTERS.set(true);
    for _ in 0..3 {
        native.spawn(&mut movers).unwrap();
        sv.spawn(&mut game).unwrap();
    }
    for _ in 0..40 {
        native.frame(&mut movers, 0.01);
        sv.frame(&mut game, 0.01);
    }
    fake_c_game::BAD_POINTERS.set(false);
    // Twelve bad calls per think changed nothing: the C run still matches the native one.
    assert_eq!(origins(&native.store), origins(&sv.store));
    assert_eq!(REFUSED.get(), 0, "bad pointers are not refusals: the context was there, the pointer named no record");
}

#[test]
fn a_kept_pointer_follows_the_slot_as_in_c() {
    reset();
    let (mut sv, mut game) = c_server();
    fake_c_game::KEEP_DEAD_POINTER.set(true);
    fake_c_game::LIFE.set(3);
    // Staggered: A dies first (its pointer is kept), B's child then reuses A's slot, and C, still alive, writes
    // through A's old pointer.
    for _ in 0..3 {
        sv.spawn(&mut game).unwrap();
        for _ in 0..3 {
            sv.frame(&mut game, 0.01);
        }
    }
    for _ in 0..40 {
        sv.frame(&mut game, 0.01);
    }
    fake_c_game::KEEP_DEAD_POINTER.set(false);
    // The write straight after the removal (a free slot) was ignored: no record holds 1e6.
    assert!(origins(&sv.store).iter().all(|o| o[0] < 1.0e5), "{:?}", origins(&sv.store));
    // The removed movers' slots were reused by their children (load-time reuse), and the kept pointer then moved
    // whatever lived there: C's behaviour, kept, and memory-safe because records never move or get freed.
    assert!(origins(&sv.store).iter().any(|o| o[0] == -50.0), "{:?}", origins(&sv.store));
}

#[test]
fn the_engine_table_after_shutdown_is_refused() {
    reset();
    let (mut sv, mut game) = c_server();
    let e = sv.spawn(&mut game).unwrap();
    let p = sv.store.ptr(e.index);
    let before = REFUSED.get();
    drop(sv);
    // The records are gone; a C timer firing now must not reach them.
    fake_c_game::call_engine_outside(p);
    fake_c_game::call_engine_outside(std::ptr::null_mut::<CEntVars>());
    assert_eq!(REFUSED.get(), before + 6);
}

#[test]
fn nested_callbacks_keep_one_live_context() {
    // think (C) > set_origin (engine) > set_abs_box (C hook, context withdrawn) > set_origin (refused), and
    // think > remove > on_free (C hook): Miri checks that no two mutable paths to the context or a record are used
    // at once along these chains.
    reset();
    let (mut sv, mut game) = c_server();
    fake_c_game::MISBEHAVE.set(true);
    for _ in 0..4 {
        sv.spawn(&mut game).unwrap();
    }
    let refused = REFUSED.get();
    for _ in 0..40 {
        sv.frame(&mut game, 0.01);
    }
    fake_c_game::MISBEHAVE.set(false);
    assert!(REFUSED.get() > refused);
    // The removals went through on_free: only the children's private data is left.
    assert_eq!(fake_c_game::private_count(), 4);
}
