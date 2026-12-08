// SPDX-License-Identifier: GPL-3.0-or-later
//! User messages: the registration table and the eight HUD messages of the S1 slice.
//!
//! The registration list is the one the reference server's ReGameDLL produced (84 names and sizes,
//! ids 60-143), recorded by the S0.5 spy (`usermsgs.tsv`, private) and matching ReGameDLL's
//! `client.cpp` `LinkUserMessages` (the voice manager's two first). Registering all of them, in
//! this order, gives every message the same id as on the reference server, so recordings of
//! both libraries compare directly. Names and sizes are interface facts; no code is copied.
//!
//! Payload layouts follow `docs/golden-messages.md`. The encoders here are pure functions, tested
//! against the golden wire bytes below.

use crate::engine::Arg;

/// (name, size): -1 is variable size.
pub const USER_MESSAGES: [(&core::ffi::CStr, i32); 84] = [
    (c"VoiceMask", 8), (c"ReqState", 0), (c"CurWeapon", 3), (c"Geiger", 1), (c"Flashlight", 2),
    (c"FlashBat", 1), (c"Health", 1), (c"Damage", 12), (c"Battery", 2), (c"Train", 1),
    (c"HudTextPro", -1), (c"HudText", -1), (c"SayText", -1), (c"TextMsg", -1), (c"WeaponList", -1),
    (c"ResetHUD", 0), (c"InitHUD", 0), (c"ViewMode", 0), (c"GameTitle", 1), (c"DeathMsg", -1),
    (c"ScoreAttrib", 2), (c"ScoreInfo", 9), (c"TeamInfo", -1), (c"TeamScore", -1), (c"GameMode", 1),
    (c"MOTD", -1), (c"ServerName", -1), (c"AmmoPickup", 2), (c"WeapPickup", 1), (c"ItemPickup", -1),
    (c"HideWeapon", 1), (c"SetFOV", 1), (c"ShowMenu", -1), (c"ScreenShake", 6), (c"ScreenFade", 10),
    (c"AmmoX", 2), (c"SendAudio", -1), (c"RoundTime", 2), (c"Money", 5), (c"ArmorType", 1),
    (c"BlinkAcct", 1), (c"StatusValue", -1), (c"StatusText", -1), (c"StatusIcon", -1), (c"BarTime", 2),
    (c"ReloadSound", 2), (c"Crosshair", 1), (c"NVGToggle", 1), (c"Radar", 7), (c"Spectator", 2),
    (c"VGUIMenu", -1), (c"TutorText", -1), (c"TutorLine", -1), (c"TutorState", -1), (c"TutorClose", -1),
    (c"AllowSpec", 1), (c"BombDrop", 7), (c"BombPickup", 0), (c"ClCorpse", -1), (c"HostagePos", 8),
    (c"HostageK", 1), (c"HLTV", 2), (c"SpecHealth", 1), (c"ForceCam", 3), (c"ADStop", 0),
    (c"ReceiveW", 1), (c"CZCareer", -1), (c"CZCareerHUD", -1), (c"ShadowIdx", 4), (c"TaskTime", 4),
    (c"Scenario", -1), (c"BotVoice", 2), (c"BuyClose", 0), (c"SpecHealth2", 2), (c"BarTime2", 4),
    (c"ItemStatus", 1), (c"Location", -1), (c"BotProgress", -1), (c"Brass", -1), (c"Fog", 7),
    (c"ShowTimer", 0), (c"HudTextArgs", -1), (c"Account", 5), (c"HealthInfo", 5),
];

/// The ids the engine assigned, by name.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MsgIds {
    pub cur_weapon: i32,
    pub health: i32,
    pub weapon_list: i32,
    pub reset_hud: i32,
    pub init_hud: i32,
    pub score_info: i32,
    pub team_info: i32,
    pub set_fov: i32,
}

impl MsgIds {
    /// Picks the slice's ids out of the registration results (`ids[i]` for `USER_MESSAGES[i]`).
    pub fn from_registered(ids: &[i32]) -> MsgIds {
        let id = |name: &str| {
            USER_MESSAGES.iter().position(|(n, _)| n.to_bytes() == name.as_bytes()).and_then(|i| ids.get(i).copied()).unwrap_or(0)
        };
        MsgIds {
            cur_weapon: id("CurWeapon"),
            health: id("Health"),
            weapon_list: id("WeaponList"),
            reset_hud: id("ResetHUD"),
            init_hud: id("InitHUD"),
            score_info: id("ScoreInfo"),
            team_info: id("TeamInfo"),
            set_fov: id("SetFOV"),
        }
    }
}

/// One `WeaponList` entry: class name, primary ammo type and maximum, secondary ammo type and
/// maximum (-1 = none: passed to `pfnWriteByte` as -1, as the C library does; 0xff on the wire), HUD slot, position in the slot, weapon id, flags. The 29 entries the
/// reference server sends at signon (`docs/golden-messages.md`, WeaponList), in its order (by weapon id,
/// as recorded in S0.5 session 4).
pub struct WeaponInfo {
    pub name: &'static str,
    pub fields: [i32; 8],
}

macro_rules! w {
    ($n:literal, $a:expr, $b:expr, $c:expr, $d:expr, $e:expr, $f:expr, $g:expr, $h:expr) => {
        WeaponInfo { name: $n, fields: [$a, $b, $c, $d, $e, $f, $g, $h] }
    };
}

pub const WEAPON_LIST: [WeaponInfo; 29] = [
    w!("weapon_p228", 9, 52, -1, -1, 1, 3, 1, 0),
    w!("weapon_scout", 2, 90, -1, -1, 0, 9, 3, 0),
    w!("weapon_hegrenade", 12, 1, -1, -1, 3, 1, 4, 24),
    w!("weapon_xm1014", 5, 32, -1, -1, 0, 12, 5, 32),
    w!("weapon_c4", 14, 1, -1, -1, 4, 3, 6, 24),
    w!("weapon_mac10", 6, 100, -1, -1, 0, 13, 7, 0),
    w!("weapon_aug", 4, 90, -1, -1, 0, 14, 8, 0),
    w!("weapon_smokegrenade", 13, 1, -1, -1, 3, 3, 9, 24),
    w!("weapon_elite", 10, 120, -1, -1, 1, 5, 10, 0),
    w!("weapon_fiveseven", 7, 100, -1, -1, 1, 6, 11, 0),
    w!("weapon_ump45", 6, 100, -1, -1, 0, 15, 12, 0),
    w!("weapon_sg550", 4, 90, -1, -1, 0, 16, 13, 0),
    w!("weapon_galil", 4, 90, -1, -1, 0, 17, 14, 32),
    w!("weapon_famas", 4, 90, -1, -1, 0, 18, 15, 32),
    w!("weapon_usp", 6, 100, -1, -1, 1, 4, 16, 0),
    w!("weapon_glock18", 10, 120, -1, -1, 1, 2, 17, 0),
    w!("weapon_awp", 1, 30, -1, -1, 0, 2, 18, 0),
    w!("weapon_mp5navy", 10, 120, -1, -1, 0, 7, 19, 0),
    w!("weapon_m249", 3, 200, -1, -1, 0, 4, 20, 0),
    w!("weapon_m3", 5, 32, -1, -1, 0, 5, 21, 32),
    w!("weapon_m4a1", 4, 90, -1, -1, 0, 6, 22, 0),
    w!("weapon_tmp", 10, 120, -1, -1, 0, 11, 23, 0),
    w!("weapon_g3sg1", 2, 90, -1, -1, 0, 3, 24, 0),
    w!("weapon_flashbang", 11, 2, -1, -1, 3, 2, 25, 24),
    w!("weapon_deagle", 8, 35, -1, -1, 1, 1, 26, 0),
    w!("weapon_sg552", 4, 90, -1, -1, 0, 10, 27, 0),
    w!("weapon_ak47", 2, 90, -1, -1, 0, 1, 28, 0),
    w!("weapon_knife", -1, -1, -1, -1, 2, 1, 29, 0),
    w!("weapon_p90", 7, 100, -1, -1, 0, 8, 30, 0),
];

pub fn weapon_list(w: &WeaponInfo) -> Vec<Arg> {
    let mut a = vec![Arg::String(w.name.as_bytes().to_vec())];
    a.extend(w.fields.iter().map(|&v| Arg::Byte(v)));
    a
}
pub fn health(hp: f32) -> Vec<Arg> {
    // The client shows a byte; the game clamps before sending (golden-messages.md, Health).
    vec![Arg::Byte((hp.max(0.0) as i32).min(255))]
}
/// `CurWeapon` for a player with no active weapon: state, id and clip all 0.
pub fn cur_weapon_none() -> Vec<Arg> {
    vec![Arg::Byte(0), Arg::Byte(0), Arg::Byte(0)]
}
pub fn set_fov(fov: i32) -> Vec<Arg> {
    vec![Arg::Byte(fov)]
}
pub fn team_info(player: i32, team: &str) -> Vec<Arg> {
    vec![Arg::Byte(player), Arg::String(team.as_bytes().to_vec())]
}
pub fn score_info(player: i32, frags: i32, deaths: i32, team: i32) -> Vec<Arg> {
    vec![Arg::Byte(player), Arg::Short(frags), Arg::Short(deaths), Arg::Short(0), Arg::Short(team)]
}

/// The payload bytes the engine appends for these arguments (`docs/golden-messages.md`, "Wire
/// encoding of the arguments"). Used by the tests and by the S1 comparison tooling.
pub fn wire_bytes(args: &[Arg]) -> Vec<u8> {
    let mut out = Vec::new();
    for a in args {
        match a {
            Arg::Byte(v) | Arg::Char(v) => out.push(*v as u8),
            Arg::Short(v) | Arg::Entity(v) => out.extend_from_slice(&(*v as i16).to_le_bytes()),
            Arg::Long(v) => out.extend_from_slice(&v.to_le_bytes()),
            Arg::Angle(v) => out.push(((*v * 256.0 / 360.0) as i32 & 255) as u8),
            Arg::Coord(v) => out.extend_from_slice(&((*v * 8.0) as i32 as i16).to_le_bytes()),
            Arg::String(s) => {
                out.extend_from_slice(s);
                out.push(0);
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(s: &str) -> Vec<u8> {
        s.split_whitespace().map(|b| u8::from_str_radix(b, 16).unwrap()).collect()
    }

    /// Golden payloads from `docs/golden-messages.md` (recorded from the reference server).
    #[test]
    fn golden_payloads() {
        assert_eq!(wire_bytes(&health(100.0)), hex("64"));
        assert_eq!(wire_bytes(&cur_weapon_none()), hex("00 00 00"));
        assert_eq!(wire_bytes(&set_fov(90)), hex("5a"));
        assert_eq!(wire_bytes(&set_fov(0)), hex("00"));
        assert_eq!(wire_bytes(&team_info(1, "UNASSIGNED")), hex("01 55 4e 41 53 53 49 47 4e 45 44 00"));
        assert_eq!(wire_bytes(&team_info(2, "CT")), hex("02 43 54 00"));
        assert_eq!(wire_bytes(&team_info(1, "TERRORIST")), hex("01 54 45 52 52 4f 52 49 53 54 00"));
        assert_eq!(wire_bytes(&score_info(1, 0, 0, 0)), hex("01 00 00 00 00 00 00 00 00"));
        assert_eq!(wire_bytes(&score_info(2, 0, 0, 2)), hex("02 00 00 00 00 00 00 02 00"));
        assert_eq!(wire_bytes(&score_info(1, 0, 0, 1)), hex("01 00 00 00 00 00 00 01 00"));
    }

    fn weapon(n: &str) -> &'static WeaponInfo {
        WEAPON_LIST.iter().find(|w| w.name == n).unwrap()
    }

    #[test]
    fn golden_weapon_list() {
        // Three of the 29 rows of the golden table; the rest are checked live (S1 comparison).
        assert_eq!(wire_bytes(&weapon_list(&weapon("weapon_ak47"))), hex("77 65 61 70 6f 6e 5f 61 6b 34 37 00 02 5a ff ff 00 01 1c 00"));
        assert_eq!(wire_bytes(&weapon_list(&weapon("weapon_knife"))), hex("77 65 61 70 6f 6e 5f 6b 6e 69 66 65 00 ff ff ff ff 02 01 1d 00"));
        assert_eq!(wire_bytes(&weapon_list(&weapon("weapon_m249"))), hex("77 65 61 70 6f 6e 5f 6d 32 34 39 00 03 c8 ff ff 00 04 14 00"));
        assert_eq!(WEAPON_LIST.len(), 29);
        // Sent in weapon-id order, 1..=30 without 2 (the unused id), as the reference server does.
        let ids: Vec<i32> = WEAPON_LIST.iter().map(|w| w.fields[6]).collect();
        assert_eq!(ids, (1..=30).filter(|&i| i != 2).collect::<Vec<i32>>());
    }

    #[test]
    fn fixed_sizes_match_registration() {
        let size = |n: &str| USER_MESSAGES.iter().find(|(m, _)| m.to_bytes() == n.as_bytes()).unwrap().1;
        assert_eq!(wire_bytes(&health(100.0)).len() as i32, size("Health"));
        assert_eq!(wire_bytes(&cur_weapon_none()).len() as i32, size("CurWeapon"));
        assert_eq!(wire_bytes(&set_fov(90)).len() as i32, size("SetFOV"));
        assert_eq!(wire_bytes(&score_info(1, 0, 0, 2)).len() as i32, size("ScoreInfo"));
        assert_eq!(size("TeamInfo"), -1);
        assert_eq!(size("WeaponList"), -1);
        assert_eq!(size("ResetHUD"), 0);
        assert_eq!(size("InitHUD"), 0);
    }

    #[test]
    fn ids_follow_registration_order() {
        // The reference server numbers user messages from 60 in registration order.
        let ids: Vec<i32> = (60..60 + USER_MESSAGES.len() as i32).collect();
        let m = MsgIds::from_registered(&ids);
        assert_eq!((m.cur_weapon, m.health, m.weapon_list, m.reset_hud, m.init_hud), (62, 66, 74, 75, 76));
        assert_eq!((m.score_info, m.team_info, m.set_fov), (81, 82, 91));
        assert_eq!(USER_MESSAGES.last().unwrap().0, c"HealthInfo");
        assert_eq!(60 + USER_MESSAGES.len() as i32 - 1, 143);
    }
}
