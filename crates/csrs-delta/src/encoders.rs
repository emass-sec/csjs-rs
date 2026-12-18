// SPDX-License-Identifier: GPL-3.0-or-later
//! Custom encoders: functions the game library registers by name (`pfnDeltaAddEncoder`) and the
//! engine calls before writing a table, to switch fields off (`Delta_CustomEncode`,
//! `net_encode.c:493-503`; registration `:2100-2118`).
//!
//! [`ReGame`] ports the three encoders of the reference server's game library, ReGameDLL (MIT,
//! `regamedll/dlls/client.cpp:4964-5123`), including two details that decide which bits are sent:
//! - each function looks up its field indices **once**, on its first call (`static int
//!   initialized`), and the indices start at 0;
//! - `Player_Encode` switches off the local player's origin using the indices that
//!   **`Entity_Encode`** looked up in the *entity* table (`entity_field_alias`), not its own. It
//!   works when both tables have `origin` at the same positions, and unsets field 0 three times if
//!   `Player_Encode` runs before `Entity_Encode` ever has. Whether the server's tables agree is
//!   checked against its `delta.lst` (tests and `docs/s3-results.md`).

use crate::layout::{layout, StructId};
use crate::table::Table;

/// A game-library encoder set.
pub trait Encoder {
    /// The names the game registers (`DELTA_ADDENCODER`), in registration order.
    fn registered(&self) -> &[&'static str];
    /// The encoder registered as `name`, called with every field active.
    fn encode(&mut self, name: &str, table: &Table, active: &mut [bool], from: &[u8], to: &[u8]);
    /// What the game's `ENGINE_CURRENT_PLAYER()` (`pfnGetCurrentPlayer`, `sv_game.c`) answers while encoding: the
    /// 0-based slot of the client whose frame is written (`sv.current_client`), or -1 for none.
    fn set_current_player(&mut self, _player: i32) {}
}

/// No game encoders (a game library that registers none).
pub struct NoEncoder;

impl Encoder for NoEncoder {
    fn registered(&self) -> &[&'static str] {
        &[]
    }
    fn encode(&mut self, _: &str, _: &Table, _: &mut [bool], _: &[u8], _: &[u8]) {}
}

/// Encoders that switch off fixed field indices, per registered name (the delta oracle's
/// `UNSET` command does the same, for differential tests).
#[derive(Default)]
pub struct UnsetList {
    pub entity: Vec<i32>,
    pub player: Vec<i32>,
    pub custom: Vec<i32>,
}

/// `Delta_UnsetFieldByIndex` / `Delta_SetFieldByIndex`: out-of-range indices are ignored.
fn set(active: &mut [bool], i: i32, on: bool) {
    if i >= 0 && (i as usize) < active.len() {
        active[i as usize] = on;
    }
}

impl Encoder for UnsetList {
    fn registered(&self) -> &[&'static str] {
        &["Entity_Encode", "Player_Encode", "Custom_Encode"]
    }
    fn encode(&mut self, name: &str, _: &Table, active: &mut [bool], _: &[u8], _: &[u8]) {
        let list = match name {
            "Entity_Encode" => &self.entity,
            "Player_Encode" => &self.player,
            _ => &self.custom,
        };
        for &i in list {
            set(active, i, false);
        }
    }
}

/// `MOVETYPE_FOLLOW` and the beam types (`common/const.h`, `customentity.h`).
const MOVETYPE_FOLLOW: i32 = 12;
const BEAM_POINTS: i32 = 0;
const BEAM_ENTPOINT: i32 = 1;
const BEAM_ENTS: i32 = 2;

/// ReGameDLL's `Entity_Encode`, `Player_Encode` and `Custom_Encode`, with their static state.
#[derive(Clone, Debug, Default)]
pub struct ReGame {
    /// What `ENGINE_CURRENT_PLAYER()` returns while encoding: the index (0-based) of the client
    /// the frame is for, or -1 when there is none (the engine's `pfnGetCurrentPlayer`, e.g. while
    /// creating baselines at map load).
    pub current_player: i32,
    entity: Option<[i32; 6]>,
    player: Option<[i32; 3]>,
    custom: Option<[i32; 9]>,
}

impl ReGame {
    pub fn new(current_player: i32) -> Self {
        ReGame { current_player, ..Default::default() }
    }
    /// `entity_field_alias` as `Player_Encode` sees it: zeros until `Entity_Encode` first ran.
    pub fn entity_alias(&self) -> [i32; 6] {
        self.entity.unwrap_or([0; 6])
    }
}

fn find(t: &Table, names: &[&str]) -> Vec<i32> {
    names.iter().map(|n| t.find(n).map_or(-1, |i| i as i32)).collect()
}

fn i32_at(b: &[u8], name: &str) -> i32 {
    let o = layout(StructId::EntityState).member(name).unwrap().offset;
    i32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}

fn f32_at(b: &[u8], name: &str) -> f32 {
    f32::from_bits(i32_at(b, name) as u32)
}

const ORIGIN_ANGLES: [&str; 6] = ["origin[0]", "origin[1]", "origin[2]", "angles[0]", "angles[1]", "angles[2]"];

impl Encoder for ReGame {
    fn set_current_player(&mut self, player: i32) {
        self.current_player = player;
    }
    fn registered(&self) -> &[&'static str] {
        &["Entity_Encode", "Custom_Encode", "Player_Encode"]
    }

    fn encode(&mut self, name: &str, t: &Table, active: &mut [bool], from: &[u8], to: &[u8]) {
        let local = i32_at(to, "number") - 1 == self.current_player;
        let follow = i32_at(to, "movetype") == MOVETYPE_FOLLOW && i32_at(to, "aiment") != 0;
        let aiment_changed = i32_at(to, "aiment") != i32_at(from, "aiment");
        match name {
            "Entity_Encode" => {
                let a = *self.entity.get_or_insert_with(|| find(t, &ORIGIN_ANGLES).try_into().unwrap());
                if local {
                    a[..3].iter().for_each(|&i| set(active, i, false));
                }
                if f32_at(to, "impacttime") != 0.0 && f32_at(to, "starttime") != 0.0 {
                    a.iter().for_each(|&i| set(active, i, false));
                }
                if follow {
                    a[..3].iter().for_each(|&i| set(active, i, false));
                } else if aiment_changed {
                    a[..3].iter().for_each(|&i| set(active, i, true));
                }
            }
            "Player_Encode" => {
                // Looked up, then never used: the unsets below use the entity table's indices.
                self.player.get_or_insert_with(|| find(t, &ORIGIN_ANGLES[..3]).try_into().unwrap());
                let a = self.entity_alias();
                if local {
                    a[..3].iter().for_each(|&i| set(active, i, false));
                }
                if follow {
                    a[..3].iter().for_each(|&i| set(active, i, false));
                } else if aiment_changed {
                    a[..3].iter().for_each(|&i| set(active, i, true));
                }
            }
            "Custom_Encode" => {
                let names = [ORIGIN_ANGLES.as_slice(), &["skin", "sequence", "animtime"]].concat();
                let a = *self.custom.get_or_insert_with(|| find(t, &names).try_into().unwrap());
                let beam = i32_at(to, "rendermode") & 0x0f;
                if beam != BEAM_POINTS {
                    if beam != BEAM_ENTPOINT {
                        a[..3].iter().for_each(|&i| set(active, i, false));
                    }
                    a[3..6].iter().for_each(|&i| set(active, i, false));
                }
                if beam != BEAM_ENTS && beam != BEAM_ENTPOINT {
                    set(active, a[6], false);
                    set(active, a[7], false);
                }
                // "animtime is compared by rounding first": (int) truncation of both.
                if crate::num::f32_to_i32(f32_at(from, "animtime")) == crate::num::f32_to_i32(f32_at(to, "animtime")) {
                    set(active, a[8], false);
                }
            }
            _ => {}
        }
    }
}
