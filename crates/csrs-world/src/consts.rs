// SPDX-License-Identifier: GPL-3.0-or-later
//! Engine constants the world queries use, with the header each comes from (`common/const.h`,
//! `engine/common/world.h`, `pm_shared/pm_defs.h`, `common/com_model.h`).

/// `CONTENTS_*` (`common/const.h:586-603`, `CONTENTS_NONE` from `engine/common/world.h:23`).
pub mod contents {
    pub const NONE: i32 = 0;
    pub const EMPTY: i32 = -1;
    pub const SOLID: i32 = -2;
    pub const WATER: i32 = -3;
    pub const SLIME: i32 = -4;
    pub const LAVA: i32 = -5;
    pub const SKY: i32 = -6;
    pub const ORIGIN: i32 = -7;
    pub const CLIP: i32 = -8;
    pub const CURRENT_0: i32 = -9;
    pub const CURRENT_90: i32 = -10;
    pub const CURRENT_180: i32 = -11;
    pub const CURRENT_270: i32 = -12;
    pub const CURRENT_UP: i32 = -13;
    pub const CURRENT_DOWN: i32 = -14;
    pub const TRANSLUCENT: i32 = -15;
    pub const LADDER: i32 = -16;
}

/// `SOLID_*` (`common/const.h:88-94`).
pub mod solid {
    pub const NOT: i32 = 0;
    pub const TRIGGER: i32 = 1;
    pub const BBOX: i32 = 2;
    pub const SLIDEBOX: i32 = 3;
    pub const BSP: i32 = 4;
    pub const CUSTOM: i32 = 5;
    pub const PORTAL: i32 = 6;
}

/// `MOVETYPE_*` used by the world code (`common/const.h:76`, `:82`), and `NONE` for tests.
pub mod movetype {
    pub const NONE: i32 = 0;
    pub const PUSH: i32 = 7;
    pub const PUSHSTEP: i32 = 13;
    pub const FOLLOW: i32 = 12;
}

/// `entvars_t::flags` bits the world code reads (`common/const.h:26-51`).
pub mod flags {
    pub const CLIENT: i32 = 1 << 3;
    pub const MONSTER: i32 = 1 << 5;
    pub const FAKECLIENT: i32 = 1 << 13;
    pub const MONSTERCLIP: i32 = 1 << 23;
    pub const WORLDBRUSH: i32 = 1 << 25;
}

/// `MOVE_*` trace types (`engine/common/world.h:19-21`); bits above 8 of the type are `ignoretrans`.
pub mod move_type {
    pub const NORMAL: i32 = 0;
    pub const NOMONSTERS: i32 = 1;
    pub const MISSILE: i32 = 2;
}

/// `PM_*` trace flags (`pm_shared/pm_defs.h:23-28`).
pub mod pm_flags {
    pub const NORMAL: i32 = 0;
    pub const STUDIO_IGNORE: i32 = 1 << 0;
    pub const STUDIO_BOX: i32 = 1 << 1;
    pub const GLASS_IGNORE: i32 = 1 << 2;
    pub const WORLD_ONLY: i32 = 1 << 3;
    pub const CUSTOM_IGNORE: i32 = 1 << 4;
}

/// `kRenderNormal` (`common/const.h`).
pub const RENDER_NORMAL: i32 = 0;

/// `DIST_EPSILON` (`common/com_model.h:572`): `1.0f / 32.0f`.
pub const DIST_EPSILON: f32 = 1.0 / 32.0;

/// `FRAC_EPSILON` as `pm_surface.c:21-22` redefines it: `1.0f / 32.0f`.
pub const SURF_EPSILON: f32 = 1.0 / 32.0;

/// `RankForContents` (`engine/common/world.h:82-103`): the priority of a brush entity's contents over the world's.
pub fn rank_for_contents(c: i32) -> i32 {
    use contents::*;
    match c {
        EMPTY => 0,
        WATER => 1,
        TRANSLUCENT => 2,
        CURRENT_0 => 3,
        CURRENT_90 => 4,
        CURRENT_180 => 5,
        CURRENT_270 => 6,
        CURRENT_UP => 7,
        CURRENT_DOWN => 8,
        SLIME => 9,
        LAVA => 10,
        SKY => 11,
        SOLID => 12,
        _ => 13,
    }
}

/// The `CONTENTS_CURRENT_*` range folded into `CONTENTS_WATER` by `SV_PointContents` (`sv_world.c:801-802`) and
/// `PM_PointContentsPmove` (`pm_trace.c:844-845`).
pub fn fold_current(c: i32) -> i32 {
    if (contents::CURRENT_DOWN..=contents::CURRENT_0).contains(&c) {
        contents::WATER
    } else {
        c
    }
}

/// Engine features (`host.features`, `engine/common/host.c:404-422`) that change world queries. Counter-Strike
/// gets only `ENGINE_STEP_POSHISTORY_LERP`, forced for the `cstrike` folder (`:410-411`): neither of these.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Features {
    /// `ENGINE_PHYSICS_PUSHER_EXT`: transformed boxes for brush entities pitched or rolled by a multiple of 90.
    pub pusher_ext: bool,
    /// `ENGINE_QUAKE_COMPATIBLE`: disables monster clip.
    pub quake_compatible: bool,
    /// `ENGINE_COMPENSATE_QUAKE_BUG`: `MOVETYPE_COMPOUND` stops inverting the child's pitch.
    pub compensate_quake_bug: bool,
}

/// `MODEL_HAS_ORIGIN` set in a brush model's flags (`csrs_bsp::model_flags::HAS_ORIGIN`).
pub fn model_flags_has_origin(flags: u32) -> bool {
    flags & csrs_bsp::model_flags::HAS_ORIGIN != 0
}

/// `check_angles` (`engine/common/world.h:105`): the angle truncated to `int` is +-90, +-180 or +-270.
pub fn check_angles(x: f32) -> bool {
    matches!(csrs_bsp::math::f2i(x), 90 | 180 | 270 | -90 | -180 | -270)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ranks_and_folding() {
        assert_eq!(rank_for_contents(contents::SOLID), 12);
        assert_eq!(rank_for_contents(contents::LADDER), 13);
        assert_eq!(rank_for_contents(contents::NONE), 13);
        assert_eq!(fold_current(contents::CURRENT_90), contents::WATER);
        assert_eq!(fold_current(contents::TRANSLUCENT), contents::TRANSLUCENT);
        assert!(check_angles(-90.7) && check_angles(270.0) && !check_angles(89.9) && !check_angles(f32::NAN));
    }
}
