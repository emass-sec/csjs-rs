// SPDX-License-Identifier: GPL-3.0-or-later
//! Inputs from the game library that are not in `playermove_t`: ReGameDLL's cvars, the per-player
//! API fields of `CCSPlayer`, and the round state. ReGameDLL reads them from its own globals and
//! from the player object inside `PM_Move`; here the host passes them in.

/// `PlayerMovementVersion` (`pm_shared/pm_defs.h`): `(major << 16) | (minor << 8) | patch`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord)]
pub struct MovementVersion(pub u32);

impl MovementVersion {
    pub const fn new(major: u8, minor: u8, patch: u8) -> Self {
        MovementVersion((major as u32) << 16 | (minor as u32) << 8 | patch as u32)
    }
    pub fn is_less_than(self, major: u8, minor: u8) -> bool {
        self < Self::new(major, minor, 0)
    }
    pub fn is_at_least(self, major: u8, minor: u8) -> bool {
        !self.is_less_than(major, minor)
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GameInputs {
    // cvars (dlls/game.cpp; the values are the C static initialisers)
    /// `mp_flymove_method` (:195)
    pub flymove_method: f32,
    /// `mp_stamina_restore_rate` (:196). A value above 0 needs `powf`, deferred (D16): unsupported.
    pub stamina_restore_rate: f32,
    /// `mp_unduck_method` (:146)
    pub unduck_method: f32,
    /// `mp_freezetime_duck`, `mp_freezetime_jump` (:175-176)
    pub freezetime_duck: f32,
    pub freezetime_jump: f32,
    /// `mp_jump_height` (:177)
    pub jump_height: f32,
    /// `sv_autobunnyhopping`, `sv_enablebunnyhopping` (:169-170)
    pub autobunnyhopping: f32,
    pub enablebunnyhopping: f32,
    /// `CSGameRules()->IsFreezePeriod()`; only read when a freezetime cvar is 0.
    pub freeze_period: bool,
    // CCSPlayer API fields (public/regamedll/API/CSPlayer.h; the constructor zeroes them)
    pub movement_version: MovementVersion,
    pub duck_speed_multiplier: f32,
    pub jump_height_override: f32,
    pub long_jump_height: f32,
    pub long_jump_force: f32,
    pub auto_bunny_hopping: bool,
    pub mega_bunny_jumping: bool,
}

impl Default for GameInputs {
    /// The reference server's values in every recording: cvar defaults, a fresh player object.
    fn default() -> Self {
        GameInputs {
            flymove_method: 0.0,
            stamina_restore_rate: 0.0,
            unduck_method: 0.0,
            freezetime_duck: 1.0,
            freezetime_jump: 1.0,
            jump_height: 45.0,
            autobunnyhopping: 0.0,
            enablebunnyhopping: 0.0,
            freeze_period: false,
            movement_version: MovementVersion(0),
            duck_speed_multiplier: 0.0,
            jump_height_override: 0.0,
            long_jump_height: 0.0,
            long_jump_force: 0.0,
            auto_bunny_hopping: false,
            mega_bunny_jumping: false,
        }
    }
}
