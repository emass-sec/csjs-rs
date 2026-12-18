// SPDX-License-Identifier: GPL-3.0-or-later
//! The aliasing bug Miri found in the 5a adapter (S4 task 5b), kept as a regression case (accepted in task 5c).
//!
//! The 5a adapter published the store to its `extern "C"` trampolines as a pointer **derived from a shared
//! reference** to the store struct, then the engine took `&mut` to the same store for its next call. Under Stacked
//! Borrows that `&mut` invalidates the published pointer's tag, so the trampoline's next read through it is undefined
//! behaviour, even though it "works" natively. This file reproduces the pattern in a few lines.
//!
//! It is `#[ignore]`d because it is undefined behaviour on purpose: `experiments/miri/run.sh` runs it under Miri with
//! `--ignored` and **requires** Miri to report UB. If Miri ever stopped reporting it, the check would fail, and the
//! boundary tests would no longer prove what they claim. The fixed pattern (`Region`: the allocation's own raw base
//! pointer and capacity, never a reference) is what `src/cabi.rs` does and `tests/boundary.rs` exercises.

use std::cell::Cell;

struct Rec {
    x: i32,
}

struct Store {
    recs: Box<[Rec]>,
}

thread_local! {
    static PUBLISHED: Cell<*const Store> = const { Cell::new(core::ptr::null()) };
}

/// What the 5a trampoline did: reach a record through the published store pointer.
fn trampoline_record(i: usize) -> *mut Rec {
    let s = PUBLISHED.with(Cell::get);
    // SAFETY (as the 5a code believed): the store outlives every call that published it.
    unsafe { (*s).recs.as_ptr().add(i) as *mut Rec }
}

/// What the engine did next: take the store mutably for its own call, during which C calls back.
fn engine_call(store: &mut Store) -> i32 {
    store.recs[0].x += 1;
    let p = trampoline_record(0);
    unsafe { (*p).x }
}

#[test]
#[ignore = "undefined behaviour on purpose: run under Miri by experiments/miri/run.sh, which requires the UB report"]
fn the_5a_store_pointer_derived_from_a_reference_is_undefined_behaviour() {
    let mut store = Store { recs: vec![Rec { x: 0 }, Rec { x: 0 }].into_boxed_slice() };
    PUBLISHED.with(|p| p.set(&store as *const Store));
    // Natively this prints 1 and passes; under Miri the read in `trampoline_record` uses a tag `engine_call`'s `&mut`
    // retag has invalidated.
    assert_eq!(engine_call(&mut store), 1);
}
