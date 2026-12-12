// SPDX-License-Identifier: GPL-3.0-or-later
//! `Cx`: the engine's services for one game event (`csrs_game::Context`). It borrows the whole engine mutably for
//! the call; the game is a separate value, so both `&mut` borrows coexist without interior mutability (section 7.1).
//! No service calls a game event (R2): trigger touches, `Think`, `Touch` and `Blocked` happen only in the engine's
//! own physics, where the engine holds the game.

use csrs_game::context::Rec;
use csrs_game::{ClientId, Context, EngineError, EntFlags, EntityId, EntityStore, HullKind, ModelIndex, MoveWorld, Record, SetKind, SoundIndex, StrId, TraceOptions, TraceResult, Vec3, VisSet, Visibility};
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

    fn find(&self, after: Option<EntityId>, name: &str, field: fn(&Rec<Self>) -> StrId) -> Option<EntityId> {
        // `FindEntityByString` walks slots from after's index + 1 (`sv_game.c`): a stale `after` keeps its place.
        let start = after.map_or(0, |a| usize::from(a.index()) + 1);
        (start..self.e.num_entities).filter(|&i| self.e.in_use(i)).find(|&i| self.e.strings.get(field(self.e.rec(i))) == name).map(|i| self.e.id_of(i))
    }
}

impl<S: EntityStore> Context for Cx<'_, S> {
    type Store = S;

    fn resolve(&self, e: EntityId) -> bool {
        self.e.resolve(e).is_some()
    }
    fn ent(&self, e: EntityId) -> Option<&Rec<Self>> {
        self.e.resolve(e).map(|i| self.e.rec(i))
    }
    fn ent_mut(&mut self, e: EntityId) -> Option<&mut Rec<Self>> {
        self.e.resolve(e).map(|i| self.e.rec_mut(i))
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
        let s = self.e.strings.alloc(name);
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

    fn next_entity(&self, after: Option<EntityId>) -> Option<EntityId> {
        let start = after.map_or(0, |a| usize::from(a.index()) + 1);
        (start..self.e.num_entities).find(|&i| self.e.in_use(i)).map(|i| self.e.id_of(i))
    }
    fn find_by_targetname(&self, after: Option<EntityId>, name: &str) -> Option<EntityId> {
        self.find(after, name, |r| r.targetname())
    }
    fn find_by_classname(&self, after: Option<EntityId>, name: &str) -> Option<EntityId> {
        self.find(after, name, |r| r.classname())
    }

    fn alloc_string(&mut self, s: &str) -> StrId {
        self.e.strings.alloc(s)
    }
    fn string(&self, s: StrId) -> &str {
        self.e.strings.get(s)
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
        // `SV_IsValidEdict`, then the beam upcast (`sv_game.c:4310-4319`).
        let Some(mut i) = self.e.resolve(e) else { return Visibility::Hidden };
        let r = self.e.rec(i);
        if r.flags().contains(EntFlags::CUSTOMENTITY) {
            if let Some(o) = r.owner().and_then(|o| self.e.resolve(o)) {
                if self.e.rec(o).flags().contains(EntFlags::CLIENT) {
                    i = o;
                }
            }
        }
        let Some(w) = self.e.world.as_ref() else { return Visibility::Leaf };
        let mut leafs = self.e.slots[i].leafs;
        let v = w.check_visibility(&mut leafs, set).unwrap_or(Visibility::Leaf);
        self.e.slots[i].leafs = leafs;
        v
    }

    fn precache_model(&mut self, path: &str) -> Result<ModelIndex, EngineError> {
        self.log("eng.PrecacheModel", None);
        if let Some(i) = self.model_index(path) {
            return Ok(i);
        }
        if self.e.state != State::Loading {
            return Err(EngineError::NotLoading);
        }
        if self.e.models.len() >= 512 {
            return Err(EngineError::TableFull);
        }
        let model = crate::resources::load_model(self.e, path);
        self.e.models.push(path.to_owned());
        self.e.model_refs.push(model);
        Ok(ModelIndex((self.e.models.len() - 1) as u16))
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

    fn model_index(&self, path: &str) -> Option<ModelIndex> {
        self.e.models.iter().position(|m| m.eq_ignore_ascii_case(path)).filter(|&i| i > 0).map(|i| ModelIndex(i as u16))
    }

    fn emit_sound(&mut self, e: EntityId, channel: i32, sample: &str, volume: f32, attenuation: f32, flags: i32, pitch: i32) {
        if self.e.resolve(e).is_none() {
            return;
        }
        self.log("eng.EmitSound", self.e.resolve(e));
        self.e.sound_out.push(SoundEvent { ent: e, channel, sample: sample.to_owned(), volume, attenuation, flags, pitch });
    }

    // The game's clock is `globals->time`, not the engine's `sv.time`: see `Context::time`.
    #[allow(clippy::misnamed_getters)]
    // `globalvars_t::time` and `::frametime` are C `float`s assigned from doubles: the game sees them rounded.
    fn time(&self) -> f64 {
        f64::from(self.e.globals_time as f32)
    }
    fn frame_time(&self) -> f64 {
        f64::from(self.e.globals_frametime as f32)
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
            real_time: e.time,
            sounds: &mut e.move_sounds,
            materials: e.materials.as_deref(),
        }
    }

    fn log(&mut self, msg: &str) {
        self.e.messages.push(msg.to_owned());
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
