// SPDX-License-Identifier: GPL-3.0-or-later
//! Network events (S4 6c part 5): `pfnPlaybackEvent` (`SV_PlaybackEventFull`, `sv_game.c:3999-4198`), the reliable
//! form (`SV_PlaybackReliableEvent`, `:1157-1180`) and each client's queue, sent after the packet entities of its next
//! frame (`SV_EmitEvents`, `sv_frame.c:365-477`).
//!
//! **Who receives.** Spawned clients with a transport. With a valid invoker: those its group mask lets see it
//! (`SV_CheckGroupTrace`) and, unless the event is `FEV_GLOBAL`, whose view is in the fat PAS around the invoker's eyes.
//! `FEV_NOTHOST` skips the invoker (or the current client) when it predicts its weapons (`cl_lw`); `FEV_HOSTONLY`
//! sends to the invoker only. Both are cleared when the invoker is not a spawned client.
//!
//! **Queue.** 64 slots per client (`MAX_EVENT_QUEUE`); an `FEV_UPDATE` event replaces the same event from the same
//! invoker, otherwise the first free slot is used, and the event is dropped when none is free. A frame sends at most
//! 31 when 32 or more are queued, and clears the whole queue.

use csrs_bitio::BitWriter;
use csrs_delta::layout::StructId;
use csrs_game::{EntFlags, EntityStore, EventParams, Record, SetKind, Vec3};

use crate::msg::NetState;
use crate::Engine;

/// `MAX_EVENT_QUEUE` (`common/world.h:117`).
pub const MAX_EVENT_QUEUE: usize = 64;
/// `MAX_EVENTS` (`common/protocol.h:107`) and `MAX_EVENT_BITS`.
pub const MAX_EVENTS: usize = 1024;
const MAX_EVENT_BITS: u32 = 10;
const MAX_ENTITY_BITS: u32 = 13;
/// `svc_event` and `svc_event_reliable` (`common/protocol.h:25`, `:43`).
const SVC_EVENT: i32 = 3;
const SVC_EVENT_RELIABLE: i32 = 21;

/// `FEV_*` (`common/event_flags.h`).
pub mod fev {
    pub const NOTHOST: i32 = 1 << 0;
    pub const RELIABLE: i32 = 1 << 1;
    pub const GLOBAL: i32 = 1 << 2;
    pub const UPDATE: i32 = 1 << 3;
    pub const HOSTONLY: i32 = 1 << 4;
    pub const SERVER: i32 = 1 << 5;
    pub const CLIENT: i32 = 1 << 6;
}
/// `FEVENT_ORIGIN`, `FEVENT_ANGLES` (`common/event_args.h:19-22`).
const FEVENT_ORIGIN: i32 = 1 << 0;
const FEVENT_ANGLES: i32 = 1 << 1;

/// `event_args_t` (`common/event_args.h`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct EventArgs {
    pub flags: i32,
    pub entindex: i32,
    pub origin: Vec3,
    pub angles: Vec3,
    pub velocity: Vec3,
    pub ducking: i32,
    pub fparam1: f32,
    pub fparam2: f32,
    pub iparam1: i32,
    pub iparam2: i32,
    pub bparam1: i32,
    pub bparam2: i32,
}

impl EventArgs {
    /// The C struct's bytes (the delta layout `event_args_t`), for the delta writer and the all-zero test.
    pub fn image(&self) -> Vec<u8> {
        let mut b = Vec::with_capacity(72);
        let i = |b: &mut Vec<u8>, v: i32| b.extend_from_slice(&v.to_le_bytes());
        let f = |b: &mut Vec<u8>, v: f32| b.extend_from_slice(&v.to_le_bytes());
        i(&mut b, self.flags);
        i(&mut b, self.entindex);
        for v in self.origin.iter().chain(&self.angles).chain(&self.velocity) {
            f(&mut b, *v);
        }
        i(&mut b, self.ducking);
        f(&mut b, self.fparam1);
        f(&mut b, self.fparam2);
        for v in [self.iparam1, self.iparam2, self.bparam1, self.bparam2] {
            i(&mut b, v);
        }
        b
    }
}

/// One queued event (`event_info_t`); `entity_index` is -1 with no invoker.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct EventInfo {
    pub index: u16,
    pub fire_time: f32,
    pub entity_index: i32,
    pub flags: i32,
    pub args: EventArgs,
}

/// A client's queue (`event_state_t`): `MAX_EVENT_QUEUE` slots, `None` free.
pub type EventQueue = Vec<Option<EventInfo>>;

/// `VectorIsNull`.
fn is_null(v: Vec3) -> bool {
    v == [0.0; 3]
}

impl<S: EntityStore> Engine<S> {
    /// `SV_PlaybackEventFull`.
    pub(crate) fn playback_event(&mut self, p: &EventParams) {
        let mut flags = p.flags;
        if flags & fev::CLIENT != 0 {
            return;
        }
        let index = usize::from(p.index);
        if !(1..MAX_EVENTS).contains(&index) {
            self.messages.push(format!("SV_PlaybackEventFull: invalid eventindex {index}"));
            return;
        }
        let Some(name) = self.events.get(index).filter(|s| !s.is_empty()).cloned() else {
            self.messages.push(format!("SV_PlaybackEventFull: event {index} was not precached"));
            return;
        };
        let mut args = EventArgs::default();
        if let Some(o) = p.origin.filter(|&o| !is_null(o)) {
            args.origin = o;
            args.flags |= FEVENT_ORIGIN;
        }
        if let Some(a) = p.angles.filter(|&a| !is_null(a)) {
            args.angles = a;
            args.flags |= FEVENT_ANGLES;
        }
        (args.fparam1, args.fparam2, args.iparam1, args.iparam2, args.bparam1, args.bparam2) =
            (p.fparam1, p.fparam2, p.iparam1, p.iparam2, p.bparam1, p.bparam2);
        let invoker = p.invoker.and_then(|e| self.resolve(e));
        let (pvspoint, invoker_index) = match invoker {
            Some(i) => {
                let r = self.rec(i);
                let (o, v) = (r.origin(), r.view_ofs());
                args.entindex = i as i32;
                args.ducking = i32::from(r.flags().contains(EntFlags::DUCKING));
                if args.flags & FEVENT_ORIGIN == 0 {
                    args.origin = o;
                }
                if args.flags & FEVENT_ANGLES == 0 {
                    args.angles = r.angles();
                }
                ([o[0] + v[0], o[1] + v[1], o[2] + v[2]], i as i32)
            }
            None => (args.origin, -1),
        };
        if flags & fev::GLOBAL == 0 && is_null(pvspoint) {
            self.messages.push(format!("{name}: not a FEV_GLOBAL event missing origin. Ignored."));
            return;
        }
        let maxc = usize::from(self.settings.max_clients);
        let invoker_client = invoker.filter(|&i| (1..=maxc).contains(&i) && self.clients[i - 1].net.state == NetState::Spawned);
        if flags & (fev::NOTHOST | fev::HOSTONLY) != 0 && invoker_client.is_none() {
            flags &= !(fev::NOTHOST | fev::HOSTONLY);
        }
        flags |= fev::SERVER;
        let delay = if p.delay < 0.0 { 0.0 } else { p.delay };
        let mask = if flags & fev::GLOBAL == 0 {
            match self.world.as_ref() {
                Some(w) => w.fat_set(pvspoint, SetKind::Pas, self.settings.novis || maxc == 1).ok(),
                None => None,
            }
        } else {
            None
        };
        let current = self.current_client.map(|c| usize::from(c.0));
        for ci in 0..self.clients.len() {
            if self.clients[ci].net.state != NetState::Spawned || !self.in_use(ci + 1) {
                continue;
            }
            if let Some(i) = invoker {
                let (ga, gb) = (self.rec(i).groupinfo(), self.rec(ci + 1).groupinfo());
                if !(ga == 0 || gb == 0 || ga & gb != 0) {
                    continue;
                }
                if let Some(m) = &mask {
                    if !self.client_sees(ci, m) {
                        continue;
                    }
                }
            }
            let net = &self.clients[ci].net;
            if flags & fev::NOTHOST != 0 && (current == Some(ci) || invoker == Some(ci + 1)) && net.local_weapons {
                continue;
            }
            if flags & fev::HOSTONLY != 0 && invoker != Some(ci + 1) {
                continue;
            }
            if flags & fev::RELIABLE != 0 {
                let mut w = crate::msg::buffer(crate::msg::MAX_MULTICAST);
                if self.write_reliable_event(&mut w, p.index, delay, &args) {
                    crate::msg::append(&mut self.clients[ci].net.reliable, &w);
                }
                continue;
            }
            let q = &mut self.clients[ci].net.events;
            if q.len() != MAX_EVENT_QUEUE {
                q.resize(MAX_EVENT_QUEUE, None);
            }
            let same = (flags & fev::UPDATE != 0 && invoker_index != -1)
                .then(|| q.iter().position(|e| e.is_some_and(|e| e.index == p.index && e.entity_index == invoker_index)))
                .flatten();
            let Some(slot) = same.or_else(|| q.iter().position(Option::is_none)) else { continue };
            q[slot] = Some(EventInfo { index: p.index, fire_time: delay, entity_index: invoker_index, flags, args });
        }
    }

    /// `SV_PlaybackReliableEvent`: index, optional delay, and the arguments against zeros.
    fn write_reliable_event(&mut self, w: &mut BitWriter, index: u16, delay: f32, args: &EventArgs) -> bool {
        let Some(t) = self.tables.as_ref() else { return false };
        w.write_byte(SVC_EVENT_RELIABLE);
        w.write_ubits(u32::from(index), MAX_EVENT_BITS);
        write_delay(w, delay);
        let zero = crate::snapshot::zero(StructId::Event);
        csrs_delta::codec::write_event(w, t, &mut csrs_delta::encoders::NoEncoder, &zero, &args.image()).is_ok() && !w.overflowed()
    }

    /// `SV_EmitEvents`: the client's queue after its packet entities; `numbers` are the frame's entity numbers in
    /// packet order.
    pub(crate) fn emit_events(&mut self, ci: usize, numbers: &[i32], w: &mut BitWriter) {
        let Some(t) = self.tables.as_ref() else { return };
        let q = &mut self.clients[ci].net.events;
        let queued = q.iter().filter(|e| e.is_some()).count();
        if queued == 0 {
            return;
        }
        let ev_count = if queued >= MAX_EVENT_QUEUE / 2 { MAX_EVENT_QUEUE / 2 - 1 } else { queued };
        let zero = crate::snapshot::zero(StructId::Event);
        w.write_byte(SVC_EVENT);
        w.write_ubits(ev_count as u32, 5);
        let mut count = 0usize;
        for slot in q.iter_mut() {
            let Some(mut info) = slot.take() else { continue };
            if count < ev_count {
                // The invoker's place in this packet; its own origin and angles then come from the entity.
                let packet_index = match numbers.iter().position(|&n| n == info.entity_index) {
                    Some(j) => {
                        info.args.ducking = 0;
                        if info.args.flags & FEVENT_ORIGIN == 0 {
                            info.args.origin = [0.0; 3];
                        }
                        if info.args.flags & FEVENT_ANGLES == 0 {
                            info.args.angles = [0.0; 3];
                        }
                        info.args.velocity = [0.0; 3];
                        j
                    }
                    None => {
                        info.args.entindex = info.entity_index;
                        numbers.len()
                    }
                };
                w.write_ubits(u32::from(info.index), MAX_EVENT_BITS);
                // C writes the "no packet index" form only for `packet_index == -1`, which a queued event never has.
                w.write_bit(true);
                w.write_ubits(packet_index as u32, MAX_ENTITY_BITS);
                let image = info.args.image();
                if image == zero {
                    w.write_bit(false);
                } else {
                    w.write_bit(true);
                    let _ = csrs_delta::codec::write_event(w, t, &mut csrs_delta::encoders::NoEncoder, &zero, &image);
                }
                write_delay(w, info.fire_time);
            }
            count += 1;
        }
    }
}

/// The optional delay: a bit, then `delay * 100` as a word.
fn write_delay(w: &mut BitWriter, delay: f32) {
    if delay != 0.0 {
        w.write_bit(true);
        w.write_word((delay * 100.0) as i32);
    } else {
        w.write_bit(false);
    }
}
