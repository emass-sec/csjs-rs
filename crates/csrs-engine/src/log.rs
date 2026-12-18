// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine's own call log, in the shape of `csrs-calllog` (`docs/calllog-format.md`): game events as `dll.*`,
//! engine services as `eng.*`, with their nesting depth. It exists to compare call **structure** with the
//! ReGameDLL recordings (map load order, a removal inside `Spawn`), not values; so it keeps names, depth, the
//! entity and the server time only.

use csrs_game::EntityId;

#[derive(Clone, Debug, PartialEq)]
pub struct Line {
    pub depth: u8,
    /// `dll.<event>` or `eng.<service>`.
    pub name: &'static str,
    pub ent: Option<EntityId>,
    /// The entity's class name at the time, when it has one.
    pub class: Option<String>,
    pub time: f64,
}

#[derive(Debug, Default)]
pub struct CallLog {
    pub enabled: bool,
    pub lines: Vec<Line>,
    pub depth: u8,
}

impl CallLog {
    pub fn push(&mut self, name: &'static str, ent: Option<EntityId>, class: Option<String>, time: f64) {
        if self.enabled {
            self.lines.push(Line { depth: self.depth, name, ent, class, time });
        }
    }
}
