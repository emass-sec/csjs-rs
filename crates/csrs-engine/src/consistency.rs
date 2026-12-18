// SPDX-License-Identifier: GPL-3.0-or-later
//! File consistency (`sv_custom.c`): the game names files every client must prove unmodified, the engine marks the
//! matching resources, sends their indices after the resource list, and checks the client's answer.
//!
//! | step | C | here |
//! |---|---|---|
//! | the game lists a file | `pfnForceUnmodified` (`sv_game.c:4467-4503`) | [`Engine::force_unmodified`] |
//! | the engine marks resources | `SV_TransferConsistencyInfo` (`sv_custom.c:191-241`), after `SV_CreateResourceList` | [`Engine::transfer_consistency_info`] |
//! | the list goes out | `SV_SendConsistencyList` (`:243-280`), the tail of `svc_resourcelist` | [`Engine::consistency_checks`] |
//! | the client answers | `SV_ParseConsistencyResponse` (`:82-189`) | [`Engine::consistency_response`] |
//!
//! What a client must prove depends on the check type: an exact file sends the first four bytes of its MD5; a model
//! with a box sends its studio bounds, which must lie inside the box the game gave (sent to the client in the
//! resource's reserved bytes: the type, then mins and maxs as little-endian floats). A same-bounds model sends the
//! box of the engine's own copy instead (`Mod_GetStudioBounds`, ported as [`csrs_world::studio::studio_bounds`] and
//! checked bit for bit against the unmodified client's answers for 52 models); the client's box must equal it.

use csrs_game::{ClientId, EntityStore, ForceType, Game, Vec3};
use csrs_msg::clc::Reply;
use csrs_msg::svc::Check;

use crate::{signon, Cx, Engine, State};

/// `consistency_t`: one file the game forces.
#[derive(Clone, Debug, PartialEq)]
pub struct Consistency {
    pub filename: String,
    pub kind: ForceType,
    pub mins: Vec3,
    pub maxs: Vec3,
}

/// `MAX_MODELS`: the list's size in C.
const MAX_CONSISTENCY: usize = signon::MAX_MODELS as usize;

impl<S: EntityStore> Engine<S> {
    /// `pfnForceUnmodified`: while loading, a new name is appended (an exact repeat is ignored; names compare with
    /// case, as `Q_strcmp` does here, while matching resources ignores case). Afterwards only an unlisted name is
    /// reported.
    pub(crate) fn force_unmodified(&mut self, kind: ForceType, mins: Option<Vec3>, maxs: Option<Vec3>, filename: &str) {
        if filename.is_empty() {
            return;
        }
        if self.state != State::Loading {
            if !self.consistency_list.iter().any(|c| c.filename == filename) {
                self.messages.push(format!("Failed to enforce consistency for {filename}: was not precached"));
            }
            return;
        }
        if self.consistency_list.iter().any(|c| c.filename == filename) {
            return;
        }
        if self.consistency_list.len() >= MAX_CONSISTENCY {
            self.messages.push(format!("MAX_MODELS limit exceeded ({MAX_CONSISTENCY})"));
            return;
        }
        self.consistency_list.push(Consistency { filename: filename.to_owned(), kind, mins: mins.unwrap_or_default(), maxs: maxs.unwrap_or_default() });
    }

    /// `SV_TransferConsistencyInfo`: each resource named in the list is marked checked and hashed (a sound's path
    /// gains `sound/`); a model with a box records it in its reserved bytes, which then travel with the resource
    /// list. Counts the checked resources.
    pub(crate) fn transfer_consistency_info(&mut self) -> Result<(), crate::LoadError> {
        let n = self.resource_list.len();
        self.resource_checked = vec![false; n];
        self.resource_md5 = vec![[0; 16]; n];
        let mut total = 0;
        for i in 0..n {
            let name = String::from_utf8_lossy(&self.resource_list[i].name.bytes).into_owned();
            let Some(pc) = self.consistency_list.iter().find(|c| c.filename.eq_ignore_ascii_case(&name)).cloned() else { continue };
            self.resource_checked[i] = true;
            let kind = self.resource_list[i].kind;
            let path = if kind == signon::T_SOUND { format!("sound/{name}") } else { name.clone() };
            // `MD5_HashFile` leaves the hash zeroed for a missing file.
            if let Some(bytes) = self.resources.load(&path) {
                self.resource_md5[i] = csrs_msg::md5::md5(&bytes);
            }
            if kind == signon::T_MODEL {
                let bounds = match pc.kind {
                    ForceType::ExactFile | ForceType::ModelSpecifyBoundsIfAvail => None,
                    ForceType::ModelSameBounds => match self.studio_bounds_of(&path) {
                        Some(b) => Some(b),
                        None => return Err(crate::LoadError::Consistency(format!("couldn't get bounds for {path}"))),
                    },
                    ForceType::ModelSpecifyBounds => Some((pc.mins, pc.maxs)),
                };
                if let Some((mins, maxs)) = bounds {
                    let mut r = [0u8; 32];
                    r[0] = pc.kind as u8;
                    for k in 0..3 {
                        r[1 + 4 * k..5 + 4 * k].copy_from_slice(&mins[k].to_le_bytes());
                        r[13 + 4 * k..17 + 4 * k].copy_from_slice(&maxs[k].to_le_bytes());
                    }
                    self.resource_list[i].reserved = Some(r);
                }
            }
            total += 1;
        }
        self.num_consistency = total;
        Ok(())
    }

    /// `Mod_GetStudioBounds` (`mod_studio.c:914-937`): only a name containing `models` and `.mdl` (with case, as
    /// `Q_strstr` compares), a file that loads, and a studio header; then every sequence's box.
    fn studio_bounds_of(&self, path: &str) -> Option<(Vec3, Vec3)> {
        if !path.contains("models") || !path.contains(".mdl") {
            return None;
        }
        csrs_world::studio::studio_bounds(&self.resources.load(path)?)
    }

    /// `SV_SendConsistencyList`: `None` (a single 0 bit) for a single-player server, with `mp_consistency` 0 or
    /// nothing to check; otherwise each checked resource's index, as the distance from the previous one when it is
    /// under 32. The client is then expected to answer.
    pub(crate) fn consistency_checks(&mut self, c: ClientId) -> Option<Vec<Check>> {
        let ci = usize::from(c.0);
        let on = self.settings.max_clients > 1 && self.cvars.float("mp_consistency") != 0.0 && self.num_consistency > 0;
        if let Some(cl) = self.clients.get_mut(ci) {
            cl.net.force_unmodified = on;
        }
        if !on {
            return None;
        }
        let mut out = Vec::new();
        let mut last = 0;
        for (i, _) in self.resource_checked.iter().enumerate().filter(|(_, c)| **c) {
            let delta = i - last;
            out.push(if delta > 31 { Check::Absolute(i as u32) } else { Check::Delta(delta as u32) });
            last = i;
        }
        Some(out)
    }

    /// `SV_ParseConsistencyResponse`: every answer is checked; a short answer drops the client ("sent bad file
    /// data"), and a differing file asks the game (`InconsistentFile`) whether to drop it. `Err` carries the reason
    /// the client is dropped. The reader stops at the first index that is not a checked resource (`unplaced`), as
    /// the C loop does.
    pub fn consistency_response<G>(&mut self, game: &mut G, c: ClientId, replies: &[Reply]) -> Result<(), String>
    where
        G: for<'a> Game<Cx<'a, S>>,
    {
        let mut bad = None;
        let mut count = 0;
        for r in replies {
            let i = match *r {
                Reply::Hash { index, .. } | Reply::Bounds { index, .. } => index as usize,
            };
            // `idx >= sv.num_resources` or not `RES_CHECKFILE` ends the answer (`sv_custom.c:99-106`); an answer
            // for another map's list lands here and is then short, so the client is dropped.
            if !self.resource_checked.get(i).copied().unwrap_or(false) {
                break;
            }
            match *r {
                Reply::Hash { value, .. } => {
                    // Only the first four bytes, as a little-endian word (`LittleLongSW` is a no-op on the engine's targets).
                    if self.resource_md5.get(i).map_or(true, |h| value.to_le_bytes() != h[..4]) {
                        bad = Some(i);
                    }
                }
                Reply::Bounds { bounds, .. } => {
                    let Some(res) = self.resource_list.get(i).and_then(|r| r.reserved) else { break };
                    let f = |b: &[u8], k: usize| f32::from_le_bytes([b[4 * k], b[4 * k + 1], b[4 * k + 2], b[4 * k + 3]]);
                    let (cmins, cmaxs) = (&bounds[..12], &bounds[12..]);
                    let (mins, maxs) = (&res[1..13], &res[13..25]);
                    match res[0] {
                        1 => {
                            if (0..3).any(|k| f(cmins, k) != f(mins, k) || f(cmaxs, k) != f(maxs, k)) {
                                bad = Some(i);
                            }
                        }
                        2 => {
                            if (0..3).any(|k| f(cmins, k) < f(mins, k) || f(cmaxs, k) > f(maxs, k)) {
                                bad = Some(i);
                            }
                        }
                        // An unknown type ends the answer (`invalid_type`).
                        _ => break,
                    }
                }
            }
            count += 1;
        }
        let ci = usize::from(c.0);
        if count != self.num_consistency {
            return Err("sent bad file data".into());
        }
        if let Some(i) = bad {
            let name = String::from_utf8_lossy(&self.resource_list[i].name.bytes).into_owned();
            let verdict = game.inconsistent_file(&mut Cx::new(self), c, &name);
            if let Some(msg) = verdict {
                if !msg.is_empty() {
                    // `SV_ClientPrintf`: a reliable `svc_print` to that client, ahead of the disconnect.
                    if let (Some(t), Some(cl)) = (self.tables.as_ref(), self.clients.get_mut(ci)) {
                        csrs_msg::svc::write(&mut cl.net.reliable, t, &csrs_msg::svc::Svc::Print(csrs_msg::Text::new(msg.as_bytes())));
                    }
                }
                return Err(format!("inconsistent file {name}"));
            }
            return Ok(());
        }
        if let Some(cl) = self.clients.get_mut(ci) {
            cl.net.force_unmodified = false;
        }
        Ok(())
    }

    /// The resource list as a client-message reader needs it: which resources are checked and which carry reserved
    /// bytes decide how a `clc_fileconsistency` answer is laid out.
    pub fn resource_list_for_reader(&self) -> csrs_msg::svc::ResourceList {
        let checks = self.resource_checked.iter().enumerate().filter(|(_, c)| **c).map(|(i, _)| Check::Absolute(i as u32)).collect();
        csrs_msg::svc::ResourceList { resources: self.resource_list.clone(), consistency: Some(checks) }
    }

    /// Whether a client's consistency answer is still due (`FCL_FORCE_UNMODIFIED`).
    pub fn awaiting_consistency(&self, c: ClientId) -> bool {
        self.clients.get(usize::from(c.0)).is_some_and(|k| k.net.force_unmodified)
    }

    /// The checked resources' count (`sv.num_consistency`).
    pub fn num_consistency(&self) -> usize {
        self.num_consistency
    }

    /// The files the game forced, in order.
    pub fn consistency_list(&self) -> &[Consistency] {
        &self.consistency_list
    }
}
