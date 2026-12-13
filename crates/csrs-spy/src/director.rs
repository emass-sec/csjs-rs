// SPDX-License-Identifier: GPL-3.0-or-later
//! Movement-coverage director (S0.5): a scenario of timed steps for fake players created by the spy.
//! Target-independent: parsing and the per-frame input logic. The engine side is `ffi_director.rs`.
//!
//! The director only produces inputs (the same `pfnRunPlayerMove` a bot uses) and places players
//! (`pfnSetOrigin`). The movement code then runs exactly as for any player, and the recorder captures it.
//!
//! Scenario format (`e2e/s05/scenarios/*.scn`), one step per line, `#` starts a comment:
//! ```text
//! player <name> <team 1|2>            # created at join time, before the director starts
//! <t> mark <label>                    # segment label, written to the v2 stream (MARK chunk)
//! <t> <player> tp <target> [yaw]      # teleport, velocity zeroed; `home` also restores the spawn yaw
//! <t> <player> look <yaw|keep> <pitch>
//! <t> <player> move <forward> <side> <up>          # held until changed
//! <t> <player> buttons <none|jump,duck,use,attack,reload,...>  # held
//! <t> <player> turn <degrees per second>           # continuous yaw change
//! <t> <player> autojump <on|off>       # press jump on the first frame on ground, release otherwise
//! <t> <player> use <classname> <n>     # the game's Use on the n-th entity of that class
//! <t> <player> cmd <words...>          # a client command, e.g. `kill`
//! <t> <player> push <x,y,z>            # set the velocity once
//! <t> <player> base <x,y,z>            # hold a base velocity (conveyor emulation); 0,0,0 stops
//! <t> changelevel <map>               # the engine's own `changelevel` (S4 task 6c); scenarios without players only
//! <t> end
//! ```
//! Times are seconds after the director starts (all players alive and on the ground). After a `changelevel`, the
//! game's clock starts again on the new map; the director waits for that and keeps counting from the step's time,
//! so a step at `t + 5` runs five seconds into the new map. A scenario without players is a map-load recording: the
//! director starts as soon as the map has settled.
//! Targets: `home` (position at start), `pos:x,y,z`, `ent:<classname>:<n>:<top|inside|front>` (`@name` in place of
//! the class name selects by `targetname`; `use` takes the same),
//! `near:<player>:dx,dy,dz`, `high` (under the ceiling above the current position).

#[derive(Debug, Clone, PartialEq)]
pub enum Target {
    Home,
    Pos([f32; 3]),
    Ent { class: String, n: u32, place: Place },
    Near { player: String, offset: [f32; 3] },
    High,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Place {
    Top,
    Inside,
    Front,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Verb {
    Mark(String),
    Tp(Target, Option<f32>),
    Look(Option<f32>, f32),
    Move(f32, f32, f32),
    Buttons(u16),
    Turn(f32),
    Autojump(bool),
    Use(String, u32),
    /// A client command from this player, e.g. `kill`.
    Cmd(Vec<String>),
    /// Set the velocity once (like a boost from an explosion).
    Push([f32; 3]),
    /// Hold a base velocity, set on the entity with FL_BASEVELOCITY before each command, as a conveyor or
    /// trigger_push does (Xash `sv_phys.c:170-172`; kept for the move by the flag, `sv_pmove.c:505-509`, and copied
    /// into pmove at `sv_pmove.c:528`).
    Base([f32; 3]),
    /// The engine's `changelevel <map>` (`sv_cmds.c` `SV_ChangeLevel_f`), queued in the command buffer.
    ChangeLevel(String),
    End,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Step {
    pub t: f32,
    pub player: Option<String>,
    pub verb: Verb,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Scenario {
    pub players: Vec<(String, u8)>,
    pub steps: Vec<Step>,
}

/// Button bits (`common/const.h:643-656`).
pub fn button(name: &str) -> Option<u16> {
    Some(match name {
        "attack" => 1 << 0,
        "jump" => 1 << 1,
        "duck" => 1 << 2,
        "forward" => 1 << 3,
        "back" => 1 << 4,
        "use" => 1 << 5,
        "left" => 1 << 7,
        "right" => 1 << 8,
        "moveleft" => 1 << 9,
        "moveright" => 1 << 10,
        "attack2" => 1 << 11,
        "run" => 1 << 12,
        "reload" => 1 << 13,
        _ => return None,
    })
}

pub const IN_JUMP: u16 = 1 << 1;
pub const IN_FORWARD: u16 = 1 << 3;
pub const IN_BACK: u16 = 1 << 4;
pub const IN_MOVELEFT: u16 = 1 << 9;
pub const IN_MOVERIGHT: u16 = 1 << 10;
const MOVE_BITS: u16 = IN_FORWARD | IN_BACK | IN_MOVELEFT | IN_MOVERIGHT;

fn num(s: &str) -> Result<f32, String> {
    s.parse::<f32>().map_err(|_| format!("not a number: {s}"))
}

fn vec3(s: &str) -> Result<[f32; 3], String> {
    let v: Vec<f32> = s.split(',').map(num).collect::<Result<_, _>>()?;
    v.try_into().map_err(|_| format!("expected x,y,z: {s}"))
}

pub fn parse_target(s: &str) -> Result<Target, String> {
    let parts: Vec<&str> = s.split(':').collect();
    Ok(match parts.as_slice() {
        ["home"] => Target::Home,
        ["high"] => Target::High,
        ["pos", v] => Target::Pos(vec3(v)?),
        ["near", p, v] => Target::Near { player: p.to_string(), offset: vec3(v)? },
        ["ent", class, n, place] => Target::Ent {
            class: class.to_string(),
            n: n.parse().map_err(|_| format!("bad index in {s}"))?,
            place: match *place {
                "top" => Place::Top,
                "inside" => Place::Inside,
                "front" => Place::Front,
                p => return Err(format!("unknown place {p}")),
            },
        },
        _ => return Err(format!("unknown target {s}")),
    })
}

pub fn parse(text: &str) -> Result<Scenario, String> {
    let mut sc = Scenario::default();
    for (i, raw) in text.lines().enumerate() {
        let line = raw.split('#').next().unwrap_or("").trim();
        if line.is_empty() {
            continue;
        }
        let w: Vec<&str> = line.split_whitespace().collect();
        let err = |m: String| format!("line {}: {m}", i + 1);
        if w[0] == "player" {
            let [_, name, team] = w[..] else { return Err(err("player <name> <team>".into())) };
            let team: u8 = team.parse().map_err(|_| err("team must be 1 or 2".into()))?;
            sc.players.push((name.to_string(), team));
            continue;
        }
        let t = num(w[0]).map_err(err)?;
        let (player, rest) = match w.get(1) {
            Some(&"mark") => (None, &w[1..]),
            Some(&"end") => (None, &w[1..]),
            Some(&"changelevel") => (None, &w[1..]),
            Some(p) => (Some(p.to_string()), &w[2..]),
            None => return Err(err("missing verb".into())),
        };
        if let Some(p) = &player {
            if !sc.players.iter().any(|x| &x.0 == p) {
                return Err(err(format!("unknown player {p}")));
            }
        }
        let verb = match rest {
            ["mark", label @ ..] => Verb::Mark(label.join(" ")),
            ["end"] => Verb::End,
            ["changelevel", map] => {
                // Goes into the engine's command buffer: a plain map name only.
                if map.is_empty() || !map.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-') {
                    return Err(err(format!("bad map name {map}")));
                }
                Verb::ChangeLevel(map.to_string())
            }
            ["tp", target] => Verb::Tp(parse_target(target).map_err(err)?, None),
            ["tp", target, yaw] => Verb::Tp(parse_target(target).map_err(err)?, Some(num(yaw).map_err(err)?)),
            ["look", yaw, pitch] => Verb::Look(if *yaw == "keep" { None } else { Some(num(yaw).map_err(err)?) }, num(pitch).map_err(err)?),
            ["move", f, s, u] => Verb::Move(num(f).map_err(err)?, num(s).map_err(err)?, num(u).map_err(err)?),
            ["buttons", list] => {
                let mut b = 0u16;
                if *list != "none" {
                    for n in list.split(',') {
                        b |= button(n).ok_or_else(|| err(format!("unknown button {n}")))?;
                    }
                }
                Verb::Buttons(b)
            }
            ["turn", r] => Verb::Turn(num(r).map_err(err)?),
            ["autojump", v] => Verb::Autojump(match *v {
                "on" => true,
                "off" => false,
                _ => return Err(err("autojump on|off".into())),
            }),
            ["push", v] => Verb::Push(vec3(v).map_err(err)?),
            ["base", v] => Verb::Base(vec3(v).map_err(err)?),
            ["cmd", words @ ..] if !words.is_empty() => Verb::Cmd(words.iter().map(|w| w.to_string()).collect()),
            ["use", class, n] => Verb::Use(class.to_string(), n.parse().map_err(|_| err("bad index".into()))?),
            _ => return Err(err(format!("unknown step: {line}"))),
        };
        sc.steps.push(Step { t, player, verb });
    }
    // The fake players are the director's own clients; it does not carry them across a level change.
    if !sc.players.is_empty() && sc.steps.iter().any(|s| matches!(s.verb, Verb::ChangeLevel(_))) {
        return Err("changelevel needs a scenario without players".into());
    }
    sc.steps.sort_by(|a, b| a.t.total_cmp(&b.t));
    Ok(sc)
}

/// Length of one fake command. A 100 fps client sends 10 ms commands, several per server frame when the
/// server runs slower, and the engine runs each one separately; the director does the same.
pub const CMD_MSEC: f32 = 10.0;

/// Held input of one player, advanced once per command.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Input {
    pub yaw: f32,
    pub pitch: f32,
    pub forward: f32,
    pub side: f32,
    pub up: f32,
    pub buttons: u16,
    pub turn: f32,
    pub autojump: bool,
    /// Whether jump was pressed in the previous command (autojump releases it in between).
    pub jump_was_down: bool,
}

impl Input {
    /// The command for this frame: (yaw, pitch, forward, side, up, buttons).
    pub fn frame(&mut self, dt: f32, on_ground: bool) -> (f32, f32, f32, f32, f32, u16) {
        self.yaw = (self.yaw + self.turn * dt).rem_euclid(360.0);
        // A real client sets the movement bits along with the move values (the ladder code reads only the bits,
        // ReGameDLL `pm_shared.cpp` PM_LadderMove).
        let mut b = self.buttons & !(MOVE_BITS);
        if self.forward > 0.0 {
            b |= IN_FORWARD;
        } else if self.forward < 0.0 {
            b |= IN_BACK;
        }
        if self.side > 0.0 {
            b |= IN_MOVERIGHT;
        } else if self.side < 0.0 {
            b |= IN_MOVELEFT;
        }
        b |= self.buttons & MOVE_BITS;
        if self.autojump {
            if on_ground && !self.jump_was_down {
                b |= IN_JUMP;
            } else {
                b &= !IN_JUMP;
            }
        }
        self.jump_was_down = b & IN_JUMP != 0;
        (self.yaw, self.pitch, self.forward, self.side, self.up, b)
    }
}

/// Candidate player origins for a brush entity box, best first. Standing hull: 32 x 32 x 72,
/// origin at its centre (36 above the feet).
pub fn place_candidates(min: [f32; 3], max: [f32; 3], place: Place) -> Vec<([f32; 3], Option<f32>)> {
    let c = [(min[0] + max[0]) / 2.0, (min[1] + max[1]) / 2.0, (min[2] + max[2]) / 2.0];
    match place {
        Place::Top => {
            // Centre first, then the four quarter points, each from just above the surface upwards.
            let q = |a: f32, b: f32, f: f32| a + (b - a) * f;
            let xy = [(0.5, 0.5), (0.25, 0.25), (0.75, 0.25), (0.25, 0.75), (0.75, 0.75)];
            let mut v = Vec::new();
            for k in 0..4 {
                for &(fx, fy) in &xy {
                    v.push(([q(min[0], max[0], fx), q(min[1], max[1], fy), max[2] + 37.0 + 8.0 * k as f32], None));
                }
            }
            v
        }
        Place::Inside => {
            let top = max[2] - 30.0;
            vec![([c[0], c[1], top.max(c[2])], None), ([c[0], c[1], c[2]], None)]
        }
        Place::Front => {
            // Ladders are thin: put the player 18 units out from the thin side's face, facing it, at
            // heights from the bottom up.
            let thin_x = (max[0] - min[0]) <= (max[1] - min[1]);
            let mut v = Vec::new();
            for k in 0..8 {
                let z = min[2] + 37.0 + 16.0 * k as f32;
                if z > max[2] + 36.0 {
                    break;
                }
                if thin_x {
                    v.push(([min[0] - 18.0, c[1], z], Some(0.0)));
                    v.push(([max[0] + 18.0, c[1], z], Some(180.0)));
                } else {
                    v.push(([c[0], min[1] - 18.0, z], Some(90.0)));
                    v.push(([c[0], max[1] + 18.0, z], Some(270.0)));
                }
            }
            v
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_map_load_scenario_has_no_players_and_changes_level() {
        let sc = parse("0 mark start\n2 changelevel de_inferno\n9 changelevel de_dust2\n12 end\n").unwrap();
        assert!(sc.players.is_empty());
        let verbs: Vec<_> = sc.steps.iter().map(|s| s.verb.clone()).collect();
        assert_eq!(
            verbs,
            [Verb::Mark("start".into()), Verb::ChangeLevel("de_inferno".into()), Verb::ChangeLevel("de_dust2".into()), Verb::End]
        );
        assert!(sc.steps.iter().all(|s| s.player.is_none()));
    }

    #[test]
    fn changelevel_is_refused_with_players_and_with_odd_names() {
        assert!(parse("player A 1\n1 changelevel de_inferno\n").unwrap_err().contains("without players"));
        assert!(parse("1 changelevel de_x;quit\n").unwrap_err().contains("bad map name"));
        assert!(parse("1 changelevel\n").is_err());
        assert!(parse("1 A move 1 0 0\n").unwrap_err().contains("unknown player"));
    }
}

