// SPDX-License-Identifier: GPL-3.0-or-later
//! `Cx`: the engine's services for one game event (`csrs_game::Context`). It borrows the whole engine mutably for
//! the call; the game is a separate value, so both `&mut` borrows coexist without interior mutability (section 7.1).
//! No service calls a game event (R2): trigger touches, `Think`, `Touch` and `Blocked` happen only in the engine's
//! own physics, where the engine holds the game.

use csrs_game::context::Rec;
use csrs_game::{
    ClientId, Context, CvarView, Dest, EngineError, EntFlags, EntityId, EntityStore, HullKind, ModelIndex, MoveWorld, MsgArg, MsgSize, Query, Record, SetKind, SoundIndex, StrId, TraceOptions, TraceResult, UserMsgId, Vec3,
    VisSet, Visibility,
};
use csrs_world::ModelRef;

use crate::view::StoreView;
use crate::{trace_result, Engine, SoundEvent, State};

/// `FTRACE_SIMPLEBOX` (`common/const.h`): the only `trace_flags` bit the engine reads.
const FTRACE_SIMPLEBOX: i32 = 1 << 0;

pub struct Cx<'a, S: EntityStore> {
    pub(crate) e: &'a mut Engine<S>,
}

impl<S: EntityStore> core::fmt::Debug for Cx<'_, S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Cx").field("engine", &self.e).finish()
    }
}

impl<'a, S: EntityStore> Cx<'a, S> {
    pub(crate) fn new(e: &'a mut Engine<S>) -> Self {
        Cx { e }
    }

    fn log(&mut self, name: &'static str, i: Option<usize>) {
        if self.e.calllog.enabled {
            let id = i.filter(|&i| self.e.in_use(i)).map(|i| self.e.id_of(i));
            let class = i.filter(|&i| self.e.in_use(i)).and_then(|i| self.e.class_of(i));
            self.e.calllog.push(name, id, class, self.e.time);
        }
    }

    fn opts(&self, o: &TraceOptions) -> (Option<u32>, i32) {
        let skip = o.skip.and_then(|s| self.e.resolve(s)).map(|i| i as u32);
        (skip, if o.simple_box { FTRACE_SIMPLEBOX } else { 0 })
    }

    fn trace(&mut self, what: &str, r: Result<csrs_world::Trace, csrs_world::Error>, to: Vec3) -> TraceResult {
        match r {
            Ok(t) => trace_result(self.e, &t),
            Err(err) => {
                self.e.note_world_error(what, &err);
                TraceResult { fraction: 1.0, end: to, ..TraceResult::default() }
            }
        }
    }

}

/// The query services, shared by [`Cx`] (game events) and [`NetCx`] (network events).
macro_rules! query_impl {
    ($t:ident) => {
        impl<S: EntityStore> Query for $t<'_, S> {
            type Store = S;

            fn resolve(&self, e: EntityId) -> bool {
                self.e.resolve(e).is_some()
            }
            fn ent(&self, e: EntityId) -> Option<&Rec<Self>> {
                self.e.resolve(e).map(|i| self.e.rec(i))
            }
            fn world(&self) -> EntityId {
                self.e.id_of(0)
            }
            fn client_entity(&self, c: ClientId) -> Option<EntityId> {
                self.e.entity_at(c.entity_index())
            }
            fn entity_at(&self, index: u16) -> Option<EntityId> {
                self.e.entity_at(index)
            }
            fn next_entity(&self, after: Option<EntityId>) -> Option<EntityId> {
                let start = after.map_or(0, |a| usize::from(a.index()) + 1);
                (start..self.e.num_entities).find(|&i| self.e.in_use(i)).map(|i| self.e.id_of(i))
            }
            fn find_by_targetname(&self, after: Option<EntityId>, name: &str) -> Option<EntityId> {
                find(self.e, after, name, |r| r.targetname())
            }
            fn find_by_classname(&self, after: Option<EntityId>, name: &str) -> Option<EntityId> {
                find(self.e, after, name, |r| r.classname())
            }
            fn max_clients(&self) -> u8 {
                self.e.settings.max_clients
            }
            fn string_bytes(&self, s: StrId) -> std::borrow::Cow<'_, [u8]> {
                self.e.store.string_bytes(s)
            }
            fn point_contents(&self, p: Vec3) -> i32 {
                match self.e.world.as_ref() {
                    Some(w) => w.point_contents(&StoreView { engine: &*self.e }, p).map_or(csrs_world::consts::contents::EMPTY, |c| c.0),
                    None => csrs_world::consts::contents::EMPTY,
                }
            }
            fn fat_set(&self, org: Vec3, kind: SetKind) -> VisSet {
                let Some(w) = self.e.world.as_ref() else { return VisSet(Vec::new()) };
                match w.fat_set(org, kind, self.e.settings.novis) {
                    Ok(s) => s,
                    // A map whose node walk does not end (refused by csrs-world): everything is visible.
                    Err(_) => VisSet(vec![0xFF; w.vis.visbytes()]),
                }
            }
            fn check_visibility(&mut self, e: EntityId, set: Option<&VisSet>) -> Visibility {
                check_visibility(self.e, e, set)
            }
            fn map_name(&self) -> &str {
                &self.e.map_name
            }
            fn model_index(&self, path: &str) -> Option<ModelIndex> {
                self.e.models.iter().position(|m| m.eq_ignore_ascii_case(path)).filter(|&i| i > 0).map(|i| ModelIndex(i as u16))
            }
            // The game's clock is `globals->time`, not the engine's `sv.time`: see `Query::time`.
            #[allow(clippy::misnamed_getters)]
            // `globalvars_t::time` and `::frametime` are C `float`s assigned from doubles: the game sees them rounded.
            fn time(&self) -> f64 {
                f64::from(self.e.globals_time as f32)
            }
            fn frame_time(&self) -> f64 {
                f64::from(self.e.globals_frametime as f32)
            }
            fn cvar_float(&self, name: &str) -> f32 {
                self.e.cvars.float(name)
            }
            fn cvar_string(&self, name: &str) -> String {
                self.e.cvars.string(name)
            }
            fn userinfo(&self, c: ClientId, key: &str) -> String {
                self.e.clients.get(usize::from(c.0)).map(|cl| crate::info::value_for_key(&cl.net.userinfo, key).to_owned()).unwrap_or_default()
            }
            fn cvar(&self, name: &str) -> Option<CvarView> {
                self.e.cvars.find(name).map(|v| CvarView { string: v.string.clone(), value: v.value, flags: v.flags })
            }
            fn decal_index(&self, name: &str) -> Option<u16> {
                // `pfnDecalIndex` (`sv_game.c:2432-2444`): a case-insensitive search from index 1.
                self.e.decals.iter().position(|d| d.eq_ignore_ascii_case(name)).map(|i| i as u16 + 1)
            }
        }
    };
}

query_impl!(Cx);
query_impl!(NetCx);

/// The engine's services for one **network event** (`AddToFullPack`, `UpdateClientData`, …): the queries only.
/// It borrows the engine mutably for one reason, the leaf cache a visibility test may write
/// ([`Query::check_visibility`]); nothing a game can reach through it changes the simulation.
pub struct NetCx<'a, S: EntityStore> {
    pub(crate) e: &'a mut Engine<S>,
}

impl<'a, S: EntityStore> NetCx<'a, S> {
    pub(crate) fn new(e: &'a mut Engine<S>) -> Self {
        NetCx { e }
    }
}

impl<S: EntityStore> core::fmt::Debug for NetCx<'_, S> {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("NetCx").field("engine", &self.e).finish()
    }
}

fn find<S: EntityStore>(e: &Engine<S>, after: Option<EntityId>, name: &str, field: fn(&S::Rec) -> StrId) -> Option<EntityId> {
    // `FindEntityByString` walks slots from after's index + 1 (`sv_game.c`): a stale `after` keeps its place.
    let start = after.map_or(0, |a| usize::from(a.index()) + 1);
    (start..e.num_entities).filter(|&i| e.in_use(i)).find(|&i| *e.store.string_bytes(field(e.rec(i))) == *name.as_bytes()).map(|i| e.id_of(i))
}

/// `pfnCheckVisibility`: `SV_IsValidEdict`, then the beam upcast (`sv_game.c:4310-4319`), then the leaf test with
/// its headnode cache.
fn check_visibility<S: EntityStore>(e: &mut Engine<S>, id: EntityId, set: Option<&VisSet>) -> Visibility {
    let Some(mut i) = e.resolve(id) else { return Visibility::Hidden };
    let r = e.rec(i);
    if r.flags().contains(EntFlags::CUSTOMENTITY) {
        if let Some(o) = r.owner().and_then(|o| e.resolve(o)) {
            if e.rec(o).flags().contains(EntFlags::CLIENT) {
                i = o;
            }
        }
    }
    let Some(w) = e.world.as_ref() else { return Visibility::Leaf };
    let mut leafs = e.slots[i].leafs;
    let v = w.check_visibility(&mut leafs, set).unwrap_or(Visibility::Leaf);
    e.slots[i].leafs = leafs;
    v
}

impl<S: EntityStore> Context for Cx<'_, S> {
    fn ent_mut(&mut self, e: EntityId) -> Option<&mut Rec<Self>> {
        self.e.resolve(e).map(|i| self.e.rec_mut(i))
    }

    fn create(&mut self) -> Result<EntityId, EngineError> {
        let i = self.e.alloc_edict().ok_or(EngineError::NoFreeEdicts)?;
        self.log("eng.CreateEntity", Some(i));
        Ok(self.e.id_of(i))
    }

    fn remove(&mut self, e: EntityId) -> Result<(), EngineError> {
        let i = self.e.resolve(e).ok_or(EngineError::Stale(e))?;
        if i == 0 || i <= usize::from(self.e.settings.max_clients) {
            self.e.messages.push(format!("RemoveEntity refused for {e}"));
            return Err(EngineError::Protected(e));
        }
        self.log("eng.RemoveEntity", Some(i));
        self.e.free_edict(i, false);
        Ok(())
    }

    fn set_origin(&mut self, e: EntityId, origin: Vec3) {
        let Some(i) = self.e.resolve(e) else { return };
        self.log("eng.SetOrigin", Some(i));
        self.e.rec_mut(i).set_origin(origin);
        self.e.link_no_touch(i);
    }

    fn set_size(&mut self, e: EntityId, mins: Vec3, maxs: Vec3) {
        let Some(i) = self.e.resolve(e) else { return };
        self.log("eng.SetSize", Some(i));
        set_min_max_size(self.e, i, mins, maxs, true);
    }

    fn set_model(&mut self, e: EntityId, name: &str) -> Result<(), EngineError> {
        let i = self.e.resolve(e).ok_or(EngineError::Stale(e))?;
        self.log("eng.SetModel", Some(i));
        // `SV_SetModel` (`sv_game.c:216-265`).
        let name = name.trim_start_matches(['\\', '/']);
        let Some(mi) = self.model_index(name) else {
            self.e.messages.push(format!("SetModel: {name} is not precached"));
            return Ok(());
        };
        if mi == ModelIndex::WORLD {
            return Ok(());
        }
        let s = self.e.store.alloc_string(name);
        let r = self.e.rec_mut(i);
        r.set_model_name(s);
        r.set_modelindex(mi);
        let (mins, maxs) = match self.e.model_refs.get(usize::from(mi.0)).copied().flatten() {
            Some(ModelRef::Brush(m)) => self.e.world.as_ref().and_then(|w| w.map.model(m).ok()).map_or(([0.0; 3], [0.0; 3]), |m| (m.mins, m.maxs)),
            _ => ([0.0; 3], [0.0; 3]),
        };
        set_min_max_size(self.e, i, mins, maxs, true);
        Ok(())
    }

    fn link(&mut self, e: EntityId) {
        if let Some(i) = self.e.resolve(e) {
            self.e.link_no_touch(i);
        }
    }

    fn alloc_bytes(&mut self, s: &[u8]) -> StrId {
        self.e.store.alloc_bytes(s)
    }

    fn trace_line(&mut self, from: Vec3, to: Vec3, o: TraceOptions) -> TraceResult {
        let (skip, flags) = self.opts(&o);
        let r = match self.e.world.as_ref() {
            Some(w) => w.trace_line(&StoreView { engine: &*self.e }, from, to, o.ignore.move_type(), skip, flags),
            None => return TraceResult { fraction: 1.0, end: to, ..TraceResult::default() },
        };
        self.trace("TraceLine", r, to)
    }

    fn trace_hull(&mut self, from: Vec3, to: Vec3, hull: HullKind, o: TraceOptions) -> TraceResult {
        let (skip, flags) = self.opts(&o);
        let r = match self.e.world.as_ref() {
            Some(w) => w.trace_hull(&StoreView { engine: &*self.e }, from, to, o.ignore.move_type(), hull.0, skip, flags),
            None => return TraceResult { fraction: 1.0, end: to, ..TraceResult::default() },
        };
        self.trace("TraceHull", r, to)
    }

    fn precache_model(&mut self, path: &str) -> Result<ModelIndex, EngineError> {
        self.log("eng.PrecacheModel", None);
        // `PF_precache_model_I` (`sv_game.c:1260-1290`): a leading `!` makes the model optional (not fatal when
        // missing on the client).
        let (path, optional) = match path.strip_prefix('!') {
            Some(p) => (p, true),
            None => (path, false),
        };
        let index = if let Some(i) = self.model_index(path) {
            i
        } else {
            if self.e.state != State::Loading {
                return Err(EngineError::NotLoading);
            }
            if self.e.models.len() >= 512 {
                return Err(EngineError::TableFull);
            }
            let model = crate::resources::load_model(self.e, path);
            self.e.models.push(path.to_owned());
            self.e.model_refs.push(model);
            self.e.model_flags.push(0);
            ModelIndex((self.e.models.len() - 1) as u16)
        };
        if !optional {
            if let Some(f) = self.e.model_flags.get_mut(usize::from(index.0)) {
                *f |= crate::signon::RES_FATALIFMISSING as u8;
            }
        }
        Ok(index)
    }

    fn precache_sound(&mut self, path: &str) -> Result<SoundIndex, EngineError> {
        self.log("eng.PrecacheSound", None);
        if let Some(i) = self.e.sounds.iter().position(|s| s.eq_ignore_ascii_case(path)).filter(|&i| i > 0) {
            return Ok(SoundIndex(i as u16));
        }
        if self.e.state != State::Loading {
            return Err(EngineError::NotLoading);
        }
        if self.e.sounds.len() >= 512 {
            return Err(EngineError::TableFull);
        }
        self.e.sounds.push(path.to_owned());
        Ok(SoundIndex((self.e.sounds.len() - 1) as u16))
    }

    fn precache_event(&mut self, path: &str) -> Result<u16, EngineError> {
        self.log("eng.PrecacheEvent", None);
        let path = path.replace('\\', "/");
        if let Some(i) = self.e.events.iter().position(|s| s.eq_ignore_ascii_case(&path)).filter(|&i| i > 0) {
            return Ok(i as u16);
        }
        if self.e.state != State::Loading {
            return Err(EngineError::NotLoading);
        }
        if self.e.events.len() >= 1024 {
            return Err(EngineError::TableFull);
        }
        self.e.events.push(path);
        Ok((self.e.events.len() - 1) as u16)
    }

    fn precache_generic(&mut self, path: &str) -> Result<u16, EngineError> {
        self.log("eng.PrecacheGeneric", None);
        if self.e.state != State::Loading && !self.e.generic.iter().any(|g| g.eq_ignore_ascii_case(path)) {
            return Err(EngineError::NotLoading);
        }
        match self.e.generic_index(&path.replace('\\', "/")) {
            0 => Err(EngineError::TableFull),
            i => Ok(i),
        }
    }

    fn force_unmodified(&mut self, kind: csrs_game::ForceType, mins: Option<csrs_game::Vec3>, maxs: Option<csrs_game::Vec3>, path: &str) {
        self.log("eng.ForceUnmodified", None);
        self.e.force_unmodified(kind, mins, maxs, path);
    }

    fn emit_sound(&mut self, e: EntityId, channel: i32, sample: &str, volume: f32, attenuation: f32, flags: i32, pitch: i32) {
        if self.e.resolve(e).is_none() {
            return;
        }
        self.log("eng.EmitSound", self.e.resolve(e));
        self.e.start_sound(SoundEvent { ent: e, channel, sample: sample.to_owned(), volume, attenuation, flags, pitch }, None);
    }

    fn register_message(&mut self, name: &str, size: MsgSize) -> Result<UserMsgId, EngineError> {
        self.log("eng.RegUserMsg", None);
        self.e.register_user_msg(name, size)
    }

    fn message(&mut self, dest: Dest, msg: UserMsgId, args: &[MsgArg]) {
        self.e.user_message(dest, msg, args);
    }

    fn light_style(&mut self, style: u8, pattern: &str) {
        self.log("eng.LightStyle", None);
        self.e.set_light_style(style, pattern);
    }

    fn cvar_register(&mut self, name: &str, default: &str, flags: i32) {
        self.e.cvars.register(name, default, flags | crate::cvar::FCVAR_EXTDLL);
    }

    fn cvar_set(&mut self, name: &str, value: &str) {
        self.e.cvars.set(name, value);
        self.e.apply_physics_cvars();
    }

    fn cvar_set_float(&mut self, name: &str, value: f32) {
        self.cvar_set(name, &crate::cvar::format_value(value));
    }

    fn set_client_key_value(&mut self, c: ClientId, key: &str, value: &str) {
        // `pfnSetClientKeyValue` (`sv_game.c:3880-3910`): only a connected client, only a real change; the
        // userinfo then goes to everyone at the next frame.
        let Some(cl) = self.e.clients.get_mut(usize::from(c.0)) else { return };
        if matches!(cl.net.state, crate::msg::NetState::Free | crate::msg::NetState::Zombie) && !cl.active {
            return;
        }
        if crate::info::value_for_key(&cl.net.userinfo, key) == value {
            return;
        }
        if let Some(ui) = crate::info::set_value_for_key(&cl.net.userinfo, key, value, crate::info::MAX_INFO_STRING) {
            cl.net.userinfo = ui;
        }
        cl.net.resend_userinfo = true;
        cl.net.next_sendinfotime = 0.0;
    }

    fn set_view(&mut self, c: ClientId, view: Option<EntityId>) {
        // `pfnSetView` (`sv_game.c:3649-3677`): an invalid view entity, or the client's own, resets the view; the
        // view entity's number (the player's when reset) goes into the client's reliable stream at once. A fake
        // client gets no message (it keeps the view entity, which still counts for visibility).
        let ci = usize::from(c.0);
        let own = c.entity_index() as usize;
        if ci >= self.e.clients.len() || !self.e.in_use(own) {
            return;
        }
        let v = view.map(|v| usize::from(v.index())).filter(|&v| v != own && self.e.in_use(v));
        self.e.clients[ci].net.view_entity = v;
        if self.e.clients[ci].fake {
            return;
        }
        let n = v.unwrap_or(own) as u16;
        if let Some(t) = self.e.tables.as_ref() {
            csrs_msg::svc::write(&mut self.e.clients[ci].net.reliable, t, &csrs_msg::svc::Svc::SetView(n));
        }
    }

    fn set_client_maxspeed(&mut self, c: ClientId, speed: f32) {
        // `SV_SetClientMaxspeed` (`sv_client.c`): bounded by `movevars.maxspeed`, written to the physics info
        // (`maxspd`, formatted `%.f`) and to the entity.
        let max = self.e.settings.movevars.maxspeed;
        let speed = speed.clamp(-max, max);
        let i = c.entity_index() as usize;
        let Some(cl) = self.e.clients.get_mut(usize::from(c.0)) else { return };
        if let Some(p) = crate::info::set_value_for_key(&cl.physinfo, "maxspd", &format!("{:.0}", speed), crate::info::MAX_INFO_STRING) {
            cl.physinfo = p;
        }
        if self.e.in_use(i) {
            self.e.rec_mut(i).set_maxspeed(speed);
        }
    }

    fn random_long(&mut self, lo: i32, hi: i32) -> i32 {
        self.e.rng.random_long(lo, hi)
    }
    fn random_float(&mut self, lo: f32, hi: f32) -> f32 {
        self.e.rng.random_float(lo, hi)
    }

    fn move_world(&mut self) -> MoveWorld<'_> {
        let e = &mut *self.e;
        let w = e.world.as_ref().expect("move_world without a map");
        MoveWorld {
            map: &w.map,
            studio: &w.studio,
            bones: e.bones.as_ref(),
            features: e.settings.features,
            rng: &mut e.rng,
            // `Sys_FloatTime` for `PM_CheckStuck`'s 0.05 s throttle. C passes machine uptime (`Sys_DoubleTime`, rounded
            // to float by the caller, so its decisions depend on how long the machine has been up); this engine passes
            // simulation time on purpose: a deliberate deviation, decision D23 (S4 task 6a, `s4-results.md` 6a-2).
            real_time: e.time,
            sounds: &mut e.move_sounds,
            materials: e.materials.as_deref(),
        }
    }

    fn log(&mut self, msg: &str) {
        self.e.messages.push(msg.to_owned());
    }
    fn load_file(&mut self, path: &str) -> Option<Vec<u8>> {
        self.e.resources.load(path)
    }
}

/// `SV_SetMinMaxSize` (`sv_game.c:165-184`): backwards bounds are refused (and the entity only relinked).
pub(crate) fn set_min_max_size<S: EntityStore>(e: &mut Engine<S>, i: usize, mins: Vec3, maxs: Vec3, relink: bool) {
    if !e.in_use(i) {
        return;
    }
    if (0..3).any(|k| mins[k] > maxs[k]) {
        e.messages.push(format!("entity {i} has backwards mins/maxs"));
        if relink {
            e.link_no_touch(i);
        }
        return;
    }
    let r = e.rec_mut(i);
    r.set_mins(mins);
    r.set_maxs(maxs);
    r.set_size_vec([maxs[0] - mins[0], maxs[1] - mins[1], maxs[2] - mins[2]]);
    if relink {
        e.link_no_touch(i);
    }
}
