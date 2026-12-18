// SPDX-License-Identifier: GPL-3.0-or-later
//! Entity and client handles (`docs/game-interface.md`, section 6).

/// An entity: its slot (the protocol's entity number) and the slot's serial when the handle was made.
///
/// A handle resolves only while the slot is in use **and** has the same serial. The engine bumps the serial every
/// time it frees the slot (`SV_FreeEdict`, `sv_game.c:1002`), and serials survive map changes (the C engine keeps
/// its edict array across maps too), so a handle never names a later occupant of its slot: not after reuse in the
/// same map, not after a map change.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct EntityId {
    index: u16,
    serial: u32,
}

impl EntityId {
    /// A handle as the engine or a store makes it. A game may build one too; it resolves only if it is right.
    pub const fn new(index: u16, serial: u32) -> Self {
        EntityId { index, serial }
    }
    /// The slot, which is also the wire entity number.
    pub const fn index(self) -> u16 {
        self.index
    }
    pub const fn serial(self) -> u32 {
        self.serial
    }
}

impl core::fmt::Display for EntityId {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        write!(f, "#{}.{}", self.index, self.serial)
    }
}

/// A client slot, `0..max_clients`. Its player entity is slot + 1.
#[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Debug)]
pub struct ClientId(pub u8);

impl ClientId {
    /// The player entity's slot.
    pub const fn entity_index(self) -> u16 {
        self.0 as u16 + 1
    }
}
