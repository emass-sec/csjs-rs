// SPDX-License-Identifier: GPL-3.0-or-later
//! Reads a format v2 stream (`pmove-v2.bin`, `docs/pmove-format.md`) as a sequence of events, each
//! recorded call complete with its state, entities, queries (in execution order) and results. Used
//! by the replay tool; target-independent.

use crate::pmq::{kind, layout as L, Dec, Query, MAGIC};
use crate::record::pm;

/// One entity of an ENTITIES list: the raw `physent_t` bytes and the model's name and type.
#[derive(Debug, Clone, Default)]
pub struct Ent {
    pub raw: Vec<u8>,
    pub model_name: Option<Vec<u8>>,
    pub model_type: i32,
}

/// STATE_BEFORE, split into its parts.
#[derive(Debug, Clone, Default)]
pub struct Before {
    pub head: Vec<u8>,
    pub cmd: Vec<u8>,
    pub nummoveent: i32,
    pub numvisent: i32,
    pub physinfo: Vec<u8>,
    pub movevars: Vec<u8>,
    pub hulls: Vec<u8>,
    pub runfuncs: i32,
}

/// STATE_AFTER: the player state and the touch list.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct After {
    pub head: Vec<u8>,
    pub numtouch: i32,
    pub touches: Vec<u8>,
}

#[derive(Debug, Clone, Default)]
pub struct RecCall {
    pub seq: u32,
    /// 0 `PM_Init`, 1 `PM_Move`.
    pub entry: u8,
    pub server: i32,
    pub time: f32,
    pub player_index: i32,
    pub before: Before,
    /// physents, moveents, visents.
    pub ents: [Vec<Ent>; 3],
    pub game_state: Vec<(String, Vec<u8>)>,
    /// Sorted by ordinal, which is the order the callbacks were entered.
    pub queries: Vec<Query>,
    pub after: After,
    /// The QUERY count CALL_END states.
    pub declared_queries: u32,
}

#[derive(Debug, Clone)]
pub enum Event {
    Info(String),
    Mark(f32, String),
    ClientCommand(i32, f32, String),
    Call(Box<RecCall>),
}

/// Iterates over the events of a stream. Stops at the first malformed chunk (`error` says why).
pub struct Events<'a> {
    rest: &'a [u8],
    cur: Option<RecCall>,
    pub error: Option<String>,
}

pub fn events(stream: &[u8]) -> Events<'_> {
    if stream.len() < 8 || &stream[..8] != MAGIC {
        return Events { rest: &[], cur: None, error: Some("not a format v2 stream (magic)".into()) };
    }
    Events { rest: &stream[8..], cur: None, error: None }
}

fn lossy(b: Option<Option<&[u8]>>) -> String {
    b.flatten().map(|s| String::from_utf8_lossy(s).into_owned()).unwrap_or_default()
}

impl<'a> Events<'a> {
    fn fail(&mut self, m: String) -> Option<Event> {
        self.error = Some(m);
        self.rest = &[];
        None
    }
}

impl<'a> Iterator for Events<'a> {
    type Item = Event;
    fn next(&mut self) -> Option<Event> {
        loop {
            if self.rest.len() < 6 {
                if !self.rest.is_empty() || self.cur.is_some() {
                    return self.fail("stream ends inside a chunk or a call (truncated recording)".into());
                }
                return None;
            }
            let k = u16::from_le_bytes([self.rest[0], self.rest[1]]);
            let n = u32::from_le_bytes(self.rest[2..6].try_into().unwrap()) as usize;
            if self.rest.len() < 6 + n {
                return self.fail(format!("chunk 0x{k:02x} longer than the rest of the stream"));
            }
            let p = &self.rest[6..6 + n];
            self.rest = &self.rest[6 + n..];
            let mut d = Dec(p);
            match k {
                kind::STREAM_INFO => return Some(Event::Info(String::from_utf8_lossy(p).into_owned())),
                kind::MARK => {
                    let t = d.f32().unwrap_or(f32::NAN);
                    return Some(Event::Mark(t, lossy(d.str())));
                }
                kind::CLIENT_COMMAND => {
                    let (e, t) = (d.i32().unwrap_or(-1), d.f32().unwrap_or(f32::NAN));
                    return Some(Event::ClientCommand(e, t, lossy(d.str())));
                }
                kind::CALL_BEGIN => {
                    if self.cur.is_some() {
                        return self.fail("CALL_BEGIN inside a call".into());
                    }
                    let (Some(seq), Some(entry), Some(server), Some(time), Some(player_index)) = (d.u32(), d.u8(), d.i32(), d.f32(), d.i32()) else {
                        return self.fail("short CALL_BEGIN".into());
                    };
                    self.cur = Some(RecCall { seq, entry, server, time, player_index, ..Default::default() });
                }
                kind::STATE_BEFORE => {
                    let Some(c) = self.cur.as_mut() else { return self.fail("STATE_BEFORE outside a call".into()) };
                    let b = (|| {
                        Some(Before {
                            head: d.take(pm::HEAD)?.to_vec(),
                            cmd: d.take(pm::CMD_SIZE)?.to_vec(),
                            nummoveent: d.i32()?,
                            numvisent: d.i32()?,
                            physinfo: d.take(pm::PHYSINFO_SIZE)?.to_vec(),
                            movevars: d.take(pm::MOVEVARS_SIZE)?.to_vec(),
                            hulls: d.take(pm::HULLS_SIZE)?.to_vec(),
                            runfuncs: d.i32()?,
                        })
                    })();
                    let seq = c.seq;
                    match b {
                        Some(b) => c.before = b,
                        None => return self.fail(format!("short STATE_BEFORE in call {seq}")),
                    }
                }
                kind::ENTITIES => {
                    let Some(c) = self.cur.as_mut() else { return self.fail("ENTITIES outside a call".into()) };
                    let (Some(list), Some(count)) = (d.u8(), d.u32()) else { return self.fail("short ENTITIES".into()) };
                    let mut v = Vec::with_capacity(count as usize);
                    for _ in 0..count {
                        let (Some(raw), Some(name), Some(model_type)) = (d.take(L::PHYSENT_SIZE), d.str(), d.i32()) else {
                            return self.fail("short entity".into());
                        };
                        v.push(Ent { raw: raw.to_vec(), model_name: name.map(|s| s.to_vec()), model_type });
                    }
                    if let Some(slot) = c.ents.get_mut(list as usize) {
                        *slot = v;
                    }
                }
                kind::GAME_STATE => {
                    let Some(c) = self.cur.as_mut() else { return self.fail("GAME_STATE outside a call".into()) };
                    let name = lossy(d.str());
                    let len = d.u32().unwrap_or(0) as usize;
                    let bytes = d.take(len).unwrap_or_default().to_vec();
                    c.game_state.push((name, bytes));
                }
                kind::QUERY => {
                    let Some(seq) = self.cur.as_ref().map(|c| c.seq) else { return self.fail("QUERY outside a call".into()) };
                    let Some(q) = Query::decode(p) else { return self.fail(format!("bad QUERY in call {seq}")) };
                    if let Some(c) = self.cur.as_mut() {
                        c.queries.push(q);
                    }
                }
                kind::STATE_AFTER => {
                    let Some(c) = self.cur.as_mut() else { return self.fail("STATE_AFTER outside a call".into()) };
                    let head = d.take(pm::HEAD).unwrap_or_default().to_vec();
                    let numtouch = d.i32().unwrap_or(0);
                    let n = (numtouch.max(0) as usize).min(L::MAX_TOUCH);
                    let touches = d.take(n * L::PMTRACE_SIZE).unwrap_or_default().to_vec();
                    c.after = After { head, numtouch, touches };
                }
                kind::CALL_END => {
                    let Some(mut c) = self.cur.take() else { return self.fail("CALL_END outside a call".into()) };
                    let (_, declared) = (d.u32(), d.u32().unwrap_or(0));
                    c.declared_queries = declared;
                    c.queries.sort_by_key(|q| q.ordinal);
                    return Some(Event::Call(Box::new(c)));
                }
                _ => {} // unknown kinds are skipped by design
            }
        }
    }
}
