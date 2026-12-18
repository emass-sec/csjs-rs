// SPDX-License-Identifier: GPL-3.0-or-later
//! The lent context (rule 4, `docs/game-interface.md` section 20.2; review H1 and H2): the engine context of the call
//! into C in progress, published to the trampolines as a raw pointer for exactly that call.
//!
//! C has no way to pass the context back to the engine functions it calls, so the adapter keeps it per thread, as the
//! spike did (`experiments/game-interface-spike/src/cabi.rs`). The pointer is type-erased to
//! `dyn Context<Store = CEdictStore>` so [`crate::CGame`] works with any context the engine gives it.
//!
//! **The discipline, enforced here rather than by comments:**
//! - [`with_active`] is the only way to publish, and it takes a `&mut` the caller holds: the published pointer is
//!   always a child of a live borrow, and the caller cannot use that borrow until the call into C returns. The
//!   previous value is restored on every exit, unwinding included.
//! - [`try_cx`] (and [`with_cx`]) **take** the published pointer while their closure holds the `&mut` made from it,
//!   and put it back afterwards. A trampoline reached while that closure runs finds nothing published and is
//!   refused, unless the closure republished its own `&mut` with [`with_active`] for a nested call into C. So every
//!   `&mut` made here is a child of the one below it on the stack, at any depth.
//! - [`nothing_lent`] calls into C with nothing published (`GameShutdown`, the library's load-time calls).
//! - [`with_query_lent`] calls into C during the network frame (`AddToFullPack` and the other network events,
//!   `docs/game-interface.md` 18.8) with the engine's read-only [`Query`] published instead of a context. The
//!   read-only trampolines answer from either through [`with_query!`]; every other slot finds no context and is
//!   refused, so the network frame cannot change the simulation, as the native interface promises.

use core::ptr::NonNull;
use std::cell::Cell;

use csrs_game::{Context, Query};

use crate::report;
use crate::store::CEdictStore;

/// The context type the trampolines see.
pub(crate) type DynCx = dyn Context<Store = CEdictStore>;

thread_local! {
    /// The published context, its lifetime erased; `None` outside calls into C, and while a trampoline uses it.
    static ACTIVE: Cell<Option<NonNull<DynCx>>> = const { Cell::new(None) };
}

/// The query type the trampolines see during the network frame.
pub(crate) type DynQuery = dyn Query<Store = CEdictStore>;

thread_local! {
    /// The published query (network frame only), as [`ACTIVE`] for the context.
    static QUERY: Cell<Option<NonNull<DynQuery>>> = const { Cell::new(None) };
}

struct RestoreQuery(Option<NonNull<DynQuery>>);

impl Drop for RestoreQuery {
    fn drop(&mut self) {
        QUERY.set(self.0);
    }
}

/// Runs `f` (a network-frame call into C) with `q` lent to the read-only trampolines and no context lent.
pub(crate) fn with_query_lent<'a, R>(q: &'a mut (dyn Query<Store = CEdictStore> + 'a), f: impl FnOnce() -> R) -> R {
    let p: NonNull<dyn Query<Store = CEdictStore> + 'a> = NonNull::from(q);
    // SAFETY: as in `with_active`: only the lifetime bound changes; used through `try_query` while `f` runs, and
    // removed on every exit.
    let p: NonNull<DynQuery> = unsafe { core::mem::transmute::<NonNull<dyn Query<Store = CEdictStore> + 'a>, NonNull<DynQuery>>(p) };
    let _restore = RestoreQuery(QUERY.replace(Some(p)));
    nothing_lent(f)
}

/// As [`try_cx`], for the lent query.
pub(crate) fn try_query<R>(f: impl FnOnce(&mut DynQuery) -> R) -> Option<R> {
    let p = QUERY.take()?;
    let _restore = RestoreQuery(Some(p));
    // SAFETY: as in `try_cx`: published by `with_query_lent` from a `&mut` whose owner is suspended in the call into
    // C, and taken out of the cell while this `&mut` lives.
    let q = unsafe { &mut *p.as_ptr() };
    Some(f(q))
}

/// A read-only trampoline's engine access: the lent context if there is one, else the network frame's query, else
/// `refused` (counted). The body only uses [`Query`] methods; it is expanded once for each source (no trait
/// upcasting at this crate's MSRV), so it must borrow, not move, what it captures.
macro_rules! with_query {
    ($slot:expr, $refused:expr, |$q:ident| $body:expr) => {{
        if let Some(r) = $crate::active::try_cx(|$q| $body) {
            r
        } else if let Some(r) = $crate::active::try_query(|$q| $body) {
            r
        } else {
            $crate::report::refused($slot);
            $refused
        }
    }};
}
pub(crate) use with_query;

/// Restores a value on drop.
struct Restore(Option<NonNull<DynCx>>);

impl Drop for Restore {
    fn drop(&mut self) {
        ACTIVE.set(self.0);
    }
}

/// Runs `f` (a call into C) with `cx` lent to the trampolines.
pub(crate) fn with_active<'a, R>(cx: &'a mut (dyn Context<Store = CEdictStore> + 'a), f: impl FnOnce() -> R) -> R {
    let p: NonNull<dyn Context<Store = CEdictStore> + 'a> = NonNull::from(cx);
    // SAFETY: only the trait object's lifetime bound changes (same layout). The pointer is used only through `try_cx`
    // while `f` runs, `f` returns before `cx`'s borrow ends, and `Restore` removes it on every exit.
    let p: NonNull<DynCx> = unsafe { core::mem::transmute::<NonNull<dyn Context<Store = CEdictStore> + 'a>, NonNull<DynCx>>(p) };
    let _restore = Restore(ACTIVE.replace(Some(p)));
    f()
}

/// Runs `f` (a call into C) with nothing lent: an engine call from it is refused and counted.
pub(crate) fn nothing_lent<R>(f: impl FnOnce() -> R) -> R {
    let _restore = Restore(ACTIVE.replace(None));
    f()
}

/// Whether a context is lent now.
pub(crate) fn is_active() -> bool {
    ACTIVE.get().is_some()
}

/// The engine context for a trampoline of `slot`, for the duration of `f`; `refused` (and the refusal counted) when
/// none is lent.
pub(crate) fn with_cx<R>(slot: usize, refused: R, f: impl FnOnce(&mut DynCx) -> R) -> R {
    try_cx(f).unwrap_or_else(|| {
        report::refused(slot);
        refused
    })
}

/// As [`with_cx`], for a callback that is not an engine table slot (the `playermove_t` functions): `None`, and
/// nothing counted, when no context is lent.
pub(crate) fn try_cx<R>(f: impl FnOnce(&mut DynCx) -> R) -> Option<R> {
    // Taken, not copied: while `f` holds the `&mut` below, nothing else can make one from the same pointer.
    let p = ACTIVE.take()?;
    let _restore = Restore(Some(p));
    // SAFETY: published by `with_active` from a `&mut` whose owner is suspended in the call into C that reached this
    // trampoline, so that borrow is not used while this one lives. The pointer was taken out of the cell, so no other
    // `&mut` is made from it until `_restore` puts it back after `f` returns. A nested call into C from `f` publishes
    // a reborrow of this `&mut` (`with_active`), a child of it.
    let cx = unsafe { &mut *p.as_ptr() };
    Some(f(cx))
}
