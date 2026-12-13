// SPDX-License-Identifier: GPL-3.0-or-later
//! The scoped context (rule 4): the engine context of the call into C in progress, published to the trampolines as
//! a raw pointer for exactly that call.
//!
//! C has no way to pass the context back to the engine functions it calls, so the adapter keeps it per thread, as the
//! spike did (`experiments/game-interface-spike/src/cabi.rs`, checked under Miri). The pointer is type-erased to
//! `dyn Context<Store = CEdictStore>` so [`crate::CGame`] works with any context the engine gives it.
//!
//! - [`with_active`] publishes a context around a call into C and restores the previous value afterwards (also
//!   when unwinding), so nested calls into C see the right one.
//! - [`withdrawn`] clears it around a hook (`SetAbsBox`, `OnFreeEntPrivateData`): the engine is in the middle of a
//!   service and holds its context, so a re-entry from C must be refused, not allowed to alias it.
//! - [`with_cx`] is how a trampoline reaches the engine. It derives a `&mut` from the raw pointer for the duration
//!   of its closure only, and the closure never calls into C (rule 4), so two such references never coexist.

use core::ptr::NonNull;
use std::cell::Cell;

use csrs_game::Context;

use crate::report;
use crate::store::CEdictStore;

/// The context type the trampolines see.
pub type DynCx = dyn Context<Store = CEdictStore>;

thread_local! {
    /// The published context, its lifetime erased; `None` outside calls into C and during hooks.
    static ACTIVE: Cell<Option<NonNull<DynCx>>> = const { Cell::new(None) };
}

/// Restores the previous value on drop.
struct Restore(Option<NonNull<DynCx>>);

impl Drop for Restore {
    fn drop(&mut self) {
        ACTIVE.set(self.0);
    }
}

/// Runs `f` (a call into C) with `cx` published for the trampolines.
pub fn with_active<'a, C, R>(cx: &'a mut C, f: impl FnOnce() -> R) -> R
where
    C: Context<Store = CEdictStore> + 'a,
{
    let p: NonNull<dyn Context<Store = CEdictStore> + 'a> = NonNull::from(cx as &mut (dyn Context<Store = CEdictStore> + 'a));
    // SAFETY: only the trait object's lifetime bound changes (same layout). The pointer is used only through
    // `with_cx` while `f` runs, and `f` returns before `cx`'s borrow ends; `Restore` removes it on every exit.
    let p: NonNull<DynCx> = unsafe { core::mem::transmute::<NonNull<dyn Context<Store = CEdictStore> + 'a>, NonNull<DynCx>>(p) };
    let _restore = Restore(ACTIVE.replace(Some(p)));
    f()
}

/// Runs `f` (a hook into C, or a call that must not reach the engine) with no context published.
pub fn withdrawn<R>(f: impl FnOnce() -> R) -> R {
    let _restore = Restore(ACTIVE.replace(None));
    f()
}

/// Whether a context is published.
pub fn is_active() -> bool {
    ACTIVE.get().is_some()
}

/// The engine context for a trampoline of `slot`, for the duration of `f`; `refused` (and the refusal counted) when
/// none is published. `f` must not call into C.
pub fn with_cx<R>(slot: usize, refused: R, f: impl FnOnce(&mut DynCx) -> R) -> R {
    try_cx(f).unwrap_or_else(|| {
        report::refused(slot);
        refused
    })
}

/// As [`with_cx`], for a callback that is not an engine table slot (the `playermove_t` functions): `None`, and
/// nothing counted, when no context is published.
pub fn try_cx<R>(f: impl FnOnce(&mut DynCx) -> R) -> Option<R> {
    let p = ACTIVE.get()?;
    // SAFETY: published by `with_active` from a live `&mut` that its owner does not use until the call into C
    // returns; cleared while hooks run. This reference lives only for `f`, which does not call into C, so no
    // trampoline makes a second one while it lives. Engine services that reach C (the store's hooks) do so through
    // `withdrawn`, never through this pointer.
    let cx = unsafe { &mut *p.as_ptr() };
    Some(f(cx))
}
