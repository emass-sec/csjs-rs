// SPDX-License-Identifier: GPL-3.0-or-later
//! `Cx`: the engine's services for one game event (`csrs_game::Context`). It borrows the whole engine mutably for
//! the call; the game is a separate value, so both `&mut` borrows coexist without interior mutability (section 7.1).
//! No service calls a game event (R2): trigger touches, `Think`, `Touch` and `Blocked` happen only in the engine's
//! own physics, where the engine holds the game.

use csrs_game::context::Rec;
use csrs_game::{
    ClientId, Context, CvarView, Dest, EngineError, EntFlags, EntityId, EntityStore, HullKind, ModelIndex, ModelView, MoveWorld, MsgArg, MsgSize, Query, Record, SetKind, SoundIndex, StrField, StrId, TraceOptions, TraceResult, UserMsgId, Vec3,
    VisSet, Visibility,
};
use csrs_world::ModelRef;

use crate::view::StoreView;
use crate::{trace_result, Client, Engine, SoundEvent, State};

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
            fn number_of_entities(&self) -> usize {
                self.e.slots().iter().filter(|s| !s.free).count()
            }
            fn client_entity(&self, c: ClientId) -> Option<EntityId> {
                self.e.entity_at(c.entity_index())
            }
            fn client_address(&self, c: ClientId) -> String {
                let a = self.e.clients.get(usize::from(c.0)).map(|cl| cl.net.address.clone()).unwrap_or_default();
                if a.is_empty() { "loopback".into() } else { a }
            }
            fn entity_at(&self, index: u16) -> Option<EntityId> {
                self.e.entity_at(index)
            }
            fn next_entity(&self, after: Option<EntityId>) -> Option<EntityId> {
                let start = after.map_or(0, |a| usize::from(a.index()) + 1);
                (start..self.e.num_entities).find(|&i| self.e.in_use(i)).map(|i| self.e.id_of(i))
            }
            fn find_by_string(&self, after: Option<EntityId>, field: StrField, value: &[u8]) -> Option<EntityId> {
                find(self.e, after, field, value)
            }
            fn find_in_sphere(&self, after: Option<EntityId>, org: Vec3, radius: f32) -> Option<EntityId> {
                find_in_sphere(self.e, after, org, radius)
            }
            fn max_clients(&self) -> u8 {
                self.e.settings.max_clients
            }
            fn string_bytes(&self, s: StrId) -> std::borrow::Cow<'_, [u8]> {
                self.e.store.string_bytes(s)
            }
            fn point_contents(&mut self, p: Vec3) -> i32 {
                // A failed query is recorded (or stops the server) and answers empty, as the physics' own.
                crate::phys::point_contents(self.e, p).0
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
            fn model(&self, index: ModelIndex) -> Option<ModelView<'_>> {
                let i = usize::from(index.0);
                let (kind, frames, _) = self.e.model_meta.get(i).copied().flatten()?;
                Some(ModelView { path: self.e.models.get(i)?, kind, frames })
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
            fn user_id(&self, c: ClientId) -> Option<i32> {
                self.e.clients.get(usize::from(c.0)).map(|cl| cl.net.userid)
            }
            fn auth_id(&self, c: ClientId) -> String {
                let Some(cl) = self.e.clients.get(usize::from(c.0)) else { return String::new() };
                if cl.fake {
                    return "ID_BOT".into();
                }
                if cl.net.address.is_empty() || cl.net.address == "loopback" {
                    return "ID_LOOPBACK".into();
                }
                if self.e.cvars.float("sv_lan") != 0.0 {
                    return "ID_LAN".into();
                }
                let key = &cl.net.hashedcdkey;
                let n = key.iter().position(|&b| b == 0).unwrap_or(key.len());
                // `result[MAX_QPATH]`: at most 63 bytes, which a 33-byte key never reaches.
                format!("ID_{}", String::from_utf8_lossy(&key[..n]))
            }
            fn current_client(&self) -> Option<ClientId> {
                self.e.current_client
            }
            fn view_entity(&self, c: ClientId) -> Option<EntityId> {
                let v = self.e.clients.get(usize::from(c.0))?.net.view_entity?;
                self.e.in_use(v).then(|| self.e.id_of(v))
            }
            fn local_weapons(&self, c: ClientId) -> bool {
                self.e.clients.get(usize::from(c.0)).is_some_and(|cl| cl.net.local_weapons)
            }
            fn voice_listening(&self, receiver: ClientId, sender: ClientId) -> bool {
                let r = usize::from(receiver.0);
                r < self.e.clients.len() && self.e.clients.get(usize::from(sender.0)).is_some_and(|cl| cl.net.listeners & (1 << r) != 0)
            }
            fn physinfo(&self, c: ClientId) -> String {
                self.e.clients.get(usize::from(c.0)).map(|cl| cl.physinfo.clone()).unwrap_or_default()
            }
            fn userinfo(&self, c: ClientId, key: &str) -> String {
                self.e.clients.get(usize::from(c.0)).map(|cl| crate::info::value_for_key(&cl.net.userinfo, key).to_owned()).unwrap_or_default()
            }
            fn cvar(&self, name: &str) -> Option<CvarView> {
                self.e.cvars.find(name).map(|v| CvarView { string: v.string.clone(), value: v.value, flags: v.flags })
            }
            fn cvar_generation(&self) -> u64 {
                self.e.cvars.generation()
            }
            fn server_info(&self) -> String {
                self.e.cvars.serverinfo()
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

/// `SV_FindEntityByString` (`sv_game.c:1467-1515`): slots from after's index + 1 (a stale `after` keeps its place) to
/// `numEntities`, skipping free slots and, with more than one client slot, the slots of clients not spawned; an empty
/// value finds nothing; the comparison is `Q_strcmp`, byte for byte.
fn find<S: EntityStore>(e: &Engine<S>, after: Option<EntityId>, field: StrField, value: &[u8]) -> Option<EntityId> {
    if value.is_empty() {
        return None;
    }
    let spawned_only = e.settings.max_clients != 1;
    searchable(e, after, spawned_only).find(|&i| *e.store.string_bytes(field.get(e.rec(i))) == *value).map(|i| e.id_of(i))
}

/// The slots the find services walk: in use, after `after`'s slot, a client slot only while its client is spawned
/// when `spawned_only` (`SV_ClientFromEdict(ent, spawned_only)`, `sv_game.c:1229-1248`: the string search passes
/// `svs.maxclients != 1`, `:1499`; the sphere search always `true`, `:1568-1569`), else any client slot in use.
/// Without `after` the walk starts at slot 1: both C loops begin `e = 0; for( e++; ...)` (`sv_game.c:1475-1492`,
/// `:1553-1560`), so the world is never an answer.
/// (S4 task 9: from slot 0, a sphere around a point within its radius of the world's box at the origin answered the
/// world, where C went on to the first player; found against the C bot session on `cs_office`.)
fn searchable<S: EntityStore>(e: &Engine<S>, after: Option<EntityId>, spawned_only: bool) -> impl Iterator<Item = usize> + '_ {
    let start = after.map_or(1, |a| usize::from(a.index()) + 1);
    let max_clients = usize::from(e.settings.max_clients);
    let client_ok = move |i: usize| i == 0 || i > max_clients || !spawned_only || e.clients.get(i - 1).is_some_and(Client::spawned);
    (start..e.num_entities).filter(move |&i| e.in_use(i) && client_ok(i))
}

/// `pfnFindEntityInSphere` (`sv_game.c:1551-1590`): the box-to-point distance squared, summed in float per axis
/// while it is not over the radius squared, must be under it.
fn find_in_sphere<S: EntityStore>(e: &Engine<S>, after: Option<EntityId>, org: Vec3, radius: f32) -> Option<EntityId> {
    let r2 = radius * radius;
    searchable(e, after, true)
        .find(|&i| {
            let (lo, hi) = (e.rec(i).absmin(), e.rec(i).absmax());
            let mut d = 0.0f32;
            for j in 0..3 {
                if d > r2 {
                    break;
                }
                let o = if org[j] < lo[j] {
                    org[j] - lo[j]
                } else if org[j] > hi[j] {
                    org[j] - hi[j]
                } else {
                    0.0
                };
                d += o * o;
            }
            d < r2
        })
        .map(|i| e.id_of(i))
}

/// `SV_CheckClientPVS` (`sv_game.c:1599-1660`): the next client slot after `check` (cycling through 1..=maxclients)
/// that is in use, holds the game's player (C: `pvPrivateData`; here the client is active, which it is from
/// `ClientPutInServer` on [inferred equivalent]) and is not `FL_NOTARGET`, or `check` itself; its PVS at the eyes
/// becomes the check set (all visible without vis data or outside the map). The portal-camera merge needs view
/// entities the engine does not keep (`SetView` sets one camera, not C's list): not done, recorded in 6c.
fn check_client_pvs<S: EntityStore>(e: &mut Engine<S>, check: usize, _merge: bool) -> usize {
    let max = usize::from(e.settings.max_clients).max(1);
    let check = check.clamp(1, max);
    let mut i = if check == max { 1 } else { check + 1 };
    loop {
        if i == max + 1 {
            i = 1;
        }
        if i == check {
            break;
        }
        let ok = e.in_use(i) && e.clients.get(i - 1).is_some_and(|c| c.active) && !e.rec(i).flags().contains(EntFlags::NOTARGET);
        if ok {
            break;
        }
        i += 1;
    }
    let Some(w) = e.world.as_ref() else { return i };
    let r = e.rec(i);
    let (o, v) = (r.origin(), r.view_ofs());
    let pvs = w.pvs_for_point([o[0] + v[0], o[1] + v[1], o[2] + v[2]]).ok().flatten();
    e.client_pvs = pvs.map_or_else(|| vec![0xFF; w.vis.visbytes()], |p| p.0);
    i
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
            // A sprite's box from its header (task 6c: `env_sprite` on de_aztec); a studio model's stays empty.
            Some(ModelRef::Other) => self.e.model_meta.get(usize::from(mi.0)).copied().flatten().and_then(|m| m.2).unwrap_or(([0.0; 3], [0.0; 3])),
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
            Some(w) => w.trace_line(&StoreView { engine: &*self.e }, from, to, o.ignore.move_type() | i32::from(o.ignore_glass) << 8, skip, flags),
            None => return TraceResult { fraction: 1.0, end: to, ..TraceResult::default() },
        };
        self.trace("TraceLine", r, to)
    }

    fn trace_hull(&mut self, from: Vec3, to: Vec3, hull: HullKind, o: TraceOptions) -> TraceResult {
        let (skip, flags) = self.opts(&o);
        let r = match self.e.world.as_ref() {
            Some(w) => w.trace_hull(&StoreView { engine: &*self.e }, from, to, o.ignore.move_type() | i32::from(o.ignore_glass) << 8, hull.0, skip, flags),
            None => return TraceResult { fraction: 1.0, end: to, ..TraceResult::default() },
        };
        self.trace("TraceHull", r, to)
    }

    fn trace_monster_hull(&mut self, e: EntityId, from: Vec3, to: Vec3, o: TraceOptions) -> Option<TraceResult> {
        let i = self.e.resolve(e)?;
        let r = self.e.rec(i);
        let (mins, maxs, monster_clip) = (r.mins(), r.maxs(), r.flags().contains(EntFlags::MONSTERCLIP));
        let (skip, flags) = self.opts(&o);
        let r = match self.e.world.as_ref() {
            Some(w) => w.sv_move(&StoreView { engine: &*self.e }, from, mins, maxs, to, o.ignore.move_type() | i32::from(o.ignore_glass) << 8, skip, monster_clip, flags),
            None => return Some(TraceResult { fraction: 1.0, end: to, ..TraceResult::default() }),
        };
        Some(self.trace("TraceMonsterHull", r, to))
    }

    fn trace_model(&mut self, e: EntityId, from: Vec3, to: Vec3, hull: HullKind, simple_box: bool) -> Option<TraceResult> {
        // `SV_IsValidEdict` first: a free slot or a stale handle leaves the result unwritten.
        let i = self.e.resolve(e)?;
        let flags = if simple_box { FTRACE_SIMPLEBOX } else { 0 };
        let r = match self.e.world.as_ref() {
            Some(w) => w.trace_model(&StoreView { engine: &*self.e }, from, to, hull.0, i as u32, flags),
            None => return Some(TraceResult { fraction: 1.0, end: to, ..TraceResult::default() }),
        };
        match r {
            Ok(Some(t)) => Some(self.trace("TraceModel", Ok(t), to)),
            Ok(None) => None,
            Err(err) => Some(self.trace("TraceModel", Err(err), to)),
        }
    }

    fn trace_texture(&mut self, e: EntityId, from: Vec3, to: Vec3) -> Option<Vec<u8>> {
        // `SV_IsValidEdict` first: a free slot or a stale handle answers NULL.
        let i = self.e.resolve(e)?;
        let w = self.e.world.as_ref()?;
        match w.trace_texture(&StoreView { engine: &*self.e }, i as u32, from, to) {
            Ok(sid) => sid.and_then(|s| w.map.surface_texture(s)).map(<[u8]>::to_vec),
            Err(err) => {
                self.e.note_world_error("TraceTexture", &err);
                None
            }
        }
    }

    fn drop_to_floor(&mut self, e: EntityId, simple_box: bool) -> Option<(i32, TraceResult)> {
        let i = self.e.resolve(e)?;
        let r = self.e.rec(i);
        let (org, mins, maxs) = (r.origin(), r.mins(), r.maxs());
        let monster_clip = r.flags().contains(EntFlags::MONSTERCLIP);
        let end = [org[0], org[1], org[2] - 256.0];
        let flags = if simple_box { FTRACE_SIMPLEBOX } else { 0 };
        let w = self.e.world.as_ref()?;
        let t = match w.sv_move(&StoreView { engine: &*self.e }, org, mins, maxs, end, 0, Some(i as u32), monster_clip, flags) {
            Ok(t) => t,
            Err(err) => {
                self.e.note_world_error("DropToFloor", &err);
                return Some((0, TraceResult { fraction: 1.0, end, ..TraceResult::default() }));
            }
        };
        let tr = trace_result(self.e, &t);
        if t.allsolid {
            return Some((-1, tr));
        }
        if t.fraction == 1.0 {
            return Some((0, tr));
        }
        let rec = self.e.rec_mut(i);
        rec.set_origin(t.endpos);
        self.e.link_no_touch(i);
        let rec = self.e.rec_mut(i);
        rec.set_flags(rec.flags() | EntFlags::ONGROUND);
        rec.set_groundentity(tr.hit);
        Some((1, tr))
    }

    fn find_client_in_pvs(&mut self, e: EntityId) -> Option<EntityId> {
        let i = self.e.resolve(e)?;
        let merge = self.e.rec(i).flags().contains(EntFlags::MONSTER);
        let delta = self.e.time - self.e.check_client.1;
        if !(0.0..0.1).contains(&delta) {
            let c = check_client_pvs(self.e, self.e.check_client.0, merge);
            self.e.check_client = (c, self.e.time);
        }
        let c = self.e.check_client.0;
        if c == 0 || c > usize::from(self.e.settings.max_clients) || !self.e.in_use(c) || !self.e.clients.get(c - 1).is_some_and(Client::spawned) {
            return None;
        }
        // `ENGINE_PHYSICS_PUSHER_EXT` is off for ReGameDLL, which exports no physics interface (`sv_phys.c:2115-2127`
        // [inferred]): the eyes, never a brush model's centre.
        let r = self.e.rec(i);
        let (o, v) = (r.origin(), r.view_ofs());
        let view = [o[0] + v[0], o[1] + v[1], o[2] + v[2]];
        let w = self.e.world.as_ref()?;
        let cluster = w.point_cluster(view).unwrap_or(-1);
        csrs_world::vis::VisSet(self.e.client_pvs.clone()).contains(cluster).then(|| self.e.id_of(c))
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
            let (model, meta) = crate::resources::load_model(self.e, path);
            self.e.models.push(path.to_owned());
            self.e.model_refs.push(model);
            self.e.model_meta.push(meta);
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
        // Only a sound the game marked `SND_FILTER_CLIENT` skips the current client (`sv_game.c:2059-2063`, `:435`).
        let current = self.e.current_client.filter(|_| flags as u32 & crate::msg::snd::FILTER_CLIENT != 0);
        self.e.start_sound(SoundEvent { ent: e, channel, sample: sample.to_owned(), volume, attenuation, flags, pitch }, current);
    }

    fn playback_event(&mut self, p: &csrs_game::EventParams) {
        self.log("eng.PlaybackEvent", p.invoker.and_then(|e| self.e.resolve(e)));
        self.e.playback_event(p);
    }

    fn emit_ambient_sound(&mut self, e: Option<EntityId>, pos: Vec3, sample: &str, volume: f32, attenuation: f32, flags: i32, pitch: i32) {
        self.e.ambient_sound(e, pos, sample, volume, attenuation, flags, pitch);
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

    fn static_decal(&mut self, origin: Vec3, decal: u16, entity: i32, model: u16) {
        self.e.static_decal(origin, decal, entity, model);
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

    fn set_server_info(&mut self, key: &str, value: &str) -> bool {
        self.e.cvars.set_serverinfo_key(key, value)
    }
    fn set_client_key_value(&mut self, c: ClientId, key: &str, value: &str) {
        // `pfnSetClientKeyValue` (`sv_game.c:3897-3918`): only a connected client, only a real change; the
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

    fn client_command(&mut self, e: Option<EntityId>, text: &[u8]) {
        // `pfnClientCommand` (`sv_game.c:2346-2375`), after the formatting: nothing unless the server is active; the
        // edict must be a valid one of a client slot, in any state (`SV_ClientFromEdict( pEdict, false )`,
        // `:1229-1248`), else a console message; nothing for a fake client; then `SV_IsValidCmd` (`:1212-1220`): the
        // line goes into the reliable stream only if it ends in a newline or ';', else another console message.
        if self.e.state != State::Active {
            return;
        }
        let n = self.e.clients.len();
        let Some(ci) = e.and_then(|e| self.e.resolve(e)).filter(|&i| (1..=n).contains(&i) && self.e.in_use(i)).map(|i| i - 1) else {
            self.e.messages.push("Error: stuffcmd: client is not spawned!".to_owned());
            return;
        };
        if self.e.clients[ci].fake {
            return;
        }
        if matches!(text.last(), Some(b'\n' | b';')) {
            if let Some(t) = self.e.tables.as_ref() {
                csrs_msg::svc::write(&mut self.e.clients[ci].net.reliable, t, &csrs_msg::svc::Svc::StuffText(csrs_msg::Text::new(text)));
            }
        } else {
            self.e.messages.push(format!("Error: Tried to stuff bad command {}", String::from_utf8_lossy(text)));
        }
    }

    fn set_voice_listening(&mut self, receiver: ClientId, sender: ClientId, listen: bool) -> bool {
        let (r, n) = (usize::from(receiver.0), self.e.clients.len());
        if r >= n || usize::from(sender.0) >= n {
            return false;
        }
        let l = &mut self.e.clients[usize::from(sender.0)].net.listeners;
        if listen {
            *l |= 1 << r;
        } else {
            *l &= !(1 << r);
        }
        true
    }

    fn set_physics_key_value(&mut self, c: ClientId, key: &str, value: &str) {
        // `Info_SetValueForKey` refuses `*` keys (`infostring.c:487-494`).
        if key.starts_with('*') {
            return;
        }
        let Some(cl) = self.e.clients.get_mut(usize::from(c.0)) else { return };
        if let Some(p) = crate::info::set_value_for_key(&cl.physinfo, key, value, crate::info::MAX_INFO_STRING) {
            cl.physinfo = p;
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

    fn file_size(&mut self, path: &str) -> Option<u64> {
        self.e.resources.size(path)
    }

    fn engine_file_size(&mut self, path: &str) -> Option<u64> {
        self.e.engine_file_size(path)
    }

    fn server_command(&mut self, text: &str) {
        self.e.server_command_text(text);
    }

    fn server_execute(&mut self) {
        self.e.nested("ServerExecute", |e, g| e.cbuf_execute(g));
    }

    fn create_fake_client(&mut self, name: &str) -> Option<EntityId> {
        self.e.nested("CreateFakeClient", |e, g| e.fake_connect(g, name)).flatten()
    }

    fn run_player_move(&mut self, ent: EntityId, mv: &csrs_game::BotMove) -> bool {
        // `SV_ClientFromEdict(pClient, true)`: a valid edict of a client slot whose client is spawned.
        let i = usize::from(ent.index());
        if self.e.resolve(ent).is_none() || i == 0 || i > self.e.clients.len() {
            return false;
        }
        let c = ClientId((i - 1) as u8);
        self.e.nested("RunPlayerMove", |e, g| e.run_player_move(g, c, mv).is_ok()).unwrap_or(false)
    }

    fn change_level(&mut self, level: &str, landmark: &str) {
        self.e.game_change_level(level, landmark);
    }

    fn is_map_valid(&mut self, name: &str) -> bool {
        // `pfnIsMapValid` (`sv_game.c:3720-3727`): `MAP_IS_EXIST` alone.
        self.e.map_flags(name).exists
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
