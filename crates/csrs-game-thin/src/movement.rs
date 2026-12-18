// SPDX-License-Identifier: GPL-3.0-or-later
//! Player movement: `csrs-pmove` (S2) called live through the engine's own `playermove_t`
//! callbacks (`Callbacks`, the FFI world-query backend of `docs/world-query.md`).
//!
//! - **State lifetime.** One `PmState` for the process, as ReGameDLL's statics (`rgStuckLast`, the
//!   stuck check times, the wading step counter, the texture table) are one per library load. It
//!   survives players joining and leaving, reconnects and map changes; `PM_Init` (each map)
//!   rebuilds only what ReGameDLL's `PM_Init` rebuilds.
//! - **Inputs.** `GameInputs` comes from the registered cvars, read at every call, and from the
//!   player (S1 players have ReGameDLL's fresh-player defaults: movement version 0.0.0, no
//!   per-player overrides). No freeze period exists in S1.
//! - **Validation.** The counts and indices the movement code indexes with are checked before the
//!   call. A struct that fails is left unchanged and reported once per kind.

use core::ffi::c_int;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::Mutex;

use csrs_abi::consts::MAX_CLIENTS;
use csrs_abi::pm::{PlayerMove, MAX_MOVEENTS, MAX_PHYSENTS};
use csrs_pmove::{GameInputs, PmState};

use crate::game::Cvars;

static STATE: Mutex<Option<Box<PmState>>> = Mutex::new(None);

/// Runs `f` on the process-wide movement state. `None` if the state is in use (a re-entrant call,
/// which the engine never makes) — the caller then skips the work instead of deadlocking.
pub fn with_state<R>(f: impl FnOnce(&mut PmState) -> R) -> Option<R> {
    let mut guard = match STATE.try_lock() {
        Ok(g) => g,
        Err(std::sync::TryLockError::Poisoned(p)) => p.into_inner(),
        Err(std::sync::TryLockError::WouldBlock) => return None,
    };
    Some(f(guard.get_or_insert_with(Box::default)))
}

/// The inputs ReGameDLL reads outside `playermove_t`, from the live cvars.
pub fn inputs(cvars: Option<&Cvars>) -> GameInputs {
    let mut g = GameInputs::default();
    if let Some(c) = cvars {
        g.flymove_method = c.flymove_method.value();
        g.unduck_method = c.unduck_method.value();
        g.freezetime_duck = c.freezetime_duck.value();
        g.freezetime_jump = c.freezetime_jump.value();
        g.jump_height = c.jump_height.value();
        g.autobunnyhopping = c.autobunnyhopping.value();
        g.enablebunnyhopping = c.enablebunnyhopping.value();
    }
    // Rejected before gameplay (`Game::check_unsupported_settings`); never passed on.
    g.stamina_restore_rate = 0.0;
    g.freeze_period = false;
    g
}

/// Why a `playermove_t` was refused.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Invalid {
    PlayerIndex,
    PhysEnts,
    MoveEnts,
    VisEnts,
    TouchCount,
    MoveVars,
    OnGround,
}

/// Checks the fields `csrs-pmove` uses as indices or counts.
pub fn validate(pm: &PlayerMove) -> Result<(), Invalid> {
    let count_ok = |n: c_int, max: usize| n >= 0 && (n as usize) <= max;
    if pm.player_index < 0 || pm.player_index as usize >= MAX_CLIENTS {
        return Err(Invalid::PlayerIndex);
    }
    if !count_ok(pm.numphysent, MAX_PHYSENTS) || pm.numphysent < 1 {
        return Err(Invalid::PhysEnts);
    }
    if !count_ok(pm.nummoveent, MAX_MOVEENTS) {
        return Err(Invalid::MoveEnts);
    }
    if !count_ok(pm.numvisent, MAX_PHYSENTS) {
        return Err(Invalid::VisEnts);
    }
    if !count_ok(pm.numtouch, MAX_PHYSENTS) {
        return Err(Invalid::TouchCount);
    }
    if pm.movevars.is_null() {
        return Err(Invalid::MoveVars);
    }
    if pm.onground < -1 || pm.onground >= pm.numphysent {
        return Err(Invalid::OnGround);
    }
    Ok(())
}

static REPORTED: AtomicU32 = AtomicU32::new(0);

/// Reports an invalid struct once per kind (the engine would send the same one every frame).
pub fn report_once(kind: Invalid, print: impl FnOnce(&str)) {
    let bit = 1u32 << (kind as u32);
    if REPORTED.fetch_or(bit, Ordering::Relaxed) & bit == 0 {
        print(&format!("csjs-rs: PM_Move refused a playermove_t ({kind:?} out of range); the move was skipped\n"));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn boxed_pm() -> Box<PlayerMove> {
        // SAFETY: PlayerMove is plain old data (numbers, arrays, raw and optional function
        // pointers); all-zero is a valid value. Allocated on the heap (325 KB).
        unsafe {
            let layout = std::alloc::Layout::new::<PlayerMove>();
            let p = std::alloc::alloc_zeroed(layout) as *mut PlayerMove;
            assert!(!p.is_null());
            Box::from_raw(p)
        }
    }

    #[test]
    fn validation_catches_every_bad_index() {
        // SAFETY: plain old data.
        let mut mv: csrs_abi::pm::MoveVars = unsafe { core::mem::zeroed() };
        let mut pm = boxed_pm();
        pm.movevars = &mut mv;
        pm.numphysent = 1;
        pm.onground = -1;
        assert_eq!(validate(&pm), Ok(()));
        pm.player_index = 32;
        assert_eq!(validate(&pm), Err(Invalid::PlayerIndex));
        pm.player_index = -1;
        assert_eq!(validate(&pm), Err(Invalid::PlayerIndex));
        pm.player_index = 31;
        pm.numphysent = 601;
        assert_eq!(validate(&pm), Err(Invalid::PhysEnts));
        pm.numphysent = 0;
        assert_eq!(validate(&pm), Err(Invalid::PhysEnts));
        pm.numphysent = 600;
        pm.nummoveent = 65;
        assert_eq!(validate(&pm), Err(Invalid::MoveEnts));
        pm.nummoveent = 64;
        pm.numvisent = -1;
        assert_eq!(validate(&pm), Err(Invalid::VisEnts));
        pm.numvisent = 0;
        pm.numtouch = 601;
        assert_eq!(validate(&pm), Err(Invalid::TouchCount));
        pm.numtouch = 0;
        pm.onground = 600;
        assert_eq!(validate(&pm), Err(Invalid::OnGround));
        pm.onground = 599;
        assert_eq!(validate(&pm), Ok(()));
        pm.movevars = core::ptr::null_mut();
        assert_eq!(validate(&pm), Err(Invalid::MoveVars));
    }

    #[test]
    fn stamina_is_never_passed_on() {
        assert_eq!(inputs(None).stamina_restore_rate, 0.0);
        assert_eq!(inputs(None), GameInputs::default());
    }

    #[test]
    fn state_is_one_per_process() {
        with_state(|s| s.skip_step = 3).unwrap();
        assert_eq!(with_state(|s| s.skip_step), Some(3));
        with_state(|s| s.skip_step = 0).unwrap();
    }
}
