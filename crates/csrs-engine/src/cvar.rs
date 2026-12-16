// SPDX-License-Identifier: GPL-3.0-or-later
//! Console variables (S4 task 5c): the engine's own, with the C defaults and flags (`engine/server/sv_main.c:20-170`),
//! and the game's (`CVarRegister`). Only what the server reads is here: the movement variables that make up
//! `movevars_t`, the network rates and windows, and the sign-on switches.
//!
//! The C engine keeps one global, name-sorted list (`common/cvar.c`). Here the list belongs to the engine value and is
//! looked up by name, case-sensitively as `Cvar_FindVar` does. A value is the string as set and its `Q_atof`, as in C.
//!
//! **Movement variables** carry [`FCVAR_MOVEVARS`]: changing one marks the movevars changed, and the next frame
//! sends the difference to every client (`SV_UpdateMovevars`, `sv_main.c:187-241`).
//!
//! **The server info string.** On a dedicated server, `svs.serverinfo` is written only by cvars flagged
//! `FCVAR_USERINFO` (`Cvar_UpdateInfo`, `cvar.c:138-150`, a quirk the source itself remarks on) and by the
//! `serverinfo` console command. No server cvar here has that flag, so the string stays empty, as in the C server.

use csrs_delta::script::q_atof;

pub const FCVAR_ARCHIVE: i32 = 1 << 0;
pub const FCVAR_USERINFO: i32 = 1 << 1;
pub const FCVAR_SERVER: i32 = 1 << 2;
pub const FCVAR_EXTDLL: i32 = 1 << 3;
pub const FCVAR_PROTECTED: i32 = 1 << 5;
pub const FCVAR_SPONLY: i32 = 1 << 6;
pub const FCVAR_PRINTABLEONLY: i32 = 1 << 7;
pub const FCVAR_UNLOGGED: i32 = 1 << 8;
pub const FCVAR_MOVEVARS: i32 = 1 << 22;

/// One variable.
#[derive(Clone, Debug, PartialEq)]
pub struct Cvar {
    pub name: String,
    pub string: String,
    pub value: f32,
    pub flags: i32,
}

/// The engine cvars this server reads: name, default, flags (`sv_main.c`; `edgefriction` and `mp_footsteps` are
/// the console names of `sv_edgefriction` and `sv_footsteps`, `mp_consistency` of `sv_consistency`).
const ENGINE_CVARS: &[(&str, &str, i32)] = &[
    ("sv_gravity", "800", FCVAR_SERVER | FCVAR_MOVEVARS),
    ("sv_stopspeed", "100", FCVAR_SERVER | FCVAR_MOVEVARS),
    ("sv_maxspeed", "320", FCVAR_SERVER | FCVAR_MOVEVARS),
    ("sv_spectatormaxspeed", "500", FCVAR_MOVEVARS | FCVAR_UNLOGGED),
    ("sv_accelerate", "10", FCVAR_SERVER | FCVAR_MOVEVARS),
    ("sv_airaccelerate", "10", FCVAR_SERVER | FCVAR_MOVEVARS),
    ("sv_wateraccelerate", "10", FCVAR_SERVER | FCVAR_MOVEVARS),
    ("sv_friction", "4", FCVAR_SERVER | FCVAR_MOVEVARS),
    ("edgefriction", "2", FCVAR_SERVER | FCVAR_MOVEVARS),
    ("sv_waterfriction", "1", FCVAR_SERVER | FCVAR_MOVEVARS),
    ("sv_bounce", "1", FCVAR_SERVER | FCVAR_MOVEVARS),
    ("sv_stepsize", "18", FCVAR_SERVER | FCVAR_MOVEVARS),
    ("sv_maxvelocity", "2000", FCVAR_MOVEVARS | FCVAR_UNLOGGED),
    ("sv_zmax", "4096", FCVAR_MOVEVARS | FCVAR_SPONLY),
    ("sv_wateramp", "0", FCVAR_MOVEVARS | FCVAR_UNLOGGED),
    ("mp_footsteps", "1", FCVAR_SERVER | FCVAR_MOVEVARS),
    ("sv_skyname", "desert", FCVAR_MOVEVARS | FCVAR_UNLOGGED),
    ("sv_rollangle", "0", FCVAR_MOVEVARS | FCVAR_UNLOGGED | FCVAR_ARCHIVE),
    ("sv_rollspeed", "200", FCVAR_MOVEVARS | FCVAR_UNLOGGED),
    ("sv_skycolor_r", "0", FCVAR_MOVEVARS | FCVAR_UNLOGGED),
    ("sv_skycolor_g", "0", FCVAR_MOVEVARS | FCVAR_UNLOGGED),
    ("sv_skycolor_b", "0", FCVAR_MOVEVARS | FCVAR_UNLOGGED),
    ("sv_skyvec_x", "0", FCVAR_MOVEVARS | FCVAR_UNLOGGED),
    ("sv_skyvec_y", "0", FCVAR_MOVEVARS | FCVAR_UNLOGGED),
    ("sv_skyvec_z", "0", FCVAR_MOVEVARS | FCVAR_UNLOGGED),
    ("sv_wateralpha", "1", FCVAR_MOVEVARS | FCVAR_UNLOGGED),
    ("sv_minupdaterate", "10.0", FCVAR_ARCHIVE),
    ("sv_maxupdaterate", "60.0", FCVAR_ARCHIVE),
    ("sv_minrate", "5000", FCVAR_SERVER),
    ("sv_maxrate", "0", FCVAR_SERVER),
    ("sv_failuretime", "0.5", 0),
    ("sv_timeout", "65", 0),
    ("sv_connect_timeout", "60", 0),
    ("sv_unlag", "1", 0),
    ("sv_maxunlag", "0.5", 0),
    ("sv_unlagpush", "0.0", 0),
    ("sv_unlagsamples", "1", 0),
    ("sv_instancedbaseline", "1", 0),
    ("mp_consistency", "1", FCVAR_SERVER),
    ("sv_voicequality", "3", FCVAR_ARCHIVE),
    ("sv_voice_singleplayer", "0", FCVAR_ARCHIVE | FCVAR_SERVER),
    ("sv_downloadurl", "", FCVAR_PROTECTED),
    ("sv_cheats", "0", FCVAR_SERVER),
    ("sv_password", "", FCVAR_SERVER | FCVAR_PROTECTED),
    // `sv_main.c:22`: read by `SV_GetClientIDString` (the game's `GetPlayerAuthId`).
    ("sv_lan", "0", 0),
    // `sv_main.c:155`: the bandwidth test at the handshake.
    ("sv_allow_testpacket", "1", FCVAR_ARCHIVE),
    // Read by a hosted game library through `CVarGetPointer` at `GameInit` (ReGameDLL `game.cpp:266-275`), which
    // dereferences the pointers later without a check (`multiplay_gamerules.cpp:2404`): `sv_main.c:25`, `:43`, `:78`,
    // and `sv_alltalk`, created by `Cvar_Get` at `sv_main.c:946`.
    ("sv_aim", "1", FCVAR_ARCHIVE | FCVAR_SERVER),
    ("sv_clienttrace", "1", FCVAR_SERVER),
    ("skill", "1", 0),
    ("sv_alltalk", "1", 0),
    ("hostname", "", FCVAR_PRINTABLEONLY),
    ("sv_userinfo_enable_penalty", "1", FCVAR_ARCHIVE),
    ("sv_userinfo_penalty_time", "0.3", FCVAR_ARCHIVE),
    ("sv_userinfo_penalty_multiplier", "2", FCVAR_ARCHIVE),
    ("sv_userinfo_penalty_attempts", "4", FCVAR_ARCHIVE),
    // Read by name by a hosted game library (ReGameDLL; S4 task 6e found them unregistered, so they read as 0 or
    // ""): the map cycle and message-of-the-day files (`sv_main.c:71-72`; `multiplay_gamerules.cpp:4936`, `:5055`),
    // the listen-server config (`sv_main.c:950`; `:501`), the suit volume (`sv_main.c:944`; `sound.cpp:1412`), and
    // whether blood and gibs show (`sv_main.c:120-123`; `UTIL_ShouldShowBlood`, `util.cpp:1013-1029`;
    // `basemonster.cpp:14-27`, `:286-291`; `effects.cpp:1439`).
    ("mapcyclefile", "mapcycle.txt", 0),
    ("motdfile", "motd.txt", 0),
    ("lservercfgfile", "listenserver.cfg", 0),
    // The configuration files the engine itself runs (S4 task 9): at host start after the command line
    // (`host.c:1450-1453`, `sv_main.c:949`), at each map spawn and at each deactivation (`sv_main.c:81-82`).
    ("servercfgfile", "server.cfg", 0),
    ("mapchangecfgfile", "", 0),
    ("disconcfgfile", "", 0),
    ("suitvolume", "0.25", FCVAR_ARCHIVE),
    ("violence_hblood", "1", 0),
    ("violence_ablood", "1", 0),
    ("violence_hgibs", "1", 0),
    ("violence_agibs", "1", 0),
];

/// The registry.
#[derive(Clone, Debug, Default)]
pub struct Cvars {
    vars: Vec<Cvar>,
    /// `host.movevars_changed`: a movement variable changed since the last `SV_UpdateMovevars`.
    pub movevars_changed: bool,
    /// Counts every change (a value set to something new, a variable registered): a game that mirrors the variables
    /// (the C game library's `cvar_t`s) copies them again only when this moved ([`Cvars::generation`]).
    generation: u64,
    /// `svs.serverinfo`: one info string, which `FCVAR_USERINFO` variables enter when registered or set
    /// (`Cvar_UpdateInfo`, `common/cvar.c`) and the game writes into directly (`pfnSetValueForKey`).
    serverinfo: String,
}

/// `MAX_SERVERINFO_STRING` (`common/common.h:133`).
pub const MAX_SERVERINFO_STRING: usize = 512;

impl Cvars {
    /// The engine's variables at their defaults.
    pub fn engine() -> Self {
        let mut c = Cvars::default();
        for &(name, default, flags) in ENGINE_CVARS {
            c.register(name, default, flags);
        }
        c.movevars_changed = true;
        c
    }

    /// The engine's variables with the movement ones taken from a host's [`crate::Settings`] (tests and replays
    /// fix them there). The value is stored exactly, so the engine reads back the very float it was given; the
    /// string is its shortest decimal form.
    pub fn from_settings(s: &crate::Settings) -> Self {
        let mut c = Cvars::engine();
        let mv = &s.movevars;
        let pairs: [(&str, f32); 19] = [
            ("sv_gravity", s.gravity),
            ("sv_stopspeed", s.stopspeed),
            ("sv_maxspeed", mv.maxspeed),
            ("sv_spectatormaxspeed", mv.spectatormaxspeed),
            ("sv_accelerate", mv.accelerate),
            ("sv_airaccelerate", mv.airaccelerate),
            ("sv_wateraccelerate", mv.wateraccelerate),
            ("sv_friction", s.friction),
            ("edgefriction", mv.edgefriction),
            ("sv_waterfriction", mv.waterfriction),
            ("sv_bounce", mv.bounce),
            ("sv_stepsize", mv.stepsize),
            ("sv_maxvelocity", s.maxvelocity),
            ("sv_zmax", mv.zmax),
            ("sv_wateramp", mv.wave_height),
            ("mp_footsteps", if mv.footsteps { 1.0 } else { 0.0 }),
            ("sv_rollangle", mv.rollangle),
            ("sv_rollspeed", mv.rollspeed),
            ("sv_novis", if s.novis { 1.0 } else { 0.0 }),
        ];
        c.register("sv_novis", "0", 0);
        for (name, v) in pairs {
            c.set_exact(name, v);
        }
        c.movevars_changed = true;
        c
    }

    /// Sets a value exactly (the string is derived from it).
    pub fn set_exact(&mut self, name: &str, v: f32) {
        if let Some(var) = self.vars.iter_mut().find(|x| x.name == name) {
            var.string = format!("{v}");
            var.value = v;
            self.generation += 1;
            let (n, s, f) = (var.name.clone(), var.string.clone(), var.flags);
            self.update_info(&n, &s, f);
            if f & FCVAR_MOVEVARS != 0 {
                self.movevars_changed = true;
            }
        }
    }

    /// The change counter: equal readings mean no variable changed in between.
    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// Every variable, in registration order.
    pub fn vars(&self) -> &[Cvar] {
        &self.vars
    }

    pub fn find(&self, name: &str) -> Option<&Cvar> {
        self.vars.iter().find(|v| v.name == name)
    }

    /// `Cvar_Get` / `pfnCvar_RegisterServerVariable`: an existing name keeps its value (and gains the flags).
    pub fn register(&mut self, name: &str, default: &str, flags: i32) {
        if let Some(v) = self.vars.iter_mut().find(|v| v.name == name) {
            v.flags |= flags;
            self.generation += 1;
            let (n, s, f) = (v.name.clone(), v.string.clone(), v.flags);
            self.update_info(&n, &s, f);
            return;
        }
        self.generation += 1;
        self.vars.push(Cvar { name: name.to_owned(), string: default.to_owned(), value: q_atof(default.as_bytes()), flags });
        self.update_info(name, default, flags);
    }

    /// `Cvar_Set`/`Cvar_DirectSet`: an unknown name is ignored, as `Cvar_Set` refuses it on a dedicated server.
    pub fn set(&mut self, name: &str, value: &str) {
        let Some(v) = self.vars.iter_mut().find(|v| v.name == name) else { return };
        if v.string == value {
            return;
        }
        v.string = value.to_owned();
        v.value = q_atof(value.as_bytes());
        self.generation += 1;
        let (n, f) = (v.name.clone(), v.flags);
        if f & FCVAR_MOVEVARS != 0 {
            self.movevars_changed = true;
        }
        self.update_info(&n, value, f);
    }

    pub fn float(&self, name: &str) -> f32 {
        self.find(name).map_or(0.0, |v| v.value)
    }

    pub fn string(&self, name: &str) -> String {
        self.find(name).map(|v| v.string.clone()).unwrap_or_default()
    }

    /// `svs.serverinfo` on a dedicated server: the `FCVAR_USERINFO` variables (none of the engine's) and the keys
    /// the game set, in the order `Info_SetValueForKey` left them.
    pub fn serverinfo(&self) -> String {
        self.serverinfo.clone()
    }

    /// `pfnSetValueForKey` on `svs.serverinfo` (`sv_game.c:3882-3889`): `Info_SetValueForStarKey` within
    /// [`MAX_SERVERINFO_STRING`]; false when refused or too long (the string unchanged). Not broadcast, as in C.
    pub fn set_serverinfo_key(&mut self, key: &str, value: &str) -> bool {
        match crate::info::set_value_for_key(&self.serverinfo, key, value, MAX_SERVERINFO_STRING) {
            Some(s) => {
                self.serverinfo = s;
                true
            }
            None => false,
        }
    }

    /// `Cvar_UpdateInfo` on a dedicated server (`common/cvar.c`): an `FCVAR_USERINFO` variable's value into the
    /// server info. **Gap:** C then broadcasts `fullserverinfo` to the clients; neither the engine nor the deployed
    /// game has such a variable.
    fn update_info(&mut self, name: &str, value: &str, flags: i32) {
        if flags & FCVAR_USERINFO != 0 {
            let _ = self.set_serverinfo_key(name, value);
        }
    }
}

/// A float as the engine formats it for `Cvar_SetValue` (`%g`-like: no trailing zeros, at most 6 significant
/// digits), so a value set as a float reads back as the same string the C engine would hold.
pub fn format_value(v: f32) -> String {
    if v == v.trunc() && v.abs() < 1e9 {
        return format!("{}", v as i64);
    }
    let s = format!("{v:.6}");
    s.trim_end_matches('0').trim_end_matches('.').to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_generation_moves_on_every_change_and_only_then() {
        let mut c = Cvars::engine();
        let g = c.generation();
        c.set("sv_cheats", c.string("sv_cheats").as_str());
        assert_eq!(c.generation(), g, "setting the same value is no change");
        c.set("no_such_variable", "1");
        assert_eq!(c.generation(), g, "an unknown name is ignored");
        let _ = c.find("sv_gravity");
        assert_eq!(c.generation(), g);
        c.set("sv_cheats", "1");
        let g1 = c.generation();
        assert!(g1 > g);
        c.set_exact("sv_gravity", 600.0);
        let g2 = c.generation();
        assert!(g2 > g1);
        c.register("mp_new", "3", 0);
        let g3 = c.generation();
        assert!(g3 > g2);
        c.register("mp_new", "4", 8);
        assert!(c.generation() > g3, "new flags on an existing name");
    }

    #[test]
    fn engine_defaults_and_changes() {
        let mut c = Cvars::engine();
        assert_eq!(c.float("sv_gravity"), 800.0);
        assert_eq!(c.string("sv_skyname"), "desert");
        assert_eq!(c.float("sv_rollspeed"), 200.0);
        c.movevars_changed = false;
        c.set("sv_cheats", "1");
        assert!(!c.movevars_changed, "not a movement variable");
        c.set("sv_gravity", "600");
        assert!(c.movevars_changed);
        assert_eq!(c.float("sv_gravity"), 600.0);
        c.set("no_such_cvar", "1");
        assert_eq!(c.float("no_such_cvar"), 0.0);
        c.register("mp_timelimit", "0", FCVAR_SERVER);
        c.register("mp_timelimit", "20", 0);
        assert_eq!(c.string("mp_timelimit"), "0", "registering again keeps the value");
        assert_eq!(c.serverinfo(), "");
        assert_eq!(format_value(900.0), "900");
        assert_eq!(format_value(0.5), "0.5");
    }
}
