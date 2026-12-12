// SPDX-License-Identifier: GPL-3.0-or-later
//! Files the engine reads come through the host (principle P6): natively from the game data folder, in a browser
//! or a test from memory. The engine itself does no I/O.

use std::collections::BTreeMap;

use csrs_game::EntityStore;
use csrs_world::studio::{StudioModel, StudioRef};
use csrs_world::ModelRef;

use crate::Engine;

/// Where the engine's files come from.
pub trait Resources {
    /// The file's bytes, by game path (`models/player.mdl`), or `None` when it is missing.
    fn load(&self, path: &str) -> Option<Vec<u8>>;
}

/// No files at all.
#[derive(Debug, Default)]
pub struct NoResources;

impl Resources for NoResources {
    fn load(&self, _path: &str) -> Option<Vec<u8>> {
        None
    }
}

/// Files held in memory (tests, the wasm host).
#[derive(Debug, Default)]
pub struct MemResources {
    pub files: BTreeMap<String, Vec<u8>>,
}

impl Resources for MemResources {
    fn load(&self, path: &str) -> Option<Vec<u8>> {
        self.files.iter().find(|(k, _)| k.eq_ignore_ascii_case(path)).map(|(_, v)| v.clone())
    }
}

/// `Mod_ForName` for a precached model: a brush submodel by number, a studio model parsed (or preloaded by the
/// host), anything else an empty collision model. A missing studio model leaves the index without a model, as the
/// C engine leaves `sv.models[i]` null (`SV_ModelHandle` then answers nothing).
pub(crate) fn load_model<S: EntityStore>(e: &mut Engine<S>, path: &str) -> Option<ModelRef> {
    let lower = path.to_ascii_lowercase();
    if let Some(n) = lower.strip_prefix('*') {
        let n: usize = n.parse().ok()?;
        return e.world.as_ref().filter(|w| n < w.map.bsp.models.len()).map(|_| ModelRef::Brush(n));
    }
    if lower.ends_with(".mdl") {
        let model = match e.preloaded.iter().position(|(k, _)| k.eq_ignore_ascii_case(path)) {
            Some(k) => Some(e.preloaded[k].1.clone()),
            None => e.resources.load(path).and_then(|b| StudioModel::parse(&b).ok()),
        };
        let Some(m) = model else {
            e.messages.push(format!("model {path} could not be loaded"));
            return None;
        };
        let w = e.world.as_mut()?;
        let flags = m.flags;
        w.studio.models.push(m);
        return Some(ModelRef::Studio(StudioRef { id: (w.studio.models.len() - 1) as u32, flags }));
    }
    Some(ModelRef::Other)
}
