// SPDX-License-Identifier: GPL-3.0-or-later
//! State the C movement code keeps in globals and function statics, carried between calls:
//! `rgv3tStuckTable`, `rgStuckLast`, `PM_CheckStuck`'s `rgStuckCheckTime`, `PM_PlayStepSound`'s
//! `iSkipStep`, the texture table loaded from `sound/materials.txt`, and the init flags.
//! One `PmState` stands for one game library instance (all players).

use crate::abi::Vec3;
use crate::consts::{CHAR_TEX_CONCRETE, MAX_CLIENTS, MAX_TEXTURENAME_LENGHT, MAX_TEXTURES, STUCK_TABLE};

#[derive(Clone)]
pub struct PmState {
    pub stuck_table: [Vec3; STUCK_TABLE],
    /// `rgStuckLast[player][server]`: the next stuck-table offset to try.
    pub stuck_last: [[i32; 2]; MAX_CLIENTS],
    pub stuck_check_time: [[f32; 2]; MAX_CLIENTS],
    pub skip_step: i32,
    pub textures: Textures,
    pub initialized: bool,
}

impl Default for PmState {
    fn default() -> Self {
        PmState {
            stuck_table: [[0.0; 3]; STUCK_TABLE],
            stuck_last: [[0; 2]; MAX_CLIENTS],
            stuck_check_time: [[0.0; 2]; MAX_CLIENTS],
            skip_step: 0,
            textures: Textures::default(),
            initialized: false,
        }
    }
}

/// `pm_grgszTextureName`, `pm_grgchTextureType`, `pm_gcTextures`, and `bTextureTypeInit`.
#[derive(Clone)]
pub struct Textures {
    pub names: [[u8; MAX_TEXTURENAME_LENGHT]; MAX_TEXTURES],
    pub types: [u8; MAX_TEXTURES],
    pub count: usize,
    pub loaded: bool,
}

impl Default for Textures {
    fn default() -> Self {
        Textures { names: [[0; MAX_TEXTURENAME_LENGHT]; MAX_TEXTURES], types: [0; MAX_TEXTURES], count: 0, loaded: false }
    }
}

impl Textures {
    /// `PM_SortTextures`: exchange sort by `strcasecmp`.
    pub fn sort(&mut self) {
        for i in 0..self.count {
            for j in i + 1..self.count {
                if strncasecmp(&self.names[i], &self.names[j], usize::MAX) > 0 {
                    self.names.swap(i, j);
                    self.types.swap(i, j);
                }
            }
        }
    }

    /// `PM_FindTextureType`: binary search with `strncasecmp(name, entry, 16)`.
    pub fn find(&self, name: &[u8]) -> u8 {
        let (mut left, mut right) = (0i32, self.count as i32 - 1);
        while left <= right {
            let pivot = (left + right) / 2;
            let val = strncasecmp(name, &self.names[pivot as usize], MAX_TEXTURENAME_LENGHT - 1);
            if val == 0 {
                return self.types[pivot as usize];
            } else if val > 0 {
                left = pivot + 1;
            } else {
                right = pivot - 1;
            }
        }
        CHAR_TEX_CONCRETE
    }
}

/// `strncasecmp` in the C locale on NUL-terminated byte strings (a slice end counts as NUL).
/// Only the sign of the result is used.
pub fn strncasecmp(a: &[u8], b: &[u8], n: usize) -> i32 {
    for i in 0..n {
        let ca = a.get(i).copied().unwrap_or(0).to_ascii_lowercase() as i32;
        let cb = b.get(i).copied().unwrap_or(0).to_ascii_lowercase() as i32;
        if ca != cb {
            return ca - cb;
        }
        if ca == 0 {
            return 0;
        }
    }
    0
}

/// `PM_CreateStuckTable`, with the C loops' `float` counters and `double` steps.
pub fn create_stuck_table() -> [Vec3; STUCK_TABLE] {
    let mut t = [[0.0f32; 3]; STUCK_TABLE];
    let mut idx = 0;
    let mut put = |t: &mut [Vec3; STUCK_TABLE], x: f32, y: f32, z: f32| {
        t[idx] = [x, y, z];
        idx += 1;
    };
    // `v += 0.125` and `v += 2.0` add a double and round back to float; `v += 2.0f` adds a float.
    let step_d = |v: f32, s: f64| (v as f64 + s) as f32;
    let mut z = -0.125f32;
    while z as f64 <= 0.125 {
        put(&mut t, 0.0, 0.0, z);
        z = step_d(z, 0.125);
    }
    let mut y = -0.125f32;
    while y as f64 <= 0.125 {
        put(&mut t, 0.0, y, 0.0);
        y = step_d(y, 0.125);
    }
    let mut x = -0.125f32;
    while x as f64 <= 0.125 {
        put(&mut t, x, 0.0, 0.0);
        x = step_d(x, 0.125);
    }
    let mut x = -0.125f32;
    while x as f64 <= 0.125 {
        let mut y = -0.125f32;
        while y as f64 <= 0.125 {
            let mut z = -0.125f32;
            while z as f64 <= 0.125 {
                put(&mut t, x, y, z);
                z = step_d(z, 0.250);
            }
            y = step_d(y, 0.250);
        }
        x = step_d(x, 0.250);
    }
    let zi = [0.0f32, 1.0, 6.0];
    for z in zi {
        put(&mut t, 0.0, 0.0, z);
    }
    let mut y = -2.0f32;
    while y <= 2.0f32 {
        put(&mut t, 0.0, y, 0.0);
        y = step_d(y, 2.0);
    }
    let mut x = -2.0f32;
    while x <= 2.0f32 {
        put(&mut t, x, 0.0, 0.0);
        x += 2.0f32;
    }
    for z in zi {
        let mut x = -2.0f32;
        while x <= 2.0f32 {
            let mut y = -2.0f32;
            while y <= 2.0f32 {
                put(&mut t, x, y, z);
                y = step_d(y, 2.0);
            }
            x += 2.0f32;
        }
    }
    debug_assert_eq!(idx, STUCK_TABLE - 1);
    t
}
