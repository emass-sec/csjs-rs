// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine table (`enginefuncs_t`, 159 slots in the census order of `csrs_abi::names::ENGINE_FUNCS`): one
//! trampoline per slot the map load and the frames before a join use, and a reporting stub for every other slot,
//! so a call the adapter does not implement is counted and logged instead of jumping through a null pointer.
//!
//! Every trampoline follows the same shape: count the call, log it if the reference log does (`eng.<name>`, with
//! everything it causes nested one level deeper), check the pointers it was given by address (rule 2), reach the
//! engine only through [`active::with_cx`] for the length of one service call (rule 4), and run its **whole body**
//! inside [`guard`], which refuses every call once a panic poisoned the adapter and turns a panic into poison
//! (rule 5, review M2).
//! The C behaviour each one mirrors is cited at the function (Xash3D, `engine/server/sv_game.c` unless named).
//!
//! What a slot does differently from C is reported, never hidden: [`report::partial`] for a slot that does only part
//! of C's work, [`report::bad_arg`] for an argument C would have failed
//! on, [`report::unsupported`] for a stub. A stub **stops the process** by default (review M1, [`OnUnsupported`]).

use core::ffi::{c_char, c_int, c_long, c_uint, c_ushort, c_void, CStr};
use core::panic::AssertUnwindSafe;
use core::ptr;
use std::sync::LazyLock;

use csrs_abi::names::ENGINE_FUNCS;
use csrs_abi::tables::EngineFuncs;
use csrs_abi::types::{Cvar, Edict, EntVars, TraceResult as CTrace};
use csrs_game::{ClientId, Dest, EntityId, EventParams, ForceType, MsgArg, MsgSize, StrId, UserMsgId, Vec3};

use crate::active::{self, with_cx};
use crate::adapter::{self, CBox, CText, CvarLink, InfoBuf, MsgBuild, OnUnsupported};
use crate::legacy::free_private;
use crate::library::c_str_lossy;
use crate::region;
use crate::report::{self, SLOTS};
use csrs_game::Record;

// ---- the call wrappers ----

/// `eng.<name>` for each slot, as the reference call log names it.
static LOG_NAMES: LazyLock<Vec<String>> = LazyLock::new(|| ENGINE_FUNCS.iter().map(|n| format!("eng.{}", n.trim_start_matches("pfn"))).collect());

fn panic_text(p: &(dyn core::any::Any + Send)) -> String {
    p.downcast_ref::<&str>().map(|s| (*s).to_owned()).or_else(|| p.downcast_ref::<String>().cloned()).unwrap_or_else(|| "non-text panic".into())
}

/// Every entry from C into Rust runs inside this (rule 5, review M2): refused, returning `fail`, once the adapter is
/// poisoned; a panic in `f` is caught, poisons the adapter and returns `fail`. No unwind ever crosses into C; the
/// first Rust frame that called into C re-raises the panic once C has returned ([`report::reraise_if_poisoned`]).
pub(crate) fn guard<R>(who: &str, fail: R, f: impl FnOnce() -> R) -> R {
    if report::is_poisoned() {
        report::refused_poisoned(who);
        return fail;
    }
    match std::panic::catch_unwind(AssertUnwindSafe(f)) {
        Ok(r) => r,
        Err(p) => {
            if !report::is_poisoned() {
                report::panicked(who, panic_text(&*p));
            }
            report::poison(p);
            fail
        }
    }
}

/// A slot the reference log records: counted, logged, and what it causes nested one level deeper; all of it inside
/// the guard.
fn typed<R>(slot: usize, ent: Option<(u16, u32)>, arg: Option<String>, fail: R, f: impl FnOnce() -> R) -> R {
    guard(&LOG_NAMES[slot], fail, || {
        report::call(slot);
        let at = report::enter(&LOG_NAMES[slot], ent, arg.as_deref());
        report::top_time(at);
        report::testkit::fire(slot);
        let r = f();
        report::exit();
        r
    })
}

/// [`typed`], with what the call answered recorded in the log (`show`), as the reference log records it.
fn typed_r<R>(slot: usize, ent: Option<(u16, u32)>, arg: Option<String>, fail: R, show: impl FnOnce(&R) -> String, f: impl FnOnce() -> R) -> R {
    guard(&LOG_NAMES[slot], fail, || {
        report::call(slot);
        let at = report::enter(&LOG_NAMES[slot], ent, arg.as_deref());
        report::top_time(at);
        report::testkit::fire(slot);
        let r = f();
        report::exit();
        if at.is_some() {
            report::set_result(at, show(&r));
        }
        r
    })
}

/// The log entry of the trampoline in progress, for its facts.
fn open() -> Option<usize> {
    report::open_entry()
}

/// A number as the comparison with the reference log writes it (Rust's shortest form of the `f32`).
fn num(v: f32) -> String {
    format!("{v}")
}

/// A C string the game got back, for the log.
fn shown(p: *const c_char) -> String {
    // SAFETY: a string this adapter returned: ours, NUL-terminated and alive until the next call.
    if p.is_null() { "null".into() } else { unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned() }
}

/// A slot the reference log only counts (the index conversions, `IsCareerMatch`, the message writes).
fn counted<R>(slot: usize, fail: R, f: impl FnOnce() -> R) -> R {
    guard(&LOG_NAMES[slot], fail, || {
        report::call(slot);
        report::testkit::fire(slot);
        f()
    })
}

// ---- argument helpers (rule 2: check, then read) ----

/// A C string argument as text; `None` for null. Text that is not UTF-8 is read lossily and reported.
///
/// # Safety
/// `p` must be null or point at a NUL-terminated string.
unsafe fn text(slot: usize, p: *const c_char) -> Option<String> {
    if p.is_null() {
        return None;
    }
    // SAFETY: by the caller.
    let c = unsafe { CStr::from_ptr(p) };
    Some(match c.to_str() {
        Ok(s) => s.to_owned(),
        Err(_) => {
            report::bad_arg(slot, "text that is not UTF-8, read lossily");
            c.to_string_lossy().into_owned()
        }
    })
}

/// A `vec3_t` argument; `None` for null.
///
/// # Safety
/// `p` must be null or point at three floats.
unsafe fn vec3(p: *const f32) -> Option<Vec3> {
    // SAFETY: by the caller; unaligned in case the game passes a packed field.
    (!p.is_null()).then(|| unsafe { p.cast::<Vec3>().read_unaligned() })
}

/// The log tag of an edict pointer: index and serial, if it is a record of the block.
fn tag(p: *const Edict) -> Option<(u16, u32)> {
    let r = region::current();
    let i = r.index_of(p)?;
    Some((i as u16, r.serial(i)?))
}

/// The handle of an edict pointer that names a slot in use; `None` (reported) otherwise. C mostly returns quietly
/// for an invalid edict (`SV_IsValidEdict` checks at the top of each service), so this is a bad argument only when
/// the pointer is not a record at all.
fn entity(slot: usize, p: *const Edict) -> Option<EntityId> {
    let r = region::current();
    match r.index_of(p) {
        Some(i) if r.is_valid(i) => r.id_of(p),
        Some(_) => None,
        None => {
            report::bad_arg(slot, "an edict pointer that is not a record of the engine's block");
            None
        }
    }
}

/// `MAX_CLIENTS` as the adapter was told at `init`.
fn max_clients() -> usize {
    adapter::with(|a| a.max_clients).unwrap_or(0)
}

// ---- 0..=5: precache, models, size ----

/// `pfnPrecacheModel` (`sv_game.c`, `SV_ModelIndex` with precache).
unsafe extern "C" fn PrecacheModel(s: *const c_char) -> c_int {
    // SAFETY: a C string from the game.
    let name = unsafe { text(0, s) };
    typed_r(0, None, name.clone(), 0, |r| r.to_string(), || {
        let Some(name) = name.as_deref() else {
            report::bad_arg(0, "null model name");
            return 0;
        };
        with_cx(0, 0, |cx| match cx.precache_model(name) {
            Ok(i) => c_int::from(i.0),
            Err(e) => {
                report::bad_arg(0, &format!("refused: {e}"));
                0
            }
        })
    })
}

/// `SV_SoundIndex`.
unsafe extern "C" fn PrecacheSound(s: *const c_char) -> c_int {
    // SAFETY: a C string from the game.
    let name = unsafe { text(1, s) };
    typed_r(1, None, name.clone(), 0, |r| r.to_string(), || {
        let Some(name) = name.as_deref() else {
            report::bad_arg(1, "null sound name");
            return 0;
        };
        with_cx(1, 0, |cx| match cx.precache_sound(name) {
            Ok(i) => c_int::from(i.0),
            Err(e) => {
                report::bad_arg(1, &format!("refused: {e}"));
                0
            }
        })
    })
}

/// `pfnSetModel` → `SV_SetModel`: nothing for an invalid edict; the relink runs the game's `SetAbsBox` nested.
unsafe extern "C" fn SetModel(e: *mut Edict, m: *const c_char) {
    // SAFETY: a C string from the game.
    let name = unsafe { text(2, m) };
    typed(2, tag(e), name.clone(), (), || {
        let (Some(id), Some(name)) = (entity(2, e), name) else { return };
        with_cx(2, (), |cx| {
            if let Err(err) = cx.set_model(id, &name) {
                report::bad_arg(2, &format!("{name}: {err}"));
            }
            if report::logging() {
                report::state_facts(open(), "r.", &*cx, id, &["mi", "mins", "maxs", "absmin", "absmax"]);
            }
        });
    })
}

/// `pfnSetSize`: nothing for an invalid edict, then `SV_SetMinMaxSize` and the relink.
unsafe extern "C" fn SetSize(e: *mut Edict, rgflMin: *const f32, rgflMax: *const f32) {
    // SAFETY: vectors from the game.
    let (mins, maxs) = unsafe { (vec3(rgflMin), vec3(rgflMax)) };
    typed(5, tag(e), None, (), || {
        let (Some(id), Some(mins), Some(maxs)) = (entity(5, e), mins, maxs) else { return };
        if report::logging() {
            report::fact("a.mins", report::vec3(mins));
            report::fact("a.maxs", report::vec3(maxs));
        }
        with_cx(5, (), |cx| {
            cx.set_size(id, mins, maxs);
            if report::logging() {
                report::state_facts(open(), "r.", &*cx, id, &["size", "absmin", "absmax"]);
            }
        });
    })
}

// ---- 19, 20: angle vectors ----

/// The engine's `AngleVectors` (`public/xash3d_mathlib.h:373-401`), which is not ReGameDLL's: `SinCos` (`:329-333`)
/// takes the float of `DEG2RAD` (a double), and its `sin` and `cos` of a float are `sinf` and `cosf`, because the header
/// includes `<tgmath.h>` (`:21`; S4 task 9 found it). glibc 2.36's `sinf`/`cosf` are `csrs-math`'s, bit for bit (D16).
/// The products are float, in C's order.
pub fn engine_angle_vectors(a: Vec3) -> (Vec3, Vec3, Vec3) {
    let sin_cos = |deg: f32| {
        let r = (f64::from(deg) * (core::f64::consts::PI / 180.0)) as f32;
        (csrs_math::sinf(r), csrs_math::cosf(r))
    };
    let (sy, cy) = sin_cos(a[1]);
    let (sp, cp) = sin_cos(a[0]);
    let (sr, cr) = sin_cos(a[2]);
    let forward = [cp * cy, cp * sy, -sp];
    #[allow(clippy::neg_multiply)]
    let right = [-1.0 * sr * sp * cy + -1.0 * cr * -sy, -1.0 * sr * sp * sy + -1.0 * cr * cy, -1.0 * sr * cp];
    let up = [cr * sp * cy + -sr * -sy, cr * sp * sy + -sr * cy, cr * cp];
    (forward, right, up)
}

/// `pfnMakeVectors`: `AngleVectors` into `globals->v_forward`, `v_right`, `v_up`.
unsafe extern "C" fn MakeVectors(rgflVector: *const f32) {
    // SAFETY: a vector from the game.
    let a = unsafe { vec3(rgflVector) };
    typed(19, None, None, (), || {
        let Some(a) = a else {
            report::bad_arg(19, "null angles");
            return;
        };
        let (f, r, u) = engine_angle_vectors(a);
        if report::logging() {
            report::fact("a.ang", report::vec3(a));
            report::fact("r.f", report::vec3(f));
            report::fact("r.r", report::vec3(r));
            report::fact("r.u", report::vec3(u));
        }
        let Some(g) = adapter::with(|ad| ad.globals()) else { return };
        // SAFETY: the adapter's own `globalvars_t`, from its raw allocation; no Rust reference to it is live.
        unsafe {
            (*g).v_forward = f;
            (*g).v_right = r;
            (*g).v_up = u;
        }
    })
}

/// `AngleVectors` itself, into the game's arrays (each may be null).
unsafe extern "C" fn AngleVectors(rgflVector: *const f32, forward: *mut f32, right: *mut f32, up: *mut f32) {
    // SAFETY: a vector from the game.
    let a = unsafe { vec3(rgflVector) };
    typed(20, None, None, (), || {
        let Some(a) = a else { return };
        let (f, r, u) = engine_angle_vectors(a);
        for (dst, v) in [(forward, f), (right, r), (up, u)] {
            if !dst.is_null() {
                // SAFETY: the game's three floats.
                unsafe { dst.cast::<Vec3>().write_unaligned(v) };
            }
        }
    })
}

// ---- 21..=23: entities ----

/// `pfnCreateEntity` → `SV_AllocEdict`.
unsafe extern "C" fn CreateEntity() -> *mut Edict {
    typed(21, None, None, ptr::null_mut(), || {
        let r = match with_cx(21, None, |cx| cx.create().ok()) {
            Some(id) => region::current().ptr(usize::from(id.index())),
            None => ptr::null_mut(),
        };
        // The new edict as `index.serial`, as the C log records it (S4 task 9).
        if report::logging() {
            report::fact("r.r", tag(r).map_or("null".into(), |(i, s)| format!("{i}.{s}")));
        }
        r
    })
}

/// `pfnRemoveEntity`: nothing for an invalid edict; the world and clients are refused (`sv_game.c:1774-1789`);
/// otherwise `SV_FreeEdict`, which runs the game's `OnFreeEntPrivateData` nested.
unsafe extern "C" fn RemoveEntity(e: *mut Edict) {
    typed(22, tag(e), None, (), || {
        let Some(id) = entity(22, e) else { return };
        with_cx(22, (), |cx| {
            if let Err(err) = cx.remove(id) {
                report::note(format!("RemoveEntity: {err}"));
            }
        });
    })
}

/// The class step `SV_AllocPrivateData` shares with the map load (`sv_game.c:1076-1120`): `classname` and the back
/// pointer set, the class function looked up by name (its bytes, losslessly) and called with the record's
/// `entvars_t`, while the context stays lent (constructors may call the engine) and no reference to it is held.
pub(crate) fn run_class(i: usize, classname: &[u8]) -> bool {
    let Some(f) = adapter::with(|a| a.class(classname)).flatten() else { return false };
    let p = region::current().ptr(i);
    if p.is_null() {
        return false;
    }
    // SAFETY: the game's class function, on a record of the block, derived from its raw base (rule 1).
    unsafe { f(ptr::addr_of_mut!((*p).v)) };
    true
}

/// `pfnCreateNamedEntity` → `SV_CreateNamedEntity(NULL, className)`: a new edict with the class; an unknown class
/// frees it again and returns null (no `custom` fallback here, `customentity` is null).
unsafe extern "C" fn CreateNamedEntity(className: c_int) -> *mut Edict {
    let class = StrId::from_bits(className as u32);
    guard(&LOG_NAMES[23], ptr::null_mut(), || {
        report::call(23);
        // The class name for the log, before the call is entered.
        let name = active::try_cx(|cx| cx.string(class).into_owned());
        let at = report::enter(&LOG_NAMES[23], None, name.as_deref());
        let made = with_cx(23, None, |cx| {
            let id = cx.create().ok()?;
            cx.ent_mut(id)?.set_classname(class);
            Some((id, cx.string_bytes(class).into_owned()))
        });
        let r = match made {
            None => ptr::null_mut(),
            Some((id, name)) => {
                let i = usize::from(id.index());
                if run_class(i, &name) {
                    region::current().ptr(i)
                } else {
                    report::note(format!("CreateNamedEntity: no spawn function for \"{}\"", String::from_utf8_lossy(&name)));
                    with_cx(23, (), |cx| {
                        let _ = cx.remove(id);
                    });
                    ptr::null_mut()
                }
            }
        };
        report::exit();
        report::set_result(at, tag(r).map_or("null".into(), |(i, s)| format!("{i}.{s}")));
        r
    })
}

// ---- 28: origin ----

/// `pfnSetOrigin`: nothing for an invalid edict, then the origin and the relink.
unsafe extern "C" fn SetOrigin(e: *mut Edict, rgflOrigin: *const f32) {
    // SAFETY: a vector from the game.
    let org = unsafe { vec3(rgflOrigin) };
    typed(28, tag(e), None, (), || {
        let (Some(id), Some(org)) = (entity(28, e), org) else { return };
        if report::logging() {
            report::fact("a.org", report::vec3(org));
        }
        with_cx(28, (), |cx| {
            cx.set_origin(id, org);
            if report::logging() {
                report::state_facts(open(), "r.", &*cx, id, &["absmin", "absmax"]);
            }
        });
    })
}

// ---- 39, 40: the command buffer ----

/// `pfnServerCommand` (`sv_game.c:2321-2326`): `SV_IsValidCmd`, then `Cbuf_AddText` into the engine's command buffer
/// (S4 task 9). The text is also kept for the tests ([`crate::CGame::server_commands`]).
unsafe extern "C" fn ServerCommand(s: *const c_char) {
    // SAFETY: a C string from the game.
    let t = unsafe { text(39, s) };
    typed(39, None, t.clone(), (), || {
        let Some(t) = t else {
            report::bad_arg(39, "null command text");
            return;
        };
        adapter::with(|a| a.server_commands.push(t.clone()));
        with_cx(39, (), |cx| cx.server_command(&t));
    })
}

/// `pfnServerExecute` (`Cbuf_Execute`, `sv_game.c:2334-2337`): the buffer run now, inside this call. The game's own
/// commands and a `kick`'s `ClientDisconnect` come back nested through the legacy hooks ([`crate::legacy`]).
unsafe extern "C" fn ServerExecute() {
    typed(40, None, None, (), || {
        with_cx(40, (), |cx| {
            cx.server_execute();
            // A cvar the buffer set is the game's own variable in C: in step before the game reads it again.
            crate::game::sync_cvars(&*cx);
        })
    })
}

// ---- 43, 44: light styles, decals ----

/// `pfnLightStyle`: a style outside `0..MAX_LIGHTSTYLES` is a `Host_Error` in C.
unsafe extern "C" fn LightStyle(style: c_int, val: *const c_char) {
    // SAFETY: a C string from the game.
    let v = unsafe { text(43, val) };
    typed(43, None, Some(format!("{style} {}", v.as_deref().unwrap_or(""))), (), || {
        let Ok(style) = u8::try_from(style) else {
            report::bad_arg(43, "light style out of range");
            return;
        };
        if usize::from(style) >= 64 {
            report::bad_arg(43, "light style out of range");
            return;
        }
        with_cx(43, (), |cx| cx.light_style(style, v.as_deref().unwrap_or("")));
    })
}

/// `pfnDecalIndex`: the position in the engine's decal list, or -1.
unsafe extern "C" fn DecalIndex(m: *const c_char) -> c_int {
    // SAFETY: a C string from the game.
    let name = unsafe { text(44, m) };
    typed_r(44, None, name.clone(), -1, |r| r.to_string(), || {
        let Some(name) = name else { return -1 };
        active::with_query!(44, -1, |cx| cx.decal_index(&name).map_or(-1, c_int::from))
    })
}

/// `pfnPointContents` (the table holds `SV_PointContents`, `sv_world.c:797-804`): the contents at a point, the
/// world's and its water brushes', currents folded into water. A null vector is `CONTENTS_NONE` (0), as C's
/// `SV_TruePointContents` (`:775-789`) answers it. The game asks where its C4 and grenades are (water).
unsafe extern "C" fn PointContents(rgflVector: *const f32) -> c_int {
    // SAFETY: a vector from the game.
    let p = unsafe { vec3(rgflVector) };
    typed_r(45, None, p.map(report::vec3), 0, |r| r.to_string(), || {
        let Some(p) = p else { return 0 };
        active::with_query!(45, 0, |cx| cx.point_contents(p))
    })
}

// ---- 46..=55: messages ----

/// `pfnMessageBegin`: the message is collected and handed to the engine whole at `MessageEnd`.
unsafe extern "C" fn MessageBegin(msg_dest: c_int, msg_type: c_int, pOrigin: *const f32, ed: *mut Edict) {
    // SAFETY: a vector from the game.
    let origin = unsafe { vec3(pOrigin) };
    typed(46, tag(ed), Some(format!("{msg_dest} {msg_type}")), (), || {
        if report::logging() {
            report::fact("a.org", origin.map_or_else(|| "null".into(), report::vec3));
            // The spy writes the edict's index, -1 for none (`NUM_FOR_EDICT` of a valid edict).
            let r = region::current();
            report::fact("a.target", if ed.is_null() { "-1".into() } else { r.index_of(ed).map_or_else(|| "-1".into(), |i| i.to_string()) });
        }
        let open = adapter::with(|a| a.msg.replace(MsgBuild { dest: msg_dest, msg_type, origin, ed, args: Vec::new() }).is_some());
        if open == Some(true) {
            report::bad_arg(46, "a message begun while another was open (Host_Error in C); the open one is dropped");
        }
    })
}

/// The destination of a finished message: `MSG_*` (`common/const.h`) and, for one client, the edict.
fn destination(m: &MsgBuild) -> Option<Dest> {
    let client = || {
        let i = region::current().index_of(m.ed)?;
        (1..=max_clients()).contains(&i).then(|| ClientId((i - 1) as u8))
    };
    let origin = m.origin.unwrap_or([0.0; 3]);
    Some(match m.dest {
        0 => Dest::Broadcast,
        1 => Dest::One(client()?),
        2 => Dest::All,
        3 => Dest::Init,
        4 => Dest::Pvs { origin, reliable: false },
        5 => Dest::Pas { origin, reliable: false },
        6 => Dest::Pvs { origin, reliable: true },
        7 => Dest::Pas { origin, reliable: true },
        8 => Dest::OneUnreliable(client()?),
        _ => return None,
    })
}

/// `pfnMessageEnd`: the engine encodes, checks the size and routes it (`csrs_game::Context::message`).
unsafe extern "C" fn MessageEnd() {
    let args = adapter::with(|a| a.msg.as_ref().map(|m| message_args(&m.args))).flatten();
    typed(47, None, args, (), || {
        let Some(m) = adapter::with(|a| a.msg.take()).flatten() else {
            report::bad_arg(47, "MessageEnd without MessageBegin");
            return;
        };
        let Ok(id) = u8::try_from(m.msg_type) else {
            report::bad_arg(47, "message type out of range");
            return;
        };
        let Some(dest) = destination(&m) else {
            if m.dest == 9 {
                report::partial(47, "MSG_SPEC messages are dropped (no spectator datagram)");
            } else {
                report::bad_arg(47, "a destination without its client, or an unknown MSG_ value");
            }
            return;
        };
        with_cx(47, (), |cx| cx.message(dest, UserMsgId(id), &m.args));
    })
}

/// A message's arguments as the reference log lists them: `kind:value`, space-separated.
fn message_args(args: &[MsgArg]) -> String {
    let one = |a: &MsgArg| match a {
        MsgArg::Byte(v) => format!("byte:{v}"),
        MsgArg::Char(v) => format!("char:{v}"),
        MsgArg::Short(v) => format!("short:{v}"),
        MsgArg::Long(v) => format!("long:{v}"),
        MsgArg::Angle(v) => format!("angle:{}", num(*v)),
        MsgArg::Coord(v) => format!("coord:{}", num(*v)),
        MsgArg::String(b) => format!("string:{}", String::from_utf8_lossy(b)),
        MsgArg::Entity(v) => format!("entity:{v}"),
    };
    args.iter().map(one).collect::<Vec<_>>().join(" ")
}

/// Appends one argument to the open message.
fn write(slot: usize, arg: MsgArg) {
    counted(slot, (), || {
        if adapter::with(|a| a.msg.as_mut().map(|m| m.args.push(arg)).is_some()) != Some(true) {
            report::bad_arg(slot, "a write with no message open");
        }
    })
}

unsafe extern "C" fn WriteByte(v: c_int) {
    write(48, MsgArg::Byte(v));
}
unsafe extern "C" fn WriteChar(v: c_int) {
    write(49, MsgArg::Char(v));
}
unsafe extern "C" fn WriteShort(v: c_int) {
    write(50, MsgArg::Short(v));
}
unsafe extern "C" fn WriteLong(v: c_int) {
    write(51, MsgArg::Long(v));
}
unsafe extern "C" fn WriteAngle(v: f32) {
    write(52, MsgArg::Angle(v));
}
unsafe extern "C" fn WriteCoord(v: f32) {
    write(53, MsgArg::Coord(v));
}
/// The bytes up to the NUL (null writes an empty string, as `MSG_WriteString` does).
unsafe extern "C" fn WriteString(s: *const c_char) {
    // SAFETY: a C string from the game.
    let bytes = if s.is_null() { Vec::new() } else { unsafe { CStr::from_ptr(s) }.to_bytes().to_vec() };
    write(54, MsgArg::String(bytes));
}
/// A number outside `u16` cannot name an entity of the map; the engine refuses the message, as C's `Host_Error`.
unsafe extern "C" fn WriteEntity(v: c_int) {
    write(55, MsgArg::Entity(u16::try_from(v).unwrap_or(u16::MAX)));
}

// ---- 56..=60, 116: cvars ----

/// Brings the game's `cvar_t` for `name` (if it holds one) in step with the engine's value: a new `string` buffer
/// and `value` when the text changed, as `Cvar_DirectSet` replaces them in C.
pub(crate) fn sync_cvar(link: &mut CvarLink, string: &str, value: f32) {
    if link.c_string.bytes() == string.as_bytes() {
        return;
    }
    link.c_string = CText::new(string);
    // SAFETY: the game's registered struct or one of ours; no Rust reference to it is live, and C does not run.
    unsafe {
        (*link.ptr).string = link.c_string.as_ptr();
        (*link.ptr).value = value;
    }
}

/// After the game set a cvar through the engine: its struct updated at once.
fn after_set(slot: usize, name: &str) {
    let Some(v) = active::with_query!(slot, None, |cx| cx.cvar(name)) else { return };
    adapter::with(|a| {
        if let Some(l) = a.cvar(name) {
            sync_cvar(l, &v.string, v.value);
        }
    });
}

const FCVAR_EXTDLL: u32 = 1 << 3;

/// `pfnCvar_RegisterServerVariable` (`sv_game.c:2830-2837`) → `Cvar_RegisterVariable` (`common/cvar.c:498-556`):
/// `FCVAR_EXTDLL` set on the game's struct; a name already defined is refused and the struct left unlinked;
/// otherwise the engine keeps the variable and the struct is linked, its `string` replaced by the engine's copy and
/// its `value` parsed.
unsafe extern "C" fn CVarRegister(pCvar: *mut Cvar) {
    if pCvar.is_null() {
        return counted(56, (), || report::bad_arg(56, "null cvar"));
    }
    // SAFETY: the game's struct: a name and a default string.
    let (name, default) = unsafe { (text(56, (*pCvar).name), text(56, (*pCvar).string)) };
    typed(56, None, name.clone(), (), || {
        let Some(name) = name else {
            report::bad_arg(56, "cvar without a name");
            return;
        };
        if report::logging() {
            report::fact("a.string", default.clone().unwrap_or_default());
            // SAFETY: as above.
            report::fact("a.flags", unsafe { (*pCvar).flags }.to_string());
        }
        // SAFETY: as above.
        let flags = unsafe {
            (*pCvar).flags |= FCVAR_EXTDLL;
            (*pCvar).flags
        };
        let view = with_cx(56, None, |cx| {
            if cx.cvar(&name).is_some() {
                return None;
            }
            cx.cvar_register(&name, default.as_deref().unwrap_or(""), flags as i32);
            cx.cvar(&name)
        });
        let Some(view) = view else {
            report::note(format!("CVarRegister: \"{name}\" is already defined; the game's variable stays unlinked, as in C"));
            return;
        };
        link_game_cvar(pCvar, &name, &view);
        // SAFETY: as above.
        report::fact("r.value", report::num(unsafe { (*pCvar).value }));
    })
}

/// The engine now holds `name`: the game's struct linked to it, its `string` the engine's copy and its `value`
/// parsed (`var->string = copystringpool(...)`, `var->value = Q_atof(var->string)`, `common/cvar.c:498-556`).
fn link_game_cvar(p: *mut Cvar, name: &str, view: &csrs_game::CvarView) {
    adapter::with(|a| {
        let link = CvarLink { name: name.to_owned(), ptr: p, own: None, c_name: CText::default(), c_string: CText::new(&view.string) };
        // SAFETY: the game's registered struct; no Rust reference to it is live, and C does not run.
        unsafe {
            (*p).string = link.c_string.as_ptr();
            (*p).value = view.value;
        }
        a.cvars.push(link);
    });
}

/// `pfnCvar_DirectSet` → `Cvar_DirectSet` (`common/cvar.c:697-727`), which `Cvar_Set` runs after its name lookup: a
/// null variable is ignored; one the engine does not hold yet is registered first (`Cvar_RegisterVariable`); a null
/// value resets only an engine-made variable, so for the game's struct C prints and changes nothing. ReGameDLL sets
/// `mp_timeleft` and `mp_fragsleft` this way once a second while a time or frag limit runs
/// (`multiplay_gamerules.cpp:2693`, `:2769`).
unsafe extern "C" fn Cvar_DirectSet(var: *mut Cvar, value: *const c_char) {
    if var.is_null() {
        return counted(137, (), || ());
    }
    // SAFETY: the game's struct (a name, a string) and a C string, or null.
    let (name, value, default, flags) = unsafe { (text(137, (*var).name), text(137, value), text(137, (*var).string), (*var).flags) };
    typed(137, None, name.clone(), (), || {
        if report::logging() {
            report::fact("a.v", value.clone().unwrap_or_else(|| "null".into()));
        }
        let Some(name) = name else {
            report::bad_arg(137, "cvar without a name");
            return;
        };
        let linked = adapter::with(|a| a.cvar(&name).is_some_and(|l| l.ptr == var)).unwrap_or(false);
        if !linked {
            let view = with_cx(137, None, |cx| {
                if cx.cvar(&name).is_none() {
                    cx.cvar_register(&name, default.as_deref().unwrap_or(""), flags as i32);
                }
                cx.cvar(&name)
            });
            match view {
                Some(v) if adapter::with(|a| a.cvar(&name).is_none()).unwrap_or(false) => link_game_cvar(var, &name, &v),
                _ => report::note(format!("Cvar_DirectSet: \"{name}\" is held by another struct; set by name")),
            }
        }
        let Some(value) = value else {
            with_cx(137, (), |cx| cx.log(&format!("{name} has no default value and can't be reset.\n")));
            return;
        };
        with_cx(137, (), |cx| cx.cvar_set(&name, &value));
        after_set(137, &name);
    })
}

/// `Cvar_VariableValue`: 0 for an unknown name.
unsafe extern "C" fn CVarGetFloat(szVarName: *const c_char) -> f32 {
    // SAFETY: a C string from the game.
    let name = unsafe { text(57, szVarName) };
    typed_r(57, None, name.clone(), 0.0, |v| num(*v), || match name {
        Some(n) => active::with_query!(57, 0.0, |cx| cx.cvar_float(&n)),
        None => 0.0,
    })
}

/// `Cvar_VariableString`: the variable's own string (valid until its value changes), "" for an unknown name.
unsafe extern "C" fn CVarGetString(szVarName: *const c_char) -> *const c_char {
    // SAFETY: a C string from the game.
    let name = unsafe { text(58, szVarName) };
    typed_r(58, None, name.clone(), c"".as_ptr(), |p| shown(*p), || {
        let Some(name) = name else { return c"".as_ptr() };
        let Some(v) = active::with_query!(58, None, |cx| cx.cvar(&name)) else { return c"".as_ptr() };
        adapter::with(|a| {
            if let Some(l) = a.cvar(&name) {
                sync_cvar(l, &v.string, v.value);
                return l.c_string.as_ptr();
            }
            let e = a.cvar_strings.entry(name.to_ascii_lowercase()).or_default();
            if e.bytes() != v.string.as_bytes() {
                *e = CText::new(&v.string);
            }
            e.as_ptr()
        })
        .unwrap_or(c"".as_ptr())
    })
}

/// `Cvar_SetValue`.
unsafe extern "C" fn CVarSetFloat(szVarName: *const c_char, flValue: f32) {
    // SAFETY: a C string from the game.
    let name = unsafe { text(59, szVarName) };
    typed(59, None, name.clone(), (), || {
        let Some(name) = name else { return };
        report::fact("a.v", report::num(flValue));
        with_cx(59, (), |cx| cx.cvar_set_float(&name, flValue));
        after_set(59, &name);
    })
}

/// `Cvar_Set`.
unsafe extern "C" fn CVarSetString(szVarName: *const c_char, szValue: *const c_char) {
    // SAFETY: C strings from the game.
    let (name, value) = unsafe { (text(60, szVarName), text(60, szValue)) };
    typed(60, None, name.clone(), (), || {
        if report::logging() {
            report::fact("a.v", value.clone().unwrap_or_else(|| "null".into()));
        }
        let (Some(name), Some(value)) = (name, value) else { return };
        with_cx(60, (), |cx| cx.cvar_set(&name, &value));
        after_set(60, &name);
    })
}

/// `SV_CvarGetPointer` (`sv_game.c:4671-4679`) → `Cvar_FindVar`: the game's own struct for a variable it registered,
/// otherwise a struct of ours mirroring the engine's (kept in step at every top-level call); null for an unknown name.
unsafe extern "C" fn CVarGetPointer(szVarName: *const c_char) -> *mut Cvar {
    // SAFETY: a C string from the game.
    let name = unsafe { text(116, szVarName) };
    // SAFETY (show): a cvar this adapter returned, or null.
    typed_r(116, None, name.clone(), ptr::null_mut(), |p| if p.is_null() { "null".into() } else { num(unsafe { (**p).value }) }, || {
        let p = cvar_pointer(name);
        if report::logging() && !p.is_null() {
            // SAFETY: a cvar struct this adapter returns (the game's own or a mirror of ours), live for the process.
            let (string, flags) = unsafe { (c_str_lossy((*p).string).unwrap_or_default(), (*p).flags) };
            report::fact("r.string", string);
            report::fact("r.flags", flags.to_string());
        }
        p
    })
}

/// The body of [`CVarGetPointer`].
fn cvar_pointer(name: Option<String>) -> *mut Cvar {
    {
        let Some(name) = name else { return ptr::null_mut() };
        if let Some(p) = adapter::with(|a| a.cvar(&name).map(|l| l.ptr)).flatten() {
            return p;
        }
        let Some(v) = active::with_query!(116, None, |cx| cx.cvar(&name)) else { return ptr::null_mut() };
        adapter::with(|a| {
            let own = CBox::<Cvar>::zeroed();
            let c_name = CText::new(&name);
            let c_string = CText::new(&v.string);
            let p = own.as_ptr();
            // SAFETY: our own zeroed struct, from its raw allocation.
            unsafe {
                (*p).name = c_name.as_ptr();
                (*p).string = c_string.as_ptr();
                (*p).flags = v.flags as u32;
                (*p).value = v.value;
            }
            a.cvars.push(CvarLink { name, ptr: p, own: Some(own), c_name, c_string });
            p
        })
        .unwrap_or(ptr::null_mut())
    }
}

// ---- 61: AlertMessage ----

/// `pfnAlertMessage` after formatting: to the engine's log (C prints it, or writes it to the server log for
/// `at_logged`).
fn alert(atype: c_int, msg: &str) {
    typed(61, None, Some(msg.to_owned()), (), || {
        if report::logging() {
            report::fact("a.type", atype.to_string());
        }
        if active::is_active() {
            let _ = active::try_cx(|cx| cx.log(msg));
        } else {
            report::note(format!("AlertMessage ({atype}) outside any engine call: {}", msg.trim_end()));
        }
    })
}

/// `pfnClientCommand` after the formatting (`sv_game.c:2346-2375`): the engine's `client_command` with the client's
/// entity. A null edict is C's "not spawned" case (`SV_IsValidEdict`), not a bad argument; a pointer outside the
/// edict block is reported as one, and also answered as "not spawned".
fn client_command(e: *mut Edict, line: &[u8]) {
    typed(41, tag(e), Some(String::from_utf8_lossy(line).into_owned()), (), || {
        let ent = if e.is_null() { None } else { entity(41, e) };
        active::with_cx(41, (), |cx| cx.client_command(ent, line));
    })
}

#[cfg(all(target_arch = "x86", target_os = "linux"))]
mod variadic {
    //! `pfnAlertMessage` and `pfnClientCommand` are C-variadic, which stable Rust cannot define. A small i386 entry
    //! point per slot (cdecl: the caller pops the arguments) passes the two fixed arguments and the address of the
    //! first variable argument (an i386 `va_list`) to its hook, which formats with the C library's `vsnprintf`, as
    //! the C engine does.
    use super::*;

    extern "C" {
        fn vsnprintf(s: *mut c_char, n: usize, fmt: *const c_char, ap: *mut c_void) -> c_int;
        pub(super) fn csrs_gamedll_alert_message(atype: c_int, fmt: *mut c_char, ...);
        pub(super) fn csrs_gamedll_client_command(e: *mut Edict, fmt: *mut c_char, ...);
    }

    /// `string buffer` (`MAX_STRING`, 256 bytes) and `Q_vsnprintf` in `pfnClientCommand`: a longer line is cut at 255
    /// bytes, as `vsnprintf` cuts it. A null format, which C would pass to `vsnprintf`, is refused as a bad argument.
    extern "C" fn client_command_hook(e: *mut Edict, fmt: *const c_char, ap: *mut c_void) {
        guard("eng.ClientCommand", (), || {
            if fmt.is_null() {
                report::bad_arg(41, "a null format");
                return;
            }
            let mut buf = [0 as c_char; 256];
            // SAFETY: `ap` is the i386 `va_list` of the game's call, `fmt` its format; the buffer bounds the output.
            unsafe { vsnprintf(buf.as_mut_ptr(), buf.len(), fmt, ap) };
            // SAFETY: vsnprintf NUL-terminates within the buffer.
            let line = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_bytes().to_vec();
            super::client_command(e, &line);
        })
    }

    core::arch::global_asm!(
        ".pushsection .text.csrs_gamedll_client_command,\"ax\",@progbits",
        ".globl csrs_gamedll_client_command",
        ".type csrs_gamedll_client_command,@function",
        "csrs_gamedll_client_command:",
        "push ebp",
        "mov ebp, esp",
        // As `csrs_gamedll_alert_message`: aligned to 16 for the call after the three pushes.
        "and esp, -16",
        "sub esp, 4",
        "lea eax, [ebp + 16]",
        "push eax",
        "push dword ptr [ebp + 12]",
        "push dword ptr [ebp + 8]",
        "call {hook}",
        "mov esp, ebp",
        "pop ebp",
        "ret",
        ".size csrs_gamedll_client_command, . - csrs_gamedll_client_command",
        ".popsection",
        hook = sym client_command_hook,
    );

    pub(super) fn client_command() -> unsafe extern "C" fn(*mut Edict, *mut c_char, ...) {
        csrs_gamedll_client_command
    }

    /// `char buffer[2048]` and `Q_vsnprintf` in `pfnAlertMessage`.
    extern "C" fn alert_hook(atype: c_int, fmt: *const c_char, ap: *mut c_void) {
        guard("eng.AlertMessage", (), || {
            if fmt.is_null() {
                return;
            }
            let mut buf = [0 as c_char; 2048];
            // SAFETY: `ap` is the i386 `va_list` of the game's call, `fmt` its format; the buffer bounds the output.
            unsafe { vsnprintf(buf.as_mut_ptr(), buf.len(), fmt, ap) };
            // SAFETY: vsnprintf NUL-terminates within the buffer.
            let msg = unsafe { CStr::from_ptr(buf.as_ptr()) }.to_string_lossy().into_owned();
            alert(atype, &msg);
        })
    }

    core::arch::global_asm!(
        ".pushsection .text.csrs_gamedll_alert_message,\"ax\",@progbits",
        ".globl csrs_gamedll_alert_message",
        ".type csrs_gamedll_alert_message,@function",
        "csrs_gamedll_alert_message:",
        "push ebp",
        "mov ebp, esp",
        // Align the stack for the call: 16 after the three pushes below.
        "and esp, -16",
        "sub esp, 4",
        "lea eax, [ebp + 16]",
        "push eax",
        "push dword ptr [ebp + 12]",
        "push dword ptr [ebp + 8]",
        "call {hook}",
        "mov esp, ebp",
        "pop ebp",
        "ret",
        ".size csrs_gamedll_alert_message, . - csrs_gamedll_alert_message",
        ".popsection",
        hook = sym alert_hook,
    );

    pub(super) fn alert_message() -> unsafe extern "C" fn(c_int, *mut c_char, ...) {
        csrs_gamedll_alert_message
    }
}

#[cfg(not(all(target_arch = "x86", target_os = "linux")))]
mod variadic {
    //! Without the i386 entry point (the Miri stand-in's targets): the format string is logged unformatted. A
    //! non-variadic function that ignores the variable arguments is called correctly by C's variadic call on these
    //! targets' C ABIs (the caller owns the argument area).
    use super::*;

    unsafe extern "C" fn plain(atype: c_int, fmt: *mut c_char) {
        guard("eng.AlertMessage", (), || {
            // SAFETY: a C string from the game.
            let msg = unsafe { text(61, fmt) }.unwrap_or_default();
            alert(atype, &msg);
        })
    }

    pub(super) fn alert_message() -> unsafe extern "C" fn(c_int, *mut c_char, ...) {
        // SAFETY: see the module comment.
        unsafe { core::mem::transmute::<unsafe extern "C" fn(c_int, *mut c_char), unsafe extern "C" fn(c_int, *mut c_char, ...)>(plain) }
    }

    /// `pfnClientCommand` with the format as the line (no arguments are read).
    unsafe extern "C" fn plain_client_command(e: *mut Edict, fmt: *mut c_char) {
        guard("eng.ClientCommand", (), || {
            if fmt.is_null() {
                report::bad_arg(41, "a null format");
                return;
            }
            // SAFETY: a C string from the game.
            let line = unsafe { CStr::from_ptr(fmt) }.to_bytes();
            super::client_command(e, &line[..line.len().min(255)]);
        })
    }

    pub(super) fn client_command() -> unsafe extern "C" fn(*mut Edict, *mut c_char, ...) {
        // SAFETY: see the module comment.
        unsafe { core::mem::transmute::<unsafe extern "C" fn(*mut Edict, *mut c_char), unsafe extern "C" fn(*mut Edict, *mut c_char, ...)>(plain_client_command) }
    }
}

// ---- 63..=73: private data, strings, index conversions ----

/// `pfnPvAllocEntPrivateData` (`sv_game.c:2923-2936`): the old block freed first (with the game's
/// `OnFreeEntPrivateData`, nested, with this call's context lent on: section 20.2), then `(cb + 15) & ~15` zeroed
/// bytes, or none for `cb <= 0`.
unsafe extern "C" fn PvAllocEntPrivateData(pEdict: *mut Edict, cb: c_long) -> *mut c_void {
    typed(63, tag(pEdict), Some(cb.to_string()), ptr::null_mut(), || {
        let r = region::current();
        let Some(i) = r.index_of(pEdict) else {
            report::bad_arg(63, "an edict pointer that is not a record of the engine's block");
            return ptr::null_mut();
        };
        let Some((heap, on_free)) = adapter::with(|a| (a.heap.clone(), a.on_free)) else { return ptr::null_mut() };
        if !with_cx(63, false, |cx| {
            free_private(cx, &heap, on_free, i);
            true
        }) {
            return ptr::null_mut();
        }
        // `long` is 32 bits on i686 and 64 on the host, so the conversion is needed on one of them.
        #[allow(clippy::useless_conversion)]
        let p = heap.mem.alloc_private(i64::from(cb));
        // SAFETY: a record of the block, from its raw base.
        unsafe { (*r.ptr(i)).pvPrivateData = p };
        if report::logging() {
            report::fact("r.ok", c_int::from(!p.is_null()).to_string());
        }
        p
    })
}

/// `pfnPvEntPrivateData`: the pointer, null for a null edict.
unsafe extern "C" fn PvEntPrivateData(pEdict: *mut Edict) -> *mut c_void {
    typed(64, tag(pEdict), None, ptr::null_mut(), || {
        let r = region::current();
        match r.index_of(pEdict) {
            // SAFETY: a record of the block, from its raw base.
            Some(i) => unsafe { (*r.ptr(i)).pvPrivateData },
            None => {
                if !pEdict.is_null() {
                    report::bad_arg(64, "an edict pointer that is not a record of the engine's block");
                }
                ptr::null_mut()
            }
        }
    })
}

/// `SV_FreePrivateData`.
unsafe extern "C" fn FreeEntPrivateData(pEdict: *mut Edict) {
    typed(65, tag(pEdict), None, (), || {
        let r = region::current();
        let Some(i) = r.index_of(pEdict) else { return };
        let Some((heap, on_free)) = adapter::with(|a| (a.heap.clone(), a.on_free)) else { return };
        with_cx(65, (), |cx| free_private(cx, &heap, on_free, i));
    })
}

/// `SV_GetString`: `pStringBase + offset` (ReGameDLL computes this itself with `USE_QSTRING`, so the slot is unused).
unsafe extern "C" fn SzFromIndex(iString: c_int) -> *const c_char {
    typed(66, None, None, c"".as_ptr(), || {
        let base = adapter::with(|a| a.string_base).unwrap_or(ptr::null());
        // Address arithmetic as C does it; the game dereferences the result, the adapter never does.
        (base as usize).wrapping_add(iString as isize as usize) as *const c_char
    })
}

/// `SV_AllocString`: the C bytes, losslessly (D24, modification 3), into the store's arena; the `string_t` is the
/// `StrId`'s C representation. A refused allocation stops the server (it panics in the store, which poisons).
unsafe extern "C" fn AllocString(szValue: *const c_char) -> c_int {
    // SAFETY: a C string from the game.
    let bytes = (!szValue.is_null()).then(|| unsafe { CStr::from_ptr(szValue) }.to_bytes());
    typed(67, None, bytes.map(|b| String::from_utf8_lossy(b).into_owned()), 0, || {
        let Some(b) = bytes else { return 0 };
        with_cx(67, 0, |cx| cx.alloc_bytes(b).to_bits() as c_int)
    })
}

/// `pfnGetVarsOfEnt`: `&e->v`, null for null.
unsafe extern "C" fn GetVarsOfEnt(pEdict: *mut Edict) -> *mut EntVars {
    counted(68, ptr::null_mut(), || {
        let r = region::current();
        match r.index_of(pEdict) {
            // SAFETY: a record of the block, from its raw base; only the field address is taken.
            Some(i) => unsafe { ptr::addr_of_mut!((*r.ptr(i)).v) },
            None => {
                if !pEdict.is_null() {
                    report::bad_arg(68, "an edict pointer that is not a record of the engine's block");
                }
                ptr::null_mut()
            }
        }
    })
}

/// `pfnPEntityOfEntOffset`: `edicts + offset`, unchecked in C; an offset that names no record is reported and
/// answered with null instead of a wild pointer.
unsafe extern "C" fn PEntityOfEntOffset(iEntOffset: c_int) -> *mut Edict {
    counted(69, ptr::null_mut(), || {
        let r = region::current();
        let size = core::mem::size_of::<Edict>();
        match usize::try_from(iEntOffset) {
            Ok(off) if off % size == 0 && off / size < r.capacity() => r.ptr(off / size),
            _ => {
                report::bad_arg(69, "an offset that names no record");
                ptr::null_mut()
            }
        }
    })
}

/// `pfnEntOffsetOfPEntity`: the byte offset in the block.
unsafe extern "C" fn EntOffsetOfPEntity(pEdict: *const Edict) -> c_int {
    counted(70, 0, || {
        let r = region::current();
        match r.index_of(pEdict) {
            Some(i) => r.offset_of(i),
            None => {
                report::bad_arg(70, "an edict pointer that is not a record of the engine's block");
                (pEdict as usize).wrapping_sub(r.base() as usize) as c_int
            }
        }
    })
}

/// `pfnIndexOfEdict`: 0 for null; a pointer outside the block is a `Host_Error` in C.
unsafe extern "C" fn IndexOfEdict(pEdict: *const Edict) -> c_int {
    counted(71, 0, || {
        if pEdict.is_null() {
            return 0;
        }
        match region::current().index_of(pEdict) {
            Some(i) => i as c_int,
            None => {
                report::bad_arg(71, "an edict pointer that is not a record of the engine's block");
                0
            }
        }
    })
}

/// `SV_PEntityOfEntIndex(i, true)` (`sv_game.c:42-61`), behind both slot 72 and slot 158 in this engine (no
/// `BUGCOMP_PENTITYOFENTINDEX_FLAG`): index 0 always, then a slot in use with private data, or a slot in use up to
/// `maxclients`.
fn entity_of_index(i: c_int) -> *mut Edict {
    let r = region::current();
    let Ok(i) = usize::try_from(i) else { return ptr::null_mut() };
    if i >= r.capacity() {
        return ptr::null_mut();
    }
    if i == 0 {
        return r.ptr(0);
    }
    if r.is_valid(i) {
        // SAFETY: a record of the block, from its raw base.
        let has_private = !unsafe { (*r.ptr(i)).pvPrivateData }.is_null();
        if has_private || i <= max_clients() {
            return r.ptr(i);
        }
    }
    ptr::null_mut()
}

unsafe extern "C" fn PEntityOfEntIndex(iEntIndex: c_int) -> *mut Edict {
    counted(72, ptr::null_mut(), || entity_of_index(iEntIndex))
}

unsafe extern "C" fn PEntityOfEntIndexAllEntities(iEntIndex: c_int) -> *mut Edict {
    counted(158, ptr::null_mut(), || entity_of_index(iEntIndex))
}

/// `pfnFindEntityByVars`: the record whose `v` this is.
unsafe extern "C" fn FindEntityByVars(pvars: *mut EntVars) -> *mut Edict {
    counted(73, ptr::null_mut(), || {
        let r = region::current();
        r.index_of_vars(pvars).map_or(ptr::null_mut(), |i| r.ptr(i))
    })
}

// ---- 75, 81: user messages, printing ----

/// `pfnRegUserMsg`: the message number, or `svc_bad` (0) when the engine refuses.
unsafe extern "C" fn RegUserMsg(pszName: *const c_char, iSize: c_int) -> c_int {
    // SAFETY: a C string from the game.
    let name = unsafe { text(75, pszName) };
    typed_r(75, None, name.clone(), 0, |r| r.to_string(), || {
        if report::logging() {
            report::fact("a.size", iSize.to_string());
        }
        let Some(name) = name else { return 0 };
        let size = if iSize < 0 { MsgSize::Variable } else { MsgSize::Fixed(u16::try_from(iSize).unwrap_or(u16::MAX)) };
        with_cx(75, 0, |cx| cx.register_message(&name, size).map_or(0, |id| c_int::from(id.0)))
    })
}

/// `pfnServerPrint`.
unsafe extern "C" fn ServerPrint(szMsg: *const c_char) {
    // SAFETY: a C string from the game.
    let msg = unsafe { text(81, szMsg) };
    typed(81, None, msg.clone(), (), || {
        if let Some(m) = msg {
            with_cx(81, (), |cx| cx.log(&m));
        }
    })
}

// ---- 90..=96: random numbers, time, files ----

/// `COM_RandomLong` through the engine's generator (decision G7: the call order is the contract).
/// `pfnRandomLong`; the bounds and the draw are logged (task 6c: the generator's sequence is compared with C's).
unsafe extern "C" fn RandomLong(lLow: c_int, lHigh: c_int) -> c_int {
    typed(90, None, Some(format!("{lLow} {lHigh}")), 0, || {
        let r = with_cx(90, 0, |cx| cx.random_long(lLow, lHigh));
        if report::logging() {
            report::fact("a.lo", lLow.to_string());
            report::fact("a.hi", lHigh.to_string());
            report::fact("r.r", r.to_string());
        }
        r
    })
}

/// `pfnRandomFloat`, logged as [`RandomLong`].
unsafe extern "C" fn RandomFloat(flLow: f32, flHigh: f32) -> f32 {
    typed(91, None, Some(format!("{} {}", num(flLow), num(flHigh))), 0.0, || {
        let r = with_cx(91, 0.0, |cx| cx.random_float(flLow, flHigh));
        if report::logging() {
            report::fact("a.lo", num(flLow));
            report::fact("a.hi", num(flHigh));
            report::fact("r.r", num(r));
        }
        r
    })
}

/// `pfnTime`: `(float)sv.time`, the time the engine shows the game.
unsafe extern "C" fn Time() -> f32 {
    typed(93, None, None, 0.0, || active::with_query!(93, 0.0, |cx| cx.time() as f32))
}

/// Lends a game file to C: the bytes and a NUL (`COM_LoadFileForMe`, `common/common.c:595-613`); `*len` is 0 for a
/// missing file.
fn lend(slot: Option<usize>, name: &str, plen: *mut c_int) -> *mut u8 {
    let bytes = match slot {
        Some(s) => with_cx(s, None, |cx| cx.load_file(name)),
        None => active::try_cx(|cx| cx.load_file(name)).flatten(),
    };
    // The pins are checked on the bytes that would be lent, so nothing else can reach the library (S4-R R6).
    let bytes = bytes.filter(|b| {
        if !crate::navpin::is_nav(name) {
            return true;
        }
        match crate::navpin::check(name, b) {
            Ok(()) => true,
            Err(why) if adapter::with(|a| a.config.allow_unpinned_nav) == Some(true) => {
                eprintln!("csrs-gamedll: WARNING, override: {}", why.replace("refused", "loading unpinned"));
                true
            }
            Err(why) => {
                eprintln!("csrs-gamedll: {why}");
                report::note(why);
                false
            }
        }
    });
    let (p, n) = match bytes {
        Some(b) => {
            let p = adapter::with(|a| {
                let p = a.heap.mem.lend_file(&b);
                if !p.is_null() {
                    a.lent.insert(p as usize, name.to_owned());
                }
                p
            })
            .unwrap_or(ptr::null_mut());
            (p, if p.is_null() { 0 } else { b.len() })
        }
        None => (ptr::null_mut(), 0),
    };
    if !plen.is_null() {
        // SAFETY: the game's `int`.
        unsafe { *plen = n as c_int };
    }
    p
}

unsafe extern "C" fn LoadFileForMe(filename: *const c_char, pLength: *mut c_int) -> *mut u8 {
    // SAFETY: a C string from the game.
    let name = unsafe { text(95, filename) };
    report::call(95);
    let at = report::enter(&LOG_NAMES[95], None, name.as_deref());
    let mut len = 0;
    let p = guard(&LOG_NAMES[95], ptr::null_mut(), || match name {
        Some(n) if !n.is_empty() => lend(Some(95), &n, ptr::addr_of_mut!(len)),
        _ => lend(Some(95), "", ptr::addr_of_mut!(len)),
    });
    report::exit();
    report::set_result(at, if p.is_null() { "null".into() } else { len.to_string() });
    if !pLength.is_null() {
        // SAFETY: the game's `int`.
        unsafe { *pLength = len };
    }
    p
}

/// `COM_FreeFile`: a buffer this adapter lent; anything else is reported (C would free a foreign pointer).
unsafe extern "C" fn FreeFile(buffer: *mut c_void) {
    let name = adapter::with(|a| a.lent.remove(&(buffer as usize))).flatten();
    typed(96, None, name.clone(), (), || {
        if report::logging() {
            // The spy's `a.name`: the file this buffer came from, null for one it did not lend (`FreeFile(NULL)` after a
            // failed load). S4-R R4: compared as a fact, since there is no argument column for null.
            report::fact("a.name", name.unwrap_or_else(|| "null".into()));
        }
        if !buffer.is_null() && adapter::with(|a| a.heap.mem.return_file(buffer)) != Some(true) {
            report::bad_arg(96, "a buffer the engine did not lend");
        }
    })
}

// ---- 99..=115: game directory, info buffers, server state ----

/// `pfnGetGameDir`: the game folder, at most 255 bytes and a NUL (`Q_strncpy(out, gamefolder, 256)`).
unsafe extern "C" fn GetGameDir(szGetGameDir: *mut c_char) {
    typed(99, None, None, (), || {
        if szGetGameDir.is_null() {
            return;
        }
        let dir = adapter::with(|a| a.config.game_dir.clone()).unwrap_or_default();
        let b = &dir.as_bytes()[..dir.len().min(255)];
        if report::logging() {
            report::fact("r.out", String::from_utf8_lossy(b).into_owned());
        }
        // SAFETY: the game's buffer, at least 256 bytes by the slot's contract.
        unsafe {
            ptr::copy_nonoverlapping(b.as_ptr(), szGetGameDir.cast::<u8>(), b.len());
            *szGetGameDir.add(b.len()) = 0;
        }
    })
}

/// `pfnChangeLevel` (`sv_game.c:1354-1384`): an empty or null name is ignored; otherwise the engine queues the level
/// change (once per map load, `SV_QueueChangeLevel`'s checks; [`csrs_game::Context::change_level`]). The landmark's
/// cut at the first space (`HACKS_RELATED_HLMODS`) does not matter: multiplayer never uses it.
unsafe extern "C" fn ChangeLevel(s1: *const c_char, s2: *const c_char) {
    // SAFETY: C strings from the game, or null.
    let (level, landmark) = unsafe { (text(6, s1), text(6, s2)) };
    typed(6, None, level.clone(), (), || {
        if report::logging() {
            report::fact("a.landmark", landmark.clone().unwrap_or_else(|| "null".into()));
        }
        let Some(level) = level.filter(|l| !l.is_empty()) else { return };
        let landmark = landmark.unwrap_or_default();
        let landmark = landmark.split(' ').next().unwrap_or("");
        with_cx(6, (), |cx| cx.change_level(&level, landmark));
    })
}

/// `pfnIsMapValid` (`sv_game.c:3720-3727`): `MAP_IS_EXIST`, whether `maps/<name>.bsp` opens. ReGameDLL asks it for
/// each map-cycle entry and the next map (`multiplay_gamerules.cpp:4563`, `:5025`).
unsafe extern "C" fn IsMapValid(filename: *mut c_char) -> c_int {
    // SAFETY: a C string from the game.
    let name = unsafe { text(110, filename) };
    typed_r(110, None, name.clone(), 0, |r| r.to_string(), || {
        let Some(name) = name else {
            report::bad_arg(110, "null map name");
            return 0;
        };
        c_int::from(with_cx(110, false, |cx| cx.is_map_valid(&name)))
    })
}

/// `Info_RemoveKey` (`common/infostring.c:230-284`) on the game's buffer, in place: the first pair whose key begins
/// with `key` (C compares `strlen(key)` bytes, at most 127) is cut out and the rest moved down; a key holding `\` is
/// refused. As C, keys and values are read at most 127 bytes at a time. Only one thing differs: where C would read
/// past the terminator (a 127-byte key ending the string), this stops. ReGameDLL strips `minplayers` and
/// `maxplayers` from a map-cycle line's rules with it (`multiplay_gamerules.cpp:4597-4598`).
pub(crate) fn info_remove_key(buf: &mut [u8], key: &[u8]) -> bool {
    const MAX_KV: usize = 128;
    let len = buf.iter().position(|&b| b == 0).unwrap_or(buf.len());
    let cmpsize = key.len().min(MAX_KV - 1);
    if key.contains(&b'\\') {
        return false;
    }
    let at = |i: usize| if i < len { buf[i] } else { 0 };
    let mut s = 0usize;
    loop {
        let start = s;
        if at(s) == b'\\' {
            s += 1;
        }
        let pk = s;
        let mut count = 0;
        while count < MAX_KV - 1 && at(s) != b'\\' {
            if at(s) == 0 {
                return false;
            }
            s += 1;
            count += 1;
        }
        let pkey = buf[pk..s].to_vec();
        s += 1;
        if s > len {
            return false;
        }
        count = 0;
        while count < MAX_KV - 1 && at(s) != b'\\' && at(s) != 0 {
            s += 1;
            count += 1;
        }
        // `Q_strncmp( key, pkey, cmpsize )`.
        if pkey.len() >= cmpsize && pkey[..cmpsize] == key[..cmpsize] {
            let end = (len + 1).min(buf.len());
            buf.copy_within(s..end, start);
            return true;
        }
        if at(s) == 0 {
            return false;
        }
    }
}

unsafe extern "C" fn Info_RemoveKey(s: *mut c_char, key: *const c_char) {
    // SAFETY: a C string from the game.
    let k = unsafe { text(118, key) };
    typed(118, None, k.clone(), (), || {
        let Some(k) = k else { return };
        if s.is_null() {
            report::bad_arg(118, "null info string");
            return;
        }
        // SAFETY: the game's info buffer, NUL-terminated; the edit stays within it (the terminator included).
        let buf = unsafe {
            let n = std::ffi::CStr::from_ptr(s).to_bytes().len();
            std::slice::from_raw_parts_mut(s.cast::<u8>(), n + 1)
        };
        let removed = info_remove_key(buf, k.as_bytes());
        if report::logging() {
            report::fact("r.removed", removed.to_string());
        }
    })
}

/// `Sound_GetApproxWavePlayLen` (`common/soundlib/snd_utils.c:85-120`) on a file's bytes: 0 for a missing file, one
/// shorter than the 36-byte `wavehdr_t` (`soundlib.h:93-106`), or one whose first chunks are not `RIFF`, `WAVE` and
/// `fmt `; otherwise the length less 128 bytes (GoldSrc's figure for the header, kept by Xash; a 32-bit `size_t`, so a
/// file under 128 bytes wraps, as in C) over `nAvgBytesPerSec`, in milliseconds, with C's two float formulas. A
/// float out of `uint`'s range is undefined in C; here it saturates.
pub(crate) fn approx_wave_play_len(bytes: Option<&[u8]>) -> u32 {
    let Some(b) = bytes.filter(|b| b.len() >= 36) else { return 0 };
    let word = |at: usize| i32::from_le_bytes([b[at], b[at + 1], b[at + 2], b[at + 3]]);
    if &b[0..4] != b"RIFF" || &b[8..12] != b"WAVE" || &b[12..16] != b"fmt " {
        return 0;
    }
    let filesize = (b.len() as i64 - 128) as u32 as f32;
    let avg = word(28);
    if avg >= 1000 {
        (filesize / (avg as f32 / 1000.0)) as u32
    } else {
        ((filesize / avg as f32) * 1000.0) as u32
    }
}

/// `pfnGetApproxWavePlayLen` (`sv_game.c:4831` → `Sound_GetApproxWavePlayLen`): the slashes fixed, the file read from
/// the game data ([`approx_wave_play_len`]). The hostages' chatter asks it for each voice it finds (`hostage_ai_enable
/// 1`, `dlls/hostage/hostage.cpp:1586-1590`), and the bots' chatter.
unsafe extern "C" fn GetApproxWavePlayLen(filepath: *const c_char) -> c_uint {
    // SAFETY: a C string from the game.
    let path = unsafe { text(147, filepath) };
    typed_r(147, None, path.clone(), 0, |r| r.to_string(), || {
        let Some(path) = path else { return 0 };
        let fixed = path.replace('\\', "/");
        let bytes = with_cx(147, None, |cx| cx.load_file(&fixed));
        approx_wave_play_len(bytes.as_deref())
    })
}

/// `pfnGetInfoKeyBuffer` (`sv_game.c:3857-3874`): `localinfo` for an invalid edict, `serverinfo` for the world, the
/// client's `userinfo` for a client, "" otherwise.
unsafe extern "C" fn GetInfoKeyBuffer(e: *mut Edict) -> *mut c_char {
    typed(106, tag(e), None, ptr::null_mut(), || {
        let r = region::current();
        let slot = r.index_of(e).filter(|&i| r.is_valid(i));
        let mc = max_clients();
        let p = adapter::with(|a| match slot {
            None => a.localinfo.ptr(),
            Some(0) => a.serverinfo.ptr(),
            Some(i) if i <= mc => a.client_info.get(i - 1).map_or(a.empty.ptr(), InfoBuf::ptr),
            Some(_) => a.empty.ptr(),
        })
        .unwrap_or(ptr::null_mut());
        if report::logging() && !p.is_null() {
            // SAFETY: one of the adapter's NUL-terminated info buffers.
            report::fact("r.r", unsafe { c_str_lossy(p) }.unwrap_or_default());
        }
        p
    })
}

/// `Info_ValueForKey`'s four rotating result buffers.
unsafe extern "C" fn InfoKeyValue(infobuffer: *const c_char, key: *const c_char) -> *const c_char {
    // SAFETY: a C string from the game.
    let key = unsafe { text(107, key) };
    typed(107, None, key.clone(), c"".as_ptr(), || {
        let logging = report::logging();
        if logging {
            // The spy's record: the buffer read and the value answered.
            // SAFETY: the game's info buffer, a C string (null: none).
            report::fact("a.buf", unsafe { text(107, infobuffer) }.unwrap_or_default());
        }
        let r = info_key_value(infobuffer, key);
        if logging {
            // SAFETY: the adapter's own C string (or a static empty one).
            report::fact("r.r", unsafe { CStr::from_ptr(r) }.to_string_lossy().into_owned());
        }
        r
    })
}

/// [`InfoKeyValue`]'s work.
fn info_key_value(infobuffer: *const c_char, key: Option<String>) -> *const c_char {
    {
        let Some(key) = key else { return c"".as_ptr() };
        adapter::with(|a| {
            let p = infobuffer as *mut c_char;
            let buf = if p == a.localinfo.ptr() {
                &a.localinfo
            } else if p == a.serverinfo.ptr() {
                &a.serverinfo
            } else if p == a.empty.ptr() {
                &a.empty
            } else if let Some(b) = a.client_info.iter().find(|b| b.ptr() == p) {
                b
            } else {
                // Any other string: C's `Info_ValueForKey` reads whatever it is given. ReGameDLL passes its own
                // buffers (a map-cycle line's rules, `multiplay_gamerules.cpp:4577-4590`).
                // SAFETY: a NUL-terminated string of the game's (null: answered "").
                let Some(t) = (unsafe { text(107, infobuffer) }) else { return c"".as_ptr() };
                let value = adapter::info_get(&t, &key);
                a.info_values_next = (a.info_values_next + 1) % a.info_values.len();
                let slot = &mut a.info_values[a.info_values_next];
                *slot = CText::new(&value);
                return slot.as_ptr();
            };
            let value = adapter::info_get(&buf.text(), &key);
            a.info_values_next = (a.info_values_next + 1) % a.info_values.len();
            let slot = &mut a.info_values[a.info_values_next];
            *slot = CText::new(&value);
            slot.as_ptr()
        })
        .unwrap_or(c"".as_ptr())
    }
}

/// `SV_ClientFromEdict(pEdict, false)` (`sv_game.c:1229-1248`): a valid record of a client slot.
fn client_of_edict(e: *const Edict) -> Option<ClientId> {
    let r = region::current();
    let i = r.index_of(e as *mut Edict).filter(|&i| r.is_valid(i))?;
    (1..=max_clients()).contains(&i).then(|| ClientId((i - 1) as u8))
}

/// `pfnGetPhysicsKeyValue` (`sv_game.c:3926-3937`): `Info_ValueForKey` of the client's physics info, in the rotating
/// result buffers (as C's `Info_ValueForKey`); `""` for a non-client.
unsafe extern "C" fn GetPhysicsKeyValue(pClient: *const Edict, key: *const c_char) -> *const c_char {
    // SAFETY: a C string from the game.
    let key = unsafe { text(119, key) };
    typed(119, tag(pClient as *mut Edict), key.clone(), c"".as_ptr(), || {
        let (Some(c), Some(key)) = (client_of_edict(pClient), key) else { return c"".as_ptr() };
        let Some(info) = active::with_query!(119, None, |cx| Some(cx.physinfo(c))) else { return c"".as_ptr() };
        let value = adapter::info_get(&info, &key);
        if report::logging() {
            report::fact("r.r", value.clone());
        }
        adapter::with(|a| {
            a.info_values_next = (a.info_values_next + 1) % a.info_values.len();
            let slot = &mut a.info_values[a.info_values_next];
            *slot = CText::new(&value);
            slot.as_ptr()
        })
        .unwrap_or(c"".as_ptr())
    })
}

/// `pfnSetPhysicsKeyValue` (`sv_game.c:3946-3957`): `Info_SetValueForKey` on the client's physics info.
unsafe extern "C" fn SetPhysicsKeyValue(pClient: *const Edict, key: *const c_char, value: *const c_char) {
    // SAFETY: C strings from the game.
    let (key, value) = unsafe { (text(120, key), text(120, value)) };
    typed(120, tag(pClient as *mut Edict), key.clone(), (), || {
        if report::logging() {
            report::fact("a.val", value.clone().unwrap_or_default());
        }
        let (Some(c), Some(key), Some(value)) = (client_of_edict(pClient), key, value) else {
            report::bad_arg(120, "not a client, or a null key or value");
            return;
        };
        active::with_cx(120, (), |cx| cx.set_physics_key_value(c, &key, &value));
    })
}

/// `pfnGetPhysicsInfoString` (`sv_game.c:3966-3977`): C returns `cl->physinfo` itself; here a per-client copy, valid
/// until the next call for that client (ReGameDLL reads it at once).
unsafe extern "C" fn GetPhysicsInfoString(pClient: *const Edict) -> *const c_char {
    typed(121, tag(pClient as *mut Edict), None, c"".as_ptr(), || {
        let Some(c) = client_of_edict(pClient) else { return c"".as_ptr() };
        let Some(info) = active::with_query!(121, None, |cx| Some(cx.physinfo(c))) else { return c"".as_ptr() };
        if report::logging() {
            report::fact("r.r", info.clone());
        }
        adapter::with(|a| {
            let i = usize::from(c.0);
            if a.physinfo_strings.len() <= i {
                a.physinfo_strings.resize_with(i + 1, || CText::new(""));
            }
            a.physinfo_strings[i] = CText::new(&info);
            a.physinfo_strings[i].as_ptr()
        })
        .unwrap_or(c"".as_ptr())
    })
}

/// `pfnSetView` (`sv_game.c:3649-3677`): the engine's `set_view`; a null or invalid view entity resets the view.
unsafe extern "C" fn SetView(pClient: *const Edict, pViewent: *const Edict) {
    typed(92, tag(pClient), None, (), || {
        if report::logging() {
            let _ = active::try_cx(|cx| {
                report::fact("a.client", edict_text(cx, pClient));
                report::fact("a.view", edict_text(cx, pViewent));
            });
        }
        let Some(c) = client_of_edict(pClient) else { return };
        let view = if pViewent.is_null() { None } else { entity(92, pViewent) };
        active::with_cx(92, (), |cx| cx.set_view(c, view));
    })
}

/// `pfnSetClientMaxspeed` (`sv_game.c`): the engine's `set_client_maxspeed` (bounded, into `maxspd` and the record).
unsafe extern "C" fn SetClientMaxspeed(pEdict: *const Edict, fNewMaxspeed: f32) {
    typed(102, tag(pEdict), Some(report::num(fNewMaxspeed)), (), || {
        let Some(c) = client_of_edict(pEdict) else { return };
        active::with_cx(102, (), |cx| cx.set_client_maxspeed(c, fNewMaxspeed));
    })
}

/// `pfnGetPlayerUserId` (`sv_game.c`): the client's `userid`, -1 for a non-client.
unsafe extern "C" fn GetPlayerUserId(e: *mut Edict) -> c_int {
    typed_r(113, tag(e), None, -1, |r| r.to_string(), || {
        let Some(c) = client_of_edict(e) else { return -1 };
        active::with_query!(113, -1, |cx| cx.user_id(c).unwrap_or(-1))
    })
}

/// `pfnGetPlayerAuthId` = `SV_GetClientIDString` (`sv_client.c:796-814`): `""` for a non-client. C returns a static
/// buffer; here the adapter's rotating result buffers.
unsafe extern "C" fn GetPlayerAuthId(e: *mut Edict) -> *const c_char {
    typed(143, tag(e), None, c"".as_ptr(), || {
        let Some(c) = client_of_edict(e) else { return c"".as_ptr() };
        let id = active::with_query!(143, String::new(), |cx| cx.auth_id(c));
        if report::logging() {
            report::fact("r.r", id.clone());
        }
        adapter::with(|a| {
            a.info_values_next = (a.info_values_next + 1) % a.info_values.len();
            let slot = &mut a.info_values[a.info_values_next];
            *slot = CText::new(&id);
            slot.as_ptr()
        })
        .unwrap_or(c"".as_ptr())
    })
}

/// `pfnGetPlayerWONId`: always `(uint)-1` in Xash3D.
unsafe extern "C" fn GetPlayerWONId(e: *mut Edict) -> c_uint {
    counted(117, c_uint::MAX, || {
        let _ = e;
        c_uint::MAX
    })
}

/// `pfnCanSkipPlayer` (`sv_game.c:4367-4375`): false for a non-client, else whether it predicts its weapons.
unsafe extern "C" fn CanSkipPlayer(player: *const Edict) -> c_int {
    typed_r(131, tag(player), None, 0, |r| r.to_string(), || {
        let Some(c) = client_of_edict(player) else { return 0 };
        active::with_query!(131, false, |cx| cx.local_weapons(c)).into()
    })
}

/// `pfnSetFatPVS` / `pfnSetFatPAS` (`sv_game.c:4223-4260`): the engine's fat set around `org` (all visible for a
/// null `org`, as C's `fullvis`) written into the adapter's static buffer for that kind, which is returned; the set
/// is kept beside it for `pfnCheckVisibility`. Read-only: answered during the network frame.
fn set_fat(slot: usize, org: *const f32, kind: csrs_game::SetKind) -> *mut u8 {
    // SAFETY: a vector from the game.
    let o = unsafe { vec3(org) };
    let k = usize::from(kind == csrs_game::SetKind::Pas);
    let buf = adapter::with(|a| if k == 0 { a.fat_pvs.as_ptr() } else { a.fat_pas.as_ptr() }).unwrap_or(ptr::null_mut());
    typed(slot, None, None, buf.cast::<u8>(), || {
        let Some(mut set) = active::with_query!(slot, None, |q| Some(q.fat_set(o.unwrap_or_default(), kind))) else {
            return buf.cast::<u8>();
        };
        if o.is_none() {
            set.0.fill(0xFF);
        }
        let n = set.0.len().min(adapter::FAT_BYTES);
        if report::logging() {
            report::fact("a.org", o.map_or_else(|| "null".into(), report::vec3));
            report::fact("r.bytes", n.to_string());
        }
        adapter::with(|a| {
            // SAFETY: the adapter's own buffer, from its raw allocation; C reads it only after this returns.
            unsafe { ptr::copy_nonoverlapping(set.0.as_ptr(), buf.cast::<u8>(), n) };
            a.fat_sets[k] = Some(set);
        });
        buf.cast::<u8>()
    })
}

unsafe extern "C" fn SetFatPVS(org: *const f32) -> *mut u8 {
    set_fat(124, org, csrs_game::SetKind::Pvs)
}

unsafe extern "C" fn SetFatPAS(org: *const f32) -> *mut u8 {
    set_fat(125, org, csrs_game::SetKind::Pas)
}

/// `pfnCheckVisibility` (`sv_game.c:4297-4350`): 0 for an invalid edict, 1 for no set; otherwise the engine's
/// test against the set the pointer names. The game passes back the buffers `SetFatPVS`/`SetFatPAS` returned; any
/// other pointer is read as a set of the same length (reported as partial).
unsafe extern "C" fn CheckVisibility(ent: *const Edict, pset: *mut u8) -> c_int {
    typed_r(126, tag(ent), None, 0, |r| r.to_string(), || {
        let Some(id) = entity(126, ent) else { return 0 };
        if pset.is_null() {
            return 1;
        }
        let ours = adapter::with(|a| {
            if ptr::eq(pset, a.fat_pvs.as_ptr().cast::<u8>()) {
                Some(0)
            } else if ptr::eq(pset, a.fat_pas.as_ptr().cast::<u8>()) {
                Some(1)
            } else {
                None
            }
        })
        .flatten();
        let set = match ours {
            Some(k) => adapter::with(|a| a.fat_sets[k].take()).flatten(),
            None => {
                report::partial(126, "a set that is not one of SetFatPVS/SetFatPAS's buffers: read as one");
                let n = adapter::with(|a| a.fat_sets[0].as_ref().map_or(0, |s| s.0.len())).unwrap_or(0);
                // SAFETY: the game's set, at least as long as the map's sets (C reads it the same way).
                Some(csrs_game::VisSet(unsafe { core::slice::from_raw_parts(pset, n) }.to_vec()))
            }
        };
        let v = active::with_query!(126, 0, |q| match q.check_visibility(id, set.as_ref()) {
            csrs_game::Visibility::Hidden => 0,
            csrs_game::Visibility::Leaf => 1,
            csrs_game::Visibility::Headnode => 2,
        });
        if let Some(k) = ours {
            adapter::with(|a| a.fat_sets[k] = set);
        }
        v
    })
}

/// `pfnModelIndex` (`sv_game.c:1298-1317`): 0 for a null or empty name; otherwise one leading `\\` or `/` dropped,
/// cut to `MAX_QPATH - 1` bytes, backslashes made slashes (`COM_FixSlashes`), and the precached index found without
/// case; 0 (and C's error line) when it is not precached. Read-only.
unsafe extern "C" fn ModelIndex(m: *const c_char) -> c_int {
    // SAFETY: a C string from the game.
    let name = unsafe { text(3, m) };
    typed_r(3, None, name.clone(), 0, |r| r.to_string(), || {
        let Some(n) = name.as_deref().filter(|n| !n.is_empty()) else { return 0 };
        let n = n.strip_prefix(['\\', '/']).unwrap_or(n);
        let mut cut = n.len().min(63);
        while !n.is_char_boundary(cut) {
            cut -= 1;
        }
        let fixed = n[..cut].replace('\\', "/");
        let i = active::with_query!(3, None, |q| q.model_index(&fixed));
        match i {
            Some(i) => c_int::from(i.0),
            None => {
                report::note(format!("Cannot get index for model {fixed}: not precached"));
                0
            }
        }
    })
}

/// `pfnGetCurrentPlayer` (`sv_game.c`): the 0-based slot of `sv.current_client`, -1 for none. Read-only.
unsafe extern "C" fn GetCurrentPlayer() -> c_int {
    typed_r(130, None, None, -1, |r| r.to_string(), || active::with_query!(130, -1, |q| q.current_client().map_or(-1, |c| c_int::from(c.0))))
}

/// A 1-based player number as a client slot (`iReceiver - 1` in C), if in range.
fn player_number(n: c_int) -> Option<ClientId> {
    let i = usize::try_from(n).ok()?.checked_sub(1)?;
    (i < max_clients()).then_some(ClientId(i as u8))
}

/// `pfnVoice_GetClientListening` (`sv_game.c`): false for numbers out of range.
unsafe extern "C" fn Voice_GetClientListening(iReceiver: c_int, iSender: c_int) -> c_int {
    typed(141, None, None, 0, || {
        voice_facts(iReceiver, iSender, None);
        let (Some(r), Some(s)) = (player_number(iReceiver), player_number(iSender)) else { return voice_answer(0) };
        voice_answer(active::with_query!(141, false, |cx| cx.voice_listening(r, s)).into())
    })
}

/// The voice slots' records as the spy writes them (S4 task 9: ReGameDLL's voice manager runs with players in the
/// game, compared with C): receiver, sender, the bit asked for, and the answer.
fn voice_facts(rx: c_int, tx: c_int, listen: Option<c_int>) {
    if report::logging() {
        report::fact("a.rx", rx.to_string());
        report::fact("a.tx", tx.to_string());
        if let Some(l) = listen {
            report::fact("a.listen", l.to_string());
        }
    }
}

fn voice_answer(r: c_int) -> c_int {
    if report::logging() {
        report::fact("r.r", r.to_string());
    }
    r
}

/// `pfnVoice_SetClientListening` (`sv_game.c`): false for numbers out of range, else the bit set or cleared.
unsafe extern "C" fn Voice_SetClientListening(iReceiver: c_int, iSender: c_int, bListen: c_int) -> c_int {
    typed(142, None, None, 0, || {
        voice_facts(iReceiver, iSender, Some(bListen));
        let (Some(r), Some(s)) = (player_number(iReceiver), player_number(iSender)) else { return voice_answer(0) };
        voice_answer(active::with_cx(142, false, |cx| cx.set_voice_listening(r, s, bListen != 0)).into())
    })
}

/// `pfnCmd_Args` (`common.h:439-444`): the text from the second token on; C's `NULL` when nothing was tokenized is
/// given as `""` (the game would read through it).
unsafe extern "C" fn Cmd_Args() -> *const c_char {
    typed(82, None, None, c"".as_ptr(), || {
        let p = adapter::with(|a| a.cmd_args.as_ref().map(CText::as_ptr)).flatten().unwrap_or(c"".as_ptr());
        cmd_fact(None, p);
        p
    })
}

/// `pfnCmd_Argv` (`common.h:429-437`): `""` out of range.
unsafe extern "C" fn Cmd_Argv(argc: c_int) -> *const c_char {
    typed(83, None, None, c"".as_ptr(), || {
        let p = usize::try_from(argc).ok().and_then(|i| adapter::with(|a| a.cmd_argv.get(i).map(CText::as_ptr)).flatten()).unwrap_or(c"".as_ptr());
        cmd_fact(Some(argc), p);
        p
    })
}

/// `pfnCmd_Argc` (`common.h:423-427`).
unsafe extern "C" fn Cmd_Argc() -> c_int {
    typed(84, None, None, 0, || {
        let n = adapter::with(|a| a.cmd_argv.len() as c_int).unwrap_or(0);
        if report::logging() {
            report::fact("r.r", n.to_string());
        }
        n
    })
}

/// The `Cmd_*` records as the spy writes them (S4 task 9: the game's console commands, compared with C): the index
/// asked, and the text answered (the adapter's own copy, valid until the next command).
fn cmd_fact(i: Option<c_int>, p: *const c_char) {
    if report::logging() {
        if let Some(i) = i {
            report::fact("a.i", i.to_string());
        }
        // SAFETY: a C string the adapter owns (`cmd_argv`, `cmd_args`) or a static empty one.
        report::fact("r.r", unsafe { CStr::from_ptr(p) }.to_string_lossy().into_owned());
    }
}

/// `pfnSetClientKeyValue` (`sv_game.c:3897-3918`): nothing for `localinfo`/`serverinfo` or a number out of range;
/// otherwise the engine's `set_client_key_value` (only a real change, then the userinfo is sent again), and the
/// adapter's copy of the client's buffer, which is what C writes (the game passes `GetInfoKeyBuffer`'s pointer).
unsafe extern "C" fn SetClientKeyValue(clientIndex: c_int, infobuffer: *mut c_char, key: *mut c_char, value: *mut c_char) {
    // SAFETY: C strings from the game.
    let (key, value) = unsafe { (text(109, key), text(109, value)) };
    typed(109, None, key.clone(), (), || {
        let logging = report::logging();
        if logging {
            report::fact("a.val", value.clone().unwrap_or_default());
            report::fact("a.client", clientIndex.to_string());
            // SAFETY: the game's info buffer, a C string (null: none).
            report::fact("a.buf", unsafe { text(109, infobuffer) }.unwrap_or_default());
        }
        set_client_key_value(clientIndex, infobuffer, key, value);
        if logging {
            // The buffer after the call, as the spy records it.
            // SAFETY: as above, after the engine's and the adapter's writes.
            report::fact("r.buf", unsafe { text(109, infobuffer) }.unwrap_or_default());
        }
    })
}

/// [`SetClientKeyValue`]'s work.
fn set_client_key_value(clientIndex: c_int, infobuffer: *mut c_char, key: Option<String>, value: Option<String>) {
    let p = infobuffer as *const c_char;
    if adapter::with(|a| p == a.localinfo.ptr() || p == a.serverinfo.ptr()).unwrap_or(true) {
        return;
    }
    let (Some(c), Some(key), Some(value)) = (player_number(clientIndex), key, value) else { return };
    let own = adapter::with(|a| a.client_info.get(usize::from(c.0)).is_some_and(|b| ptr::eq(b.ptr() as *const c_char, p))).unwrap_or(false);
    if !own {
        report::partial(109, "an info buffer that is not this client's own: only the engine's copy is changed");
    }
    active::with_cx(109, (), |cx| cx.set_client_key_value(c, &key, &value));
    if own {
        adapter::with(|a| {
            let b = &a.client_info[usize::from(c.0)];
            if adapter::info_get(&b.text(), &key) != value {
                b.set(&key, &value);
            }
        });
    }
}

/// `pfnSetKeyValue`: `localinfo` or `serverinfo`; any other buffer is refused in C ("can't set client keys").
unsafe extern "C" fn SetKeyValue(infobuffer: *mut c_char, key: *mut c_char, value: *mut c_char) {
    // SAFETY: C strings from the game.
    let (k, v) = unsafe { (text(108, key), text(108, value)) };
    typed(108, None, k.clone(), (), || {
        let (Some(k), Some(v)) = (k, v) else { return };
        // SAFETY: the game's NUL-terminated info buffer.
        let buf_text = || if infobuffer.is_null() { "null".to_owned() } else { unsafe { c_str_lossy(infobuffer) }.unwrap_or_default() };
        if report::logging() {
            report::fact("a.buf", buf_text());
            report::fact("a.val", v.clone());
        }
        let server = adapter::with(|a| infobuffer == a.serverinfo.ptr()).unwrap_or(false);
        let done = if server {
            // The engine keeps `svs.serverinfo` (it goes out at sign-on); the library's buffer then mirrors it, so
            // `InfoKeyValue` reads back what the engine holds.
            let set = with_cx(108, None, |cx| Some((cx.set_server_info(&k, &v), cx.server_info())));
            set.map(|(ok, text)| {
                adapter::with(|a| a.serverinfo.replace(&text));
                ok
            })
        } else {
            adapter::with(|a| (infobuffer == a.localinfo.ptr()).then(|| a.localinfo.set(&k, &v))).flatten()
        };
        if report::logging() {
            report::fact("r.buf", buf_text());
        }
        match done {
            None => report::bad_arg(108, "an info buffer that is neither localinfo nor serverinfo"),
            Some(false) => report::note(format!("SetKeyValue: \"{k}\" refused or did not fit")),
            Some(true) => {}
        }
    })
}

/// `pfnPrecacheGeneric`.
unsafe extern "C" fn PrecacheGeneric(s: *const c_char) -> c_int {
    // SAFETY: a C string from the game.
    let name = unsafe { text(112, s) };
    typed_r(112, None, name.clone(), 0, |r| r.to_string(), || {
        let Some(name) = name else { return 0 };
        with_cx(112, 0, |cx| match cx.precache_generic(&name) {
            Ok(i) => c_int::from(i),
            Err(e) => {
                report::bad_arg(112, &format!("refused: {e}"));
                0
            }
        })
    })
}

unsafe extern "C" fn IsDedicatedServer() -> c_int {
    typed(115, None, None, 0, || {
        let r = adapter::with(|a| c_int::from(a.config.dedicated)).unwrap_or(0);
        if report::logging() {
            report::fact("r.r", r.to_string());
        }
        r
    })
}

// ---- 122..=140: events, encoders, consistency, commands ----

unsafe extern "C" fn PrecacheEvent(type_: c_int, psz: *const c_char) -> c_ushort {
    // SAFETY: a C string from the game.
    let name = unsafe { text(122, psz) };
    typed_r(122, None, name.clone(), 0, |r| r.to_string(), || {
        if report::logging() {
            report::fact("a.type", type_.to_string());
        }
        let Some(name) = name else { return 0 };
        with_cx(122, 0, |cx| match cx.precache_event(&name) {
            Ok(i) => i,
            Err(e) => {
                report::bad_arg(122, &format!("refused: {e}"));
                0
            }
        })
    })
}

/// `pfnPlaybackEvent` (`SV_PlaybackEventFull`, `sv_game.c:3999-4198`): a null or free invoker is no invoker, as
/// `SV_IsValidEdict` makes it; a null vector is no vector.
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn PlaybackEvent(
    flags: c_int, pInvoker: *const Edict, eventindex: c_ushort, delay: f32, origin: *mut f32, angles: *mut f32, fparam1: f32, fparam2: f32,
    iparam1: c_int, iparam2: c_int, bparam1: c_int, bparam2: c_int,
) {
    // SAFETY: vectors from the game, or null.
    let (origin, angles) = unsafe { (vec3(origin), vec3(angles)) };
    // The record has the spy's shape (`csrs-spy` `ffi_calllog.rs`, slot 123): no main argument, the invoker as a fact.
    typed(123, None, None, (), || {
        if report::logging() {
            // As the spy writes an edict: with its class name (S4 task 9: a player's events, compared with C).
            let inv = active::try_cx(|cx| edict_text(cx, pInvoker)).or_else(|| active::try_query(|q| edict_text(q, pInvoker))).unwrap_or_else(|| tag(pInvoker).map_or_else(|| "null".into(), |(i, s)| format!("{i}.{s}")));
            report::fact("a.flags", flags.to_string());
            report::fact("a.invoker", inv);
            report::fact("a.event", eventindex.to_string());
            report::fact("a.delay", num(delay));
            report::fact("a.org", origin.map_or_else(|| "null".into(), report::vec3));
            report::fact("a.ang", angles.map_or_else(|| "null".into(), report::vec3));
            for (k, v) in [("a.f1", fparam1), ("a.f2", fparam2)] {
                report::fact(k, num(v));
            }
            for (k, v) in [("a.i1", iparam1), ("a.i2", iparam2), ("a.b1", bparam1), ("a.b2", bparam2)] {
                report::fact(k, v.to_string());
            }
        }
        let invoker = if pInvoker.is_null() { None } else { entity(123, pInvoker) };
        let p = EventParams {
            flags, invoker, index: eventindex, delay, origin, angles, fparam1, fparam2, iparam1, iparam2, bparam1, bparam2,
        };
        with_cx(123, (), |cx| cx.playback_event(&p));
    })
}

/// `Delta_AddEncoder`: recorded. The engine's delta tables are native; the game's custom encoders run with the
/// network events (S4 task 6c).
unsafe extern "C" fn DeltaAddEncoder(name: *mut c_char, conditionalencode: Option<unsafe extern "C" fn()>) {
    // SAFETY: a C string from the game.
    let n = unsafe { text(129, name) };
    typed(129, None, n.clone(), (), || {
        report::partial(129, "custom delta encoders are recorded, not called yet (S4 task 6c)");
        if let Some(n) = n {
            adapter::with(|a| a.encoders.push((n, conditionalencode)));
        }
    })
}

/// `pfnForceUnmodified`.
unsafe extern "C" fn ForceUnmodified(type_: c_int, mins: *mut f32, maxs: *mut f32, filename: *const c_char) {
    // SAFETY: vectors and a C string from the game.
    let (mins, maxs, name) = unsafe { (vec3(mins), vec3(maxs), text(138, filename)) };
    typed(138, None, name.clone(), (), || {
        if report::logging() {
            report::fact("a.type", type_.to_string());
            report::fact("a.mins", mins.map_or_else(|| "null".into(), report::vec3));
            report::fact("a.maxs", maxs.map_or_else(|| "null".into(), report::vec3));
        }
        let kind = match type_ {
            0 => ForceType::ExactFile,
            1 => ForceType::ModelSameBounds,
            2 => ForceType::ModelSpecifyBounds,
            3 => ForceType::ModelSpecifyBoundsIfAvail,
            _ => {
                report::bad_arg(138, "unknown FORCE_TYPE");
                return;
            }
        };
        let Some(name) = name else { return };
        with_cx(138, (), |cx| cx.force_unmodified(kind, mins, maxs, &name));
    })
}

/// `Cmd_AddServerCommand`: the name and function kept; the engine's command buffer reaches them through
/// [`crate::CGame`]'s `server_command` and the legacy hooks' nested `ServerCommand` (S4 task 9). A name the game
/// already registered keeps its first function (`Cmd_AddCommandEx` refuses a second, `cmd.c`).
unsafe extern "C" fn AddServerCommand(cmd_name: *const c_char, function: Option<unsafe extern "C" fn()>) {
    // SAFETY: a C string from the game.
    let n = unsafe { text(140, cmd_name) };
    typed(140, None, n.clone(), (), || {
        let Some(n) = n else { return };
        adapter::with(|a| {
            if a.commands.iter().any(|(k, _)| k.eq_ignore_ascii_case(&n)) {
                report::note(format!("AddServerCommand: {n} already defined"));
            } else {
                a.commands.push((n, function));
            }
        });
    })
}

// ---- 103, 104: fake clients (S4 task 9) ----

/// `pfnCreateFakeClient` = `SV_FakeConnect` (`sv_client.c:538-583`): a bot in the first free slot, its userinfo
/// through the game's `ClientUserInfoChanged` (nested); null when the server is full.
unsafe extern "C" fn CreateFakeClient(netname: *const c_char) -> *mut Edict {
    // SAFETY: a C string from the game.
    let name = unsafe { text(103, netname) };
    typed(103, None, name.clone(), ptr::null_mut(), || match with_cx(103, None, |cx| {
        let id = cx.create_fake_client(name.as_deref().unwrap_or(""));
        crate::game::sync_cvars(&*cx);
        id
    }) {
        Some(id) => region::current().ptr(usize::from(id.index())),
        None => ptr::null_mut(),
    })
}

/// `pfnRunPlayerMove` (`sv_game.c:3795-3829`): one command for a fake client, run by the engine inside this call
/// (`SV_RunCmd`), its game events (`CmdStart` ... `CmdEnd`) called back nested. Nothing for an edict that is not a
/// spawned fake client's, as in C.
#[allow(clippy::too_many_arguments)]
unsafe extern "C" fn RunPlayerMove(e: *mut Edict, viewangles: *const f32, fmove: f32, smove: f32, upmove: f32, buttons: c_ushort, impulse: u8, msec: u8) {
    typed(104, tag(e), None, (), || {
        let r = region::current();
        let Some(id) = r.index_of(e).filter(|&i| r.is_valid(i)).and_then(|_| r.id_of(e)) else { return };
        // SAFETY: the game's `const float *` to three floats (null checked).
        let Some(va) = (unsafe { vec3(viewangles) }) else {
            report::bad_arg(104, "null viewangles");
            return;
        };
        if report::logging() {
            report::fact("a.angles", report::vec3(va));
            report::fact("a.move", format!("{} {} {}", num(fmove), num(smove), num(upmove)));
            report::fact("a.buttons", buttons.to_string());
            report::fact("a.impulse", impulse.to_string());
            report::fact("a.msec", msec.to_string());
        }
        let mv = csrs_game::BotMove { viewangles: va, forwardmove: fmove, sidemove: smove, upmove, buttons, impulse, msec };
        with_cx(104, (), |cx| {
            cx.run_player_move(id, &mv);
            crate::game::sync_cvars(&*cx);
        });
    })
}

// ---- 146: file size ----

/// `pfnGetFileSize` = `COM_FileSize` (`FS_FileSize(name, false)`): the size, or -1 for a file the engine cannot open
/// with the name as given (no backslash fixing, unlike `LoadFileForMe`; [`csrs_game::Context::engine_file_size`]).
unsafe extern "C" fn GetFileSize(filename: *const c_char) -> c_int {
    // SAFETY: a C string from the game.
    let name = unsafe { text(146, filename) };
    typed_r(146, None, name.clone(), -1, |r| r.to_string(), || {
        let Some(n) = name else { return -1 };
        with_cx(146, None, |cx| cx.engine_file_size(&n)).map_or(-1, |v| c_int::try_from(v).unwrap_or(c_int::MAX))
    })
}

// ---- 148, 157: career, command line ----

unsafe extern "C" fn IsCareerMatch() -> c_int {
    counted(148, 0, || 0)
}

/// `pfnCheckParm`: the parameter's position on the command line (from 1), 0 if absent; `*ppnext` the argument after
/// it, or null.
unsafe extern "C" fn CheckParm(parm: *mut c_char, ppnext: *mut *mut c_char) -> c_int {
    // SAFETY: a C string from the game.
    let p = unsafe { text(157, parm) };
    typed_r(157, None, p.clone(), 0, |r| r.to_string(), || {
        let (i, next) = adapter::with(|a| {
            let Some(p) = p.as_deref() else { return (0, ptr::null_mut()) };
            match a.argv.iter().position(|s| s.bytes().eq_ignore_ascii_case(p.as_bytes())) {
                Some(k) => (k as c_int + 1, a.argv.get(k + 1).map_or(ptr::null_mut(), |s| s.as_ptr() as *mut c_char)),
                None => (0, ptr::null_mut()),
            }
        })
        .unwrap_or((0, ptr::null_mut()));
        if !ppnext.is_null() {
            // SAFETY: the game's pointer slot.
            unsafe { *ppnext = next };
        }
        i
    })
}

// ---- playermove_t file callbacks (PM_Init's PM_InitTextureTypes) ----

/// `playermove_t::COM_LoadFile` (`COM_LoadFile` → `COM_LoadFileForMe`). Not an engine table slot: not counted there.
pub(crate) unsafe extern "C" fn pm_load_file(path: *mut c_char, _usehunk: c_int, length: *mut c_int) -> *mut u8 {
    guard("pm.COM_LoadFile", ptr::null_mut(), || {
        // SAFETY: a C string from the game.
        let Some(name) = (unsafe { text(95, path) }) else { return ptr::null_mut() };
        if !active::is_active() {
            report::note(format!("pm.COM_LoadFile(\"{name}\") outside any engine call"));
        }
        lend(None, &name, length)
    })
}

/// `playermove_t::COM_FreeFile`.
pub(crate) unsafe extern "C" fn pm_free_file(buffer: *mut c_void) {
    guard("pm.COM_FreeFile", (), || {
        adapter::with(|a| a.lent.remove(&(buffer as usize)));
        if !buffer.is_null() && adapter::with(|a| a.heap.mem.return_file(buffer)) != Some(true) {
            report::note("pm.COM_FreeFile: a buffer the engine did not lend".into());
        }
    })
}

/// `playermove_t::memfgets` = Xash's `Q_memfgets` (`public/crtlib.c:25-45`): null once the offset reaches the end;
/// otherwise the line up to and including `\n` (or the rest), copied as `Q_strncpy(dst, start, min(remaining + 1,
/// dst_size))` does (stopping at a NUL, always terminated), and the offset advanced by the whole line even when the
/// copy was cut short.
pub(crate) unsafe extern "C" fn pm_memfgets(data: *mut u8, data_len: c_int, data_offset: *mut c_int, dst: *mut c_char, dst_size: c_int) -> *mut c_char {
    guard("pm.memfgets", ptr::null_mut(), || {
        if data.is_null() || data_offset.is_null() || dst.is_null() {
            return ptr::null_mut();
        }
        // SAFETY: the game's `int`.
        let off = unsafe { *data_offset };
        if off >= data_len || off < 0 {
            return ptr::null_mut();
        }
        // The buffer must be one this adapter lent (rule 2): its region bounds the read.
        let Some((start, avail)) = adapter::with(|a| a.heap.mem.readable(data as usize + off as usize)).flatten() else {
            report::note("pm.memfgets: a buffer the engine did not lend".into());
            return ptr::null_mut();
        };
        let remaining = (data_len - off) as usize;
        if remaining > avail {
            report::note("pm.memfgets: a length past the lent buffer".into());
            return ptr::null_mut();
        }
        // SAFETY: `remaining` bytes from `start` lie in the lent block.
        let line = unsafe { core::slice::from_raw_parts(start, remaining) };
        let take = line.iter().position(|&b| b == b'\n').map_or(remaining, |n| n + 1);
        let limit = (take + 1).min(usize::try_from(dst_size).unwrap_or(0));
        if limit > 0 {
            let n = line[..limit - 1].iter().position(|&b| b == 0).unwrap_or(limit - 1);
            // SAFETY: the game's buffer of `dst_size` bytes; `n < limit <= dst_size`.
            unsafe {
                ptr::copy_nonoverlapping(line.as_ptr(), dst.cast::<u8>(), n);
                *dst.add(n) = 0;
            }
        }
        // SAFETY: the game's `int`.
        unsafe { *data_offset = off + take as c_int };
        dst
    })
}

// ---- unsupported slots ----

/// The value an unsupported slot returns.
pub trait Zero {
    fn zero() -> Self;
}
macro_rules! zero {
    ($($t:ty = $v:expr),*) => {$( impl Zero for $t { fn zero() -> Self { $v } } )*};
}
zero!(() = (), i32 = 0, u32 = 0, u64 = 0, i64 = 0, u16 = 0, u8 = 0, f32 = 0.0);
impl<T> Zero for *mut T {
    fn zero() -> Self {
        ptr::null_mut()
    }
}
impl<T> Zero for *const T {
    fn zero() -> Self {
        ptr::null()
    }
}

/// An engine function the adapter does not implement (review M1): reported, then the process stops, unless the
/// configuration says to continue (exploration only). With nothing hosted, it stops.
fn unsupported<const N: usize, R: Zero>() -> R {
    unsupported_then::<N, R>(|| {})
}

/// [`unsupported`], running `zero_out` (which writes zeros to the slot's out-parameters) before returning when the
/// configuration says to continue.
fn unsupported_then<const N: usize, R: Zero>(zero_out: impl FnOnce()) -> R {
    typed(N, None, None, R::zero(), || {
        report::unsupported(N);
        match adapter::with(|a| a.config.on_unsupported).unwrap_or_default() {
            OnUnsupported::Continue => {
                zero_out();
                R::zero()
            }
            OnUnsupported::Stop => stop(N),
        }
    })
}

/// The fail-stop: the report line on stderr, then `abort` (no unwinding through C, no return into C with
/// out-parameters unwritten).
fn stop(slot: usize) -> ! {
    eprintln!(
        "csrs-gamedll: the game library called {} (engine slot {slot}), which the adapter does not implement; stopping (Config::on_unsupported is Stop)",
        ENGINE_FUNCS[slot]
    );
    std::process::abort()
}

/// Zeros `n` values at `p` if it is not null.
///
/// # Safety
/// `p` must be null or point at `n` writable values of `T`, for which all-zero bytes are valid.
unsafe fn zero_n<T>(p: *mut T, n: usize) {
    if !p.is_null() {
        // SAFETY: by the caller.
        unsafe { ptr::write_bytes(p, 0, n) };
    }
}

// ---- 4, 14, 31, 74: the slots other maps need (S4 task 6c) ----

/// An edict as the reference log writes it (`csrs-spy`'s `eref`): `index.serial:classname`, `index.serial` with no
/// class name, `index.serial!free` for a free slot, `null` for null; anything else is not a record of the block.
pub(crate) fn edict_text<Q: csrs_game::Query<Store = crate::store::CEdictStore> + ?Sized>(cx: &Q, p: *const Edict) -> String {
    if p.is_null() {
        return "null".into();
    }
    let r = region::current();
    let Some(i) = r.index_of(p) else { return "not-an-edict".into() };
    let serial = r.serial(i).unwrap_or(0);
    if !r.is_valid(i) {
        return format!("{i}.{serial}!free");
    }
    let cls = r.id_of(p).and_then(|id| cx.ent(id)).map(|rec| cx.string_bytes(rec.classname()).into_owned()).unwrap_or_default();
    if cls.is_empty() {
        format!("{i}.{serial}")
    } else {
        format!("{i}.{serial}:{}", String::from_utf8_lossy(&cls))
    }
}

/// `pfnModelFrames` (`sv_game.c:1325-1332`): `model_t::numframes` of the precached model, 1 where `SV_ModelHandle`
/// finds none (an index out of range, 0, or a model the engine could not load).
unsafe extern "C" fn ModelFrames(modelIndex: c_int) -> c_int {
    typed_r(4, None, Some(modelIndex.to_string()), 1, |r| r.to_string(), || {
        let Ok(index) = u16::try_from(modelIndex) else { return 1 };
        active::with_query!(4, 1, |cx| cx.model(csrs_game::ModelIndex(index)).map_or(1, |m| m.frames))
    })
}

/// `SV_FindEntityByString` (`sv_game.c:1467-1515`): the next entity whose string field equals the value, or the world
/// (never null): for an empty value, an unknown field, and no match. The fields the shared record lacks
/// (`globalname`, `noise`..`noise3`) are C fields this adapter cannot search: reported as unsupported, so the
/// server stops (review M1) rather than answer "none" where C might find one.
/// `pfnFindEntityInSphere` (`sv_game.c:1551-1590`): the engine's `find_in_sphere`; an invalid start searches from
/// the beginning (C's `SV_IsValidEdict` check), a null origin is reported (C reads through it). The world for none.
unsafe extern "C" fn FindEntityInSphere(pStartEdict: *mut Edict, org: *const f32, rad: f32) -> *mut Edict {
    // SAFETY: a vector from the game.
    let o = unsafe { vec3(org) };
    let world = region::current().ptr(0);
    typed(16, None, Some(num(rad)), world, || {
        let Some(o) = o else {
            report::bad_arg(16, "a null origin");
            return world;
        };
        let r = region::current();
        let after = if pStartEdict.is_null() { None } else { r.index_of(pStartEdict).filter(|&i| r.is_valid(i)).and_then(|_| r.id_of(pStartEdict)) };
        active::with_query!(16, world, |cx| {
            if report::logging() {
                report::fact("a.start", edict_text(cx, pStartEdict));
                report::fact("a.org", report::vec3(o));
            }
            let p = region::current().ptr_for(cx.find_in_sphere(after, o, rad));
            let p = if p.is_null() { world } else { p };
            report::set_result(open(), edict_text(cx, p));
            p
        })
    })
}

unsafe extern "C" fn FindEntityByString(pEdictStartSearchAfter: *mut Edict, pszField: *const c_char, pszValue: *const c_char) -> *mut Edict {
    // SAFETY: C strings from the game.
    let (field, value) = unsafe {
        (
            (!pszField.is_null()).then(|| CStr::from_ptr(pszField).to_bytes().to_vec()),
            (!pszValue.is_null()).then(|| CStr::from_ptr(pszValue).to_bytes().to_vec()),
        )
    };
    let lossy = |b: &Option<Vec<u8>>| b.as_deref().map_or_else(|| "null".to_owned(), |b| String::from_utf8_lossy(b).into_owned());
    let arg = format!("{} {}", lossy(&field), lossy(&value));
    let world = region::current().ptr(0);
    typed(14, None, Some(arg), world, || {
        let after = if pEdictStartSearchAfter.is_null() {
            None
        } else if let Some(id) = region::current().id_of(pEdictStartSearchAfter) {
            // A free or reused slot keeps its place: the search goes on after its index (`NUM_FOR_EDICT`).
            Some(id)
        } else {
            report::bad_arg(14, "a start edict that is not a record of the engine's block");
            return world;
        };
        let value = value.unwrap_or_default();
        let found = active::with_query!(14, None, |cx| {
            if report::logging() {
                report::fact("a.start", edict_text(cx, pEdictStartSearchAfter));
                report::fact("a.field", lossy(&field));
                report::fact("a.value", String::from_utf8_lossy(&value).into_owned());
            }
            if value.is_empty() {
                return Some(None);
            }
            let name = field.as_deref().unwrap_or_default();
            let Some(f) = csrs_game::StrField::from_name(name) else {
                if [&b"globalname"[..], b"noise", b"noise1", b"noise2", b"noise3"].contains(&name) {
                    return None;
                }
                // `Con_Printf( S_ERROR "FindEntityByString: field %s not a string\n" )`, then the world.
                report::note(format!("FindEntityByString: field {} not a string", String::from_utf8_lossy(name)));
                return Some(None);
            };
            Some(cx.find_by_string(after, f, &value))
        });
        let Some(found) = found else {
            unsupported_then::<14, ()>(|| ());
            return world;
        };
        let p = found.map_or(world, |id| region::current().ptr(usize::from(id.index())));
        if report::logging() {
            let text = active::with_query!(14, String::new(), |cx| edict_text(cx, p));
            report::set_result(open(), text);
        }
        p
    })
}

/// `pfnTraceLine` (`sv_game.c:2097-2105`): `SV_Move` with a point (`fNoMonsters`' low byte is the move type, its high
/// byte `ignore_glass`), `globals->trace_flags` read for `FTRACE_SIMPLEBOX`; the result copied to the globals
/// (`SV_CopyTraceToGlobal`, which clears `trace_flags`) and to the game's `TraceResult` (`SV_ConvertTrace`), a missing
/// hit entity becoming the world.
unsafe extern "C" fn TraceLine(v1: *const f32, v2: *const f32, fNoMonsters: c_int, pentToSkip: *mut Edict, ptr: *mut CTrace) {
    // SAFETY: vectors from the game.
    let (start, end) = unsafe { (vec3(v1), vec3(v2)) };
    let arg = match (start, end) {
        (Some(a), Some(b)) => Some(format!("{} {} {fNoMonsters}", report::vec3(a), report::vec3(b))),
        _ => None,
    };
    typed(31, None, arg, (), || {
        let (Some(start), Some(end)) = (start, end) else {
            // C reads through the null vector and crashes.
            report::bad_arg(31, "a null vector");
            // SAFETY: the game's trace result, if any.
            unsafe { zero_n(ptr, 1) };
            return;
        };
        let skip = if pentToSkip.is_null() { None } else { entity(31, pentToSkip) };
        let ignore = match fNoMonsters & 0xFF {
            1 => csrs_game::IgnoreMonsters::Yes,
            2 => csrs_game::IgnoreMonsters::Missile,
            _ => csrs_game::IgnoreMonsters::No,
        };
        let o = csrs_game::TraceOptions { ignore, skip, simple_box: adapter::trace_flags() & 1 != 0, ignore_glass: fNoMonsters >> 8 != 0 };
        let r = region::current();
        let done = with_cx(31, None, |cx| {
            if report::logging() {
                report::fact("a.nm", fNoMonsters.to_string());
                report::fact("a.skip", edict_text(cx, pentToSkip));
            }
            let t = cx.trace_line(start, end, o);
            let hit = t.hit.map_or(r.ptr(0), |h| r.ptr(usize::from(h.index())));
            if report::logging() {
                trace_facts(cx, &t, hit);
            }
            Some((t, hit))
        });
        let Some((t, hit)) = done else {
            // SAFETY: the game's trace result, if any.
            unsafe { zero_n(ptr, 1) };
            return;
        };
        adapter::copy_trace_to_globals(&t, hit);
        if !ptr.is_null() {
            // SAFETY: the game's `TraceResult` (`SV_ConvertTrace` returns for a null one).
            unsafe {
                ptr.write_unaligned(CTrace {
                    fAllSolid: c_int::from(t.all_solid),
                    fStartSolid: c_int::from(t.start_solid),
                    fInOpen: c_int::from(t.in_open),
                    fInWater: c_int::from(t.in_water),
                    flFraction: t.fraction,
                    vecEndPos: t.end,
                    flPlaneDist: t.plane_dist,
                    vecPlaneNormal: t.plane_normal,
                    pHit: hit,
                    iHitgroup: t.hitgroup,
                })
            };
        }
    })
}

/// A trace result as the reference log's `r.tr` records it.
fn trace_facts(cx: &active::DynCx, t: &csrs_game::TraceResult, hit: *mut Edict) {
    report::fact("r.tr.as", c_int::from(t.all_solid).to_string());
    report::fact("r.tr.ss", c_int::from(t.start_solid).to_string());
    report::fact("r.tr.io", c_int::from(t.in_open).to_string());
    report::fact("r.tr.iw", c_int::from(t.in_water).to_string());
    report::fact("r.tr.fr", num(t.fraction));
    report::fact("r.tr.end", report::vec3(t.end));
    report::fact("r.tr.pd", num(t.plane_dist));
    report::fact("r.tr.pn", report::vec3(t.plane_normal));
    report::fact("r.tr.hit", edict_text(cx, hit));
    report::fact("r.tr.hg", t.hitgroup.to_string());
}

/// `pfnGetModelPtr` (`sv_game.c:3429-3438`): `Mod_StudioExtradata` of the edict's model: the studio data as a
/// dedicated server holds it, the file's first `studiohdr_t::length` bytes (`mod_studio.c:1185-1190`), or null for an
/// invalid edict or a model that is not a loaded studio model. The data is the adapter's ([`crate::cmem`]), one copy
/// per model kept for the process, read by C only.
unsafe extern "C" fn GetModelPtr(pEdict: *mut Edict) -> *mut c_void {
    typed(74, tag(pEdict), None, ptr::null_mut(), || {
        let Some(id) = entity(74, pEdict) else { return ptr::null_mut() };
        let path = with_cx(74, None, |cx| {
            let rec = cx.ent(id)?;
            let mi = rec.modelindex();
            if report::logging() {
                report::fact("a.mi", mi.0.to_string());
                report::fact("a.model", cx.string(rec.model()).into_owned());
            }
            let m = cx.model(mi).filter(|m| m.kind == csrs_game::ModelKind::Studio)?;
            Some(m.path.to_owned())
        });
        // The bytes are read once per model and process, on the first call that names it (the engine already accepted
        // the file as a studio model); later calls find the block. `CBasePlayer::SetAnimation` asks on every
        // `PostThink`, so a read per call cost a quarter of a frame (S4 6c, client_net).
        let p = match path {
            Some(path) => match adapter::with(|a| a.heap.mem.studio_cached(&path)).flatten() {
                Some(p) => p,
                None => {
                    report::studio_read();
                    let data = with_cx(74, None, |cx| cx.load_file(&path).and_then(|b| studio_extradata(&b).map(<[u8]>::to_vec)));
                    adapter::with(|a| a.heap.mem.studio(&path, || data)).unwrap_or(ptr::null_mut())
                }
            },
            None => ptr::null_mut(),
        };
        if report::logging() {
            report::fact("r.ok", u8::from(!p.is_null()).to_string());
        }
        p.cast()
    })
}

/// The part of a studio file `Mod_LoadStudioModel` keeps on a dedicated server: `studiohdr_t::length` bytes from the
/// start (`mod_studio.c:1185-1190`), after the version check (`Mod_SwapStudioModel`, `IDST` version 10) and the
/// header size check (`phdr->length < sizeof( studiohdr_t )`, 244 bytes). `None` where C refuses the model, and where
/// `length` runs past the file (C would read past its buffer).
pub fn studio_extradata(b: &[u8]) -> Option<&[u8]> {
    if b.get(..4)? != b"IDST" || i32::from_le_bytes(b.get(4..8)?.try_into().ok()?) != 10 {
        return None;
    }
    let len = usize::try_from(i32::from_le_bytes(b.get(72..76)?.try_into().ok()?)).ok()?;
    (len >= 244).then(|| b.get(..len)).flatten()
}

/// `pfnStaticDecal` (`sv_game.c:3685-3688`): a permanent decal in the sign-on, written as C's `MSG_Write*` truncate
/// the `int`s (`decalIndex` and `modelIndex` as words, `entityIndex` as a short, its sign deciding the form).
unsafe extern "C" fn StaticDecal(origin: *const f32, decalIndex: c_int, entityIndex: c_int, modelIndex: c_int) {
    // SAFETY: a vector from the game.
    let org = unsafe { vec3(origin) };
    typed(111, None, None, (), || {
        let Some(org) = org else {
            report::bad_arg(111, "a null origin");
            return;
        };
        with_cx(111, (), |cx| cx.static_decal(org, decalIndex as u16, entityIndex, modelIndex as u16));
    })
}

/// `pfnVecToYaw` → `SV_VecToYaw` (`sv_move.c:210-226`): 0 for a null vector or one with no x and y; otherwise the
/// `atan2` of the two floats, which `<tgmath.h>` makes `atan2f` (`public/xash3d_mathlib.h:21`), in degrees in double,
/// truncated to an `int`, then made positive. `csrs_math::atan2f` gives glibc i386's `atan2f` on every target (S4-R R7).
unsafe extern "C" fn VecToYaw(rgflVector: *const f32) -> f32 {
    // SAFETY: a vector from the game.
    let v = unsafe { vec3(rgflVector) };
    typed(9, None, None, 0.0, || {
        if report::logging() {
            report::fact("a.v", v.map_or_else(|| "null".into(), report::vec3));
        }
        let yaw = vec_to_yaw(v);
        if report::logging() {
            report::fact("r.r", num(yaw));
        }
        yaw
    })
}

/// `SV_VecToYaw`, the arithmetic.
/// `VectorAngles` (`public/xash3d_mathlib.c:174-203`) on the values; `None` (a null vector) gives zeros.
pub fn vector_angles(v: Option<Vec3>) -> Vec3 {
    let Some(f) = v else { return [0.0; 3] };
    // `<tgmath.h>` (`public/xash3d_mathlib.h:21`): `atan2` and `sqrt` of floats are `atan2f` and `sqrtf`, and
    // `* 180 / M_PI_F` stays in float (S4 task 9: double here was a float ulp off C).
    let deg = |r: f32| r * 180.0 / core::f32::consts::PI;
    let (pitch, yaw) = if f[1] == 0.0 && f[0] == 0.0 {
        (if f[2] > 0.0 { 90.0 } else { 270.0 }, 0.0)
    } else {
        let mut yaw = deg(csrs_math::atan2f(f[1], f[0]));
        if yaw < 0.0 {
            yaw += 360.0;
        }
        let tmp = (f[0] * f[0] + f[1] * f[1]).sqrt();
        let mut pitch = deg(csrs_math::atan2f(f[2], tmp));
        if pitch < 0.0 {
            pitch += 360.0;
        }
        (pitch, yaw)
    };
    [pitch, yaw, 0.0]
}

pub fn vec_to_yaw(v: Option<Vec3>) -> f32 {
    let Some(v) = v else { return 0.0 };
    if v[1] == 0.0 && v[0] == 0.0 {
        return 0.0;
    }
    let mut yaw = (f64::from(csrs_math::atan2f(v[1], v[0])) * 180.0 / core::f64::consts::PI) as i32 as f32;
    if yaw < 0.0 {
        yaw += 360.0;
    }
    yaw
}

/// `pfnEmitAmbientSound` (`sv_game.c:2072-2089`). A null sample writes nothing (`SV_BuildSoundMsg`'s check); a null
/// position is reported (C writes through it).
unsafe extern "C" fn EmitAmbientSound(ent: *mut Edict, pos: *mut f32, samp: *const c_char, vol: f32, attn: f32, fFlags: c_int, pitch: c_int) {
    // SAFETY: a vector and a C string from the game.
    let (p, sample) = unsafe { (vec3(pos), text(30, samp)) };
    typed(30, tag(ent), None, (), || {
        if report::logging() {
            report::fact("a.pos", p.map_or_else(|| "null".into(), report::vec3));
            report::fact("a.sample", sample.clone().unwrap_or_else(|| "null".into()));
            report::fact("a.vol", num(vol));
            report::fact("a.attn", num(attn));
            report::fact("a.flags", fFlags.to_string());
            report::fact("a.pitch", pitch.to_string());
        }
        let Some(p) = p else {
            report::bad_arg(30, "a null position");
            return;
        };
        let e = if ent.is_null() { None } else { region::current().index_of(ent).and_then(|i| region::current().is_valid(i).then(|| region::current().id_of(ent)).flatten()) };
        with_cx(30, (), |cx| cx.emit_ambient_sound(e, p, sample.as_deref().unwrap_or(""), vol, attn, fFlags, pitch));
    })
}

/// `pfnEmitSound` = `SV_StartSound` (`sv_game.c:2035-2064`): nothing for an invalid edict or a null sample
/// (`SV_BuildSoundMsg`'s check); otherwise the engine's `emit_sound`, which takes the destination from the flags and
/// the channel, and skips the current client for `SND_FILTER_CLIENT`.
unsafe extern "C" fn EmitSound(entity: *mut Edict, channel: c_int, sample: *const c_char, volume: f32, attenuation: f32, fFlags: c_int, pitch: c_int) {
    // SAFETY: a C string from the game.
    let s = unsafe { text(29, sample) };
    typed(29, tag(entity), s.clone(), (), || {
        if report::logging() {
            report::fact("a.ch", channel.to_string());
            report::fact("a.vol", num(volume));
            report::fact("a.attn", num(attenuation));
            report::fact("a.flags", fFlags.to_string());
            report::fact("a.pitch", pitch.to_string());
        }
        let (Some(e), Some(s)) = (if entity.is_null() { None } else { self::entity(29, entity) }, s) else { return };
        with_cx(29, (), |cx| cx.emit_sound(e, channel, &s, volume, attenuation, fFlags, pitch));
    })
}

/// `pfnDropToFloor` (`sv_game.c:1847-1873`): 0 for an invalid edict; otherwise the engine's drop, its trace copied to
/// the globals (`SV_Move` → `SV_CopyTraceToGlobal`, which clears `trace_flags`).
unsafe extern "C" fn DropToFloor(e: *mut Edict) -> c_int {
    typed(26, tag(e), None, 0, || {
        let Some(id) = entity(26, e) else { return 0 };
        let simple_box = adapter::trace_flags() & 1 != 0;
        let r = region::current();
        with_cx(26, 0, |cx| {
            let Some((code, t)) = cx.drop_to_floor(id, simple_box) else { return 0 };
            let hit = t.hit.map_or(r.ptr(0), |h| r.ptr(usize::from(h.index())));
            adapter::copy_trace_to_globals(&t, hit);
            if report::logging() {
                report::fact("r.r", code.to_string());
                if let Some(rec) = cx.ent(id) {
                    let (org, flags, ground) = (rec.origin(), rec.flags().0, rec.groundentity());
                    report::fact("r.org", report::vec3(org));
                    report::fact("r.flags", flags.to_string());
                    report::fact("r.ground", edict_text(cx, r.ptr_for(ground)));
                }
            }
            code
        })
    })
}

/// `pfnFindClientInPVS` (`sv_game.c:1664-1715`): the world for an invalid edict or no client in view.
unsafe extern "C" fn FindClientInPVS(e: *mut Edict) -> *mut Edict {
    let r = region::current();
    typed(17, tag(e), None, r.ptr(0), || {
        let Some(id) = entity(17, e) else { return r.ptr(0) };
        with_cx(17, r.ptr(0), |cx| {
            let found = cx.find_client_in_pvs(id);
            let p = r.ptr_for(found);
            let p = if p.is_null() { r.ptr(0) } else { p };
            report::set_result(open(), edict_text(cx, p));
            p
        })
    })
}

// The slots with out-parameters: their own stubs, so `Continue` leaves no out-parameter unwritten. Signatures as in
// `csrs_abi::tables::EngineFuncs` (from `engine/eiface.h`).
unsafe extern "C" fn TraceToss(_e: *mut Edict, _ign: *mut Edict, ptr: *mut CTrace) {
    // SAFETY: as above.
    unsupported_then::<32, ()>(|| unsafe { zero_n(ptr, 1) })
}
/// `pfnTraceMonsterHull` (`sv_game.c:2141-2160`): `SV_Move` with the entity's own mins and maxs, monster clipping when
/// it has `FL_MONSTERCLIP`, `fNoMonsters` as for `TraceLine`, `globals->trace_flags` read; the result copied to the
/// globals and to the game's `TraceResult`; answers 1 when the move was blocked (`allsolid` or a fraction below 1). For
/// an invalid edict C answers 0 and leaves the result unwritten, as here. The classic hostages walk with it
/// (`dlls/hostage/hostage.cpp:1364-1387`, `hostage_localnav.cpp:429`).
unsafe extern "C" fn TraceMonsterHull(pEdict: *mut Edict, v1: *const f32, v2: *const f32, fNoMonsters: c_int, pentToSkip: *mut Edict, ptr: *mut CTrace) -> c_int {
    // SAFETY: vectors from the game.
    let (start, end) = unsafe { (vec3(v1), vec3(v2)) };
    let arg = match (start, end) {
        (Some(a), Some(b)) => Some(format!("{} {} {fNoMonsters}", report::vec3(a), report::vec3(b))),
        _ => None,
    };
    typed_r(33, tag(pEdict), arg, 0, |r| r.to_string(), || {
        let Some(id) = entity(33, pEdict) else { return 0 };
        let (Some(start), Some(end)) = (start, end) else {
            // C reads through the null vector and crashes.
            report::bad_arg(33, "a null vector");
            // SAFETY: the game's trace result, if any.
            unsafe { zero_n(ptr, 1) };
            return 0;
        };
        let skip = if pentToSkip.is_null() { None } else { entity(33, pentToSkip) };
        let ignore = match fNoMonsters & 0xFF {
            1 => csrs_game::IgnoreMonsters::Yes,
            2 => csrs_game::IgnoreMonsters::Missile,
            _ => csrs_game::IgnoreMonsters::No,
        };
        let o = csrs_game::TraceOptions { ignore, skip, simple_box: adapter::trace_flags() & 1 != 0, ignore_glass: fNoMonsters >> 8 != 0 };
        let r = region::current();
        let done = with_cx(33, None, |cx| {
            let t = cx.trace_monster_hull(id, start, end, o)?;
            let hit = t.hit.map_or(ptr::null_mut(), |h| r.ptr(usize::from(h.index())));
            if report::logging() {
                report::fact("a.skip", edict_text(cx, pentToSkip));
                trace_facts(cx, &t, hit);
            }
            Some((t, hit))
        });
        let Some((t, hit)) = done else { return 0 };
        adapter::copy_trace_to_globals(&t, if hit.is_null() { r.ptr(0) } else { hit });
        if !ptr.is_null() {
            // SAFETY: the game's `TraceResult` (`SV_ConvertTrace` returns for a null one).
            unsafe {
                ptr.write_unaligned(CTrace {
                    fAllSolid: c_int::from(t.all_solid),
                    fStartSolid: c_int::from(t.start_solid),
                    fInOpen: c_int::from(t.in_open),
                    fInWater: c_int::from(t.in_water),
                    flFraction: t.fraction,
                    vecEndPos: t.end,
                    flPlaneDist: t.plane_dist,
                    vecPlaneNormal: t.plane_normal,
                    pHit: hit,
                    iHitgroup: t.hitgroup,
                })
            };
        }
        c_int::from(t.all_solid || t.fraction != 1.0)
    })
}
/// `pfnTraceHull` (`sv_game.c:2130-2139`): `SV_Move` with the world model's clip box for `hullNumber` (out of 0..=3:
/// 0), `fNoMonsters` as for `TraceLine` and `globals->trace_flags` read for `FTRACE_SIMPLEBOX`; `SV_Move` copies the
/// result to the globals (`sv_world.c:1335-1338`, a missing hit entity there becoming the world) and
/// `SV_ConvertTrace` to the game's `TraceResult`. Unlike `TraceLine`, `pHit` stays null when nothing was hit
/// (`PM_InitTrace`; `SV_ClipMoveToEntity` sets it only for a hit, `:940-941`). The knife's swing asks it when the
/// line in front of the player hits nothing (`wpn_knife.cpp:280-296`, `:492`): the second playtest's stop.
unsafe extern "C" fn TraceHull(v1: *const f32, v2: *const f32, fNoMonsters: c_int, hullNumber: c_int, pentToSkip: *mut Edict, ptr: *mut CTrace) {
    // SAFETY: vectors from the game.
    let (start, end) = unsafe { (vec3(v1), vec3(v2)) };
    let arg = match (start, end) {
        (Some(a), Some(b)) => Some(format!("{} {} {fNoMonsters} {hullNumber}", report::vec3(a), report::vec3(b))),
        _ => None,
    };
    typed(34, None, arg, (), || {
        let (Some(start), Some(end)) = (start, end) else {
            // C reads through the null vector and crashes.
            report::bad_arg(34, "a null vector");
            // SAFETY: the game's trace result, if any.
            unsafe { zero_n(ptr, 1) };
            return;
        };
        let skip = if pentToSkip.is_null() { None } else { entity(34, pentToSkip) };
        let ignore = match fNoMonsters & 0xFF {
            1 => csrs_game::IgnoreMonsters::Yes,
            2 => csrs_game::IgnoreMonsters::Missile,
            _ => csrs_game::IgnoreMonsters::No,
        };
        let o = csrs_game::TraceOptions { ignore, skip, simple_box: adapter::trace_flags() & 1 != 0, ignore_glass: fNoMonsters >> 8 != 0 };
        let r = region::current();
        let done = with_cx(34, None, |cx| {
            if report::logging() {
                // The spy's `a.s`/`a.e` are the start and end points (S4-R R4: compared as facts, `c_arg` has no
                // argument column for `TraceHull`).
                report::fact("a.s", report::vec3(start));
                report::fact("a.e", report::vec3(end));
                report::fact("a.nm", fNoMonsters.to_string());
                report::fact("a.hull", hullNumber.to_string());
                report::fact("a.skip", edict_text(cx, pentToSkip));
            }
            let t = cx.trace_hull(start, end, csrs_game::HullKind(hullNumber), o);
            let hit = t.hit.map_or(ptr::null_mut(), |h| r.ptr(usize::from(h.index())));
            if report::logging() {
                trace_facts(cx, &t, hit);
            }
            Some((t, hit))
        });
        let Some((t, hit)) = done else {
            // SAFETY: the game's trace result, if any.
            unsafe { zero_n(ptr, 1) };
            return;
        };
        adapter::copy_trace_to_globals(&t, if hit.is_null() { r.ptr(0) } else { hit });
        if !ptr.is_null() {
            // SAFETY: the game's `TraceResult` (`SV_ConvertTrace` returns for a null one).
            unsafe {
                ptr.write_unaligned(CTrace {
                    fAllSolid: c_int::from(t.all_solid),
                    fStartSolid: c_int::from(t.start_solid),
                    fInOpen: c_int::from(t.in_open),
                    fInWater: c_int::from(t.in_water),
                    flFraction: t.fraction,
                    vecEndPos: t.end,
                    flPlaneDist: t.plane_dist,
                    vecPlaneNormal: t.plane_normal,
                    pHit: hit,
                    iHitgroup: t.hitgroup,
                })
            };
        }
    })
}
/// `pfnTraceModel` (`sv_game.c:2170-2210`, S4-R R2): the world's clipping hull moved against one entity alone
/// ([`csrs_game::Context::trace_model`]). C writes only the game's `TraceResult` (`SV_ConvertTrace`, which clears
/// `globals->trace_flags` when there is a result to write); unlike `TraceHull` it does not copy the trace to the
/// globals. An entity that is not a valid edict leaves everything untouched; a null vector is refused as for the
/// other traces (C would read through it).
unsafe extern "C" fn TraceModel(v1: *const f32, v2: *const f32, hullNumber: c_int, pent: *mut Edict, ptr: *mut CTrace) {
    // SAFETY: vectors from the game.
    let (start, end) = unsafe { (vec3(v1), vec3(v2)) };
    typed(35, None, None, (), || {
        if report::logging() {
            // The spy's keys: `s`, `e` (the points), `hull`, `ent`; the result as `r.tr.*`.
            report::fact("a.s", start.map_or_else(|| "null".into(), report::vec3));
            report::fact("a.e", end.map_or_else(|| "null".into(), report::vec3));
            report::fact("a.hull", hullNumber.to_string());
            let _ = active::try_cx(|cx| report::fact("a.ent", edict_text(cx, pent)));
        }
        let Some(e) = entity(35, pent) else { return };
        let (Some(start), Some(end)) = (start, end) else {
            report::bad_arg(35, "a null vector");
            return;
        };
        let simple_box = adapter::trace_flags() & 1 != 0;
        let r = region::current();
        let done = with_cx(35, None, |cx| {
            let t = cx.trace_model(e, start, end, csrs_game::HullKind(hullNumber), simple_box)?;
            let hit = t.hit.map_or(ptr::null_mut(), |h| r.ptr(usize::from(h.index())));
            if report::logging() {
                trace_facts(cx, &t, hit);
            }
            Some((t, hit))
        });
        let Some((t, hit)) = done else { return };
        if ptr.is_null() {
            return;
        }
        // SAFETY: the game's `TraceResult`.
        unsafe {
            ptr.write_unaligned(CTrace {
                fAllSolid: c_int::from(t.all_solid),
                fStartSolid: c_int::from(t.start_solid),
                fInOpen: c_int::from(t.in_open),
                fInWater: c_int::from(t.in_water),
                flFraction: t.fraction,
                vecEndPos: t.end,
                flPlaneDist: t.plane_dist,
                vecPlaneNormal: t.plane_normal,
                pHit: hit,
                iHitgroup: t.hitgroup,
            })
        };
        adapter::clear_trace_flags();
    })
}
/// `pfnTraceTexture` (`sv_game.c:2219-2225`): NULL for an entity that is not a valid edict (`SV_IsValidEdict`), else
/// `SV_TraceTexture`'s texture name, in the adapter's answer buffer ([`adapter::Adapter::texture_name`]).
/// `pfnNumberOfEntities` (`sv_game.c:3837-3848`, S4-R R2): the entity slots in use ([`csrs_game::Query::number_of_entities`]).
unsafe extern "C" fn NumberOfEntities() -> c_int {
    typed_r(105, None, None, 0, |r| r.to_string(), || {
        active::with_query!(105, 0, |cx| c_int::try_from(cx.number_of_entities()).unwrap_or(c_int::MAX))
    })
}

unsafe extern "C" fn TraceTexture(pTextureEntity: *mut Edict, v1: *const f32, v2: *const f32) -> *const c_char {
    // SAFETY: vectors from the game (null is refused by `vec3`).
    let (a, b) = unsafe { (vec3(v1), vec3(v2)) };
    typed(36, tag(pTextureEntity), None, ptr::null(), || {
        let Some(e) = entity(36, pTextureEntity) else { return ptr::null() };
        let (Some(a), Some(b)) = (a, b) else {
            report::bad_arg(36, "a null vector");
            return ptr::null();
        };
        let name = active::with_cx(36, None, |cx| cx.trace_texture(e, a, b));
        if report::logging() {
            // The spy's keys: `ent`, `s`, `e` (the end point), `r`.
            let _ = active::try_cx(|cx| report::fact("a.ent", edict_text(cx, pTextureEntity)));
            report::fact("a.s", report::vec3(a));
            report::fact("a.e", report::vec3(b));
            report::fact("r.r", name.as_deref().map_or_else(|| "null".into(), |n| String::from_utf8_lossy(n).into_owned()));
        }
        let Some(name) = name else { return ptr::null() };
        adapter::with(|ad| {
            // SAFETY: the adapter's own C memory, alive for the process (rule 7); written only here, between calls
            // into the game.
            let buf = unsafe { &mut *ad.texture_name.as_ptr() };
            buf.fill(0);
            let n = name.len().min(16);
            buf[..n].copy_from_slice(&name[..n]);
            buf.as_ptr() as *const c_char
        })
        .unwrap_or(ptr::null())
    })
}
unsafe extern "C" fn TraceSphere(_v1: *const f32, _v2: *const f32, _no: c_int, _r: f32, _skip: *mut Edict, ptr: *mut CTrace) {
    // SAFETY: as above.
    unsupported_then::<37, ()>(|| unsafe { zero_n(ptr, 1) })
}
unsafe extern "C" fn GetAimVector(_e: *mut Edict, _speed: f32, rgflReturn: *mut f32) {
    // SAFETY: the game's three floats.
    unsupported_then::<38, ()>(|| unsafe { zero_n(rgflReturn, 3) })
}
/// `pfnVecToAngles` = `VectorAngles` (`public/xash3d_mathlib.c:174-203`): pitch and yaw in degrees, made positive,
/// roll 0; straight up or down is pitch 90 or 270. As C under `<tgmath.h>`: `atan2f`, `sqrtf` and float arithmetic
/// throughout ([`vector_angles`]). A null vector clears the output; a null output does nothing.
unsafe extern "C" fn VecToAngles(rgflVectorIn: *const f32, rgflVectorOut: *mut f32) {
    // SAFETY: a vector from the game.
    let v = unsafe { vec3(rgflVectorIn) };
    typed(10, None, None, (), || {
        if rgflVectorOut.is_null() {
            return;
        }
        let a = vector_angles(v);
        if report::logging() {
            report::fact("a.v", v.map_or_else(|| "null".into(), report::vec3));
            report::fact("r.out", report::vec3(a));
        }
        // SAFETY: the game's three floats.
        unsafe { rgflVectorOut.cast::<[f32; 3]>().write_unaligned(a) };
    })
}
unsafe extern "C" fn GetBonePosition(_e: *const Edict, _bone: c_int, origin: *mut f32, angles: *mut f32) {
    // SAFETY: the game's two vectors.
    unsupported_then::<77, ()>(|| unsafe {
        zero_n(origin, 3);
        zero_n(angles, 3);
    })
}
unsafe extern "C" fn GetAttachment(_e: *const Edict, _att: c_int, origin: *mut f32, angles: *mut f32) {
    // SAFETY: as above.
    unsupported_then::<85, ()>(|| unsafe {
        zero_n(origin, 3);
        zero_n(angles, 3);
    })
}
unsafe extern "C" fn CRC32_Init(pulCRC: *mut u32) {
    // SAFETY: the game's CRC.
    unsupported_then::<86, ()>(|| unsafe { zero_n(pulCRC, 1) })
}
unsafe extern "C" fn GetPlayerStats(_e: *const Edict, ping: *mut c_int, packet_loss: *mut c_int) {
    // SAFETY: the game's two ints.
    unsupported_then::<139, ()>(|| unsafe {
        zero_n(ping, 1);
        zero_n(packet_loss, 1);
    })
}

/// A reporting stub for slot `N` of the field's own type.
trait Stub<const N: usize> {
    fn stub() -> Self;
}

macro_rules! stubs {
    ($($f:ident ( $($a:ident),* );)*) => {$(
        #[allow(clippy::too_many_arguments)]
        unsafe extern "C" fn $f<const N: usize, R: Zero, $($a),*>($(_: $a),*) -> R {
            unsupported::<N, R>()
        }
        impl<const N: usize, R: Zero, $($a),*> Stub<N> for Option<unsafe extern "C" fn($($a),*) -> R> {
            fn stub() -> Self {
                Some($f::<N, R, $($a),*>)
            }
        }
    )*};
}
stubs! {
    stub0();
    stub1(A1);
    stub2(A1, A2);
    stub3(A1, A2, A3);
    stub4(A1, A2, A3, A4);
    stub5(A1, A2, A3, A4, A5);
    stub6(A1, A2, A3, A4, A5, A6);
    stub7(A1, A2, A3, A4, A5, A6, A7);
    stub8(A1, A2, A3, A4, A5, A6, A7, A8);
    stub9(A1, A2, A3, A4, A5, A6, A7, A8, A9);
    stub10(A1, A2, A3, A4, A5, A6, A7, A8, A9, A10);
    stub11(A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11);
    stub12(A1, A2, A3, A4, A5, A6, A7, A8, A9, A10, A11, A12);
}

/// The C-variadic slot without a trampoline (`EngineFprintf`): a stub of the fixed arguments. A cdecl callee that
/// ignores the variable arguments is called correctly by a variadic call (the caller owns and pops the argument area,
/// on i386 and on the x86-64 System V ABI alike).
impl<const N: usize> Stub<N> for Option<unsafe extern "C" fn(*mut c_void, *mut c_char, ...)> {
    fn stub() -> Self {
        let f: unsafe extern "C" fn(*mut c_void, *mut c_char) = stub2::<N, (), *mut c_void, *mut c_char>;
        // SAFETY: see above.
        Some(unsafe { core::mem::transmute::<unsafe extern "C" fn(*mut c_void, *mut c_char), unsafe extern "C" fn(*mut c_void, *mut c_char, ...)>(f) })
    }
}

// ---- the table ----

/// Every slot, in table order, by its field: a trampoline where one is given, else the stub. `fill` writes them and
/// marks the trampolines; `FIELDS` repeats the field names so a test can check them against the census names.
macro_rules! table {
    ($($n:literal $field:ident $(= $imp:expr)?),* $(,)?) => {
        fn fill(t: &mut EngineFuncs, implemented: &mut [bool; SLOTS]) {
            $( table!(@one t, implemented, $n, $field $(, $imp)?); )*
        }
        #[cfg(test)]
        const FIELDS: [&str; SLOTS] = [$(stringify!($field)),*];
    };
    (@one $t:ident, $implemented:ident, $n:literal, $field:ident, $imp:expr) => {
        $t.$field = Some($imp);
        $implemented[$n] = true;
    };
    (@one $t:ident, $implemented:ident, $n:literal, $field:ident) => {
        $t.$field = <_ as Stub<$n>>::stub();
    };
}

/// Builds the engine table (zeroed, every slot filled) and which slots have a trampoline.
pub(crate) fn build() -> (CBox<EngineFuncs>, [bool; SLOTS]) {
    let b = CBox::<EngineFuncs>::zeroed();
    let mut implemented = [false; SLOTS];
    // SAFETY: our own zeroed table (all slots `None`), from its raw allocation, not yet given to C.
    fill(unsafe { &mut *b.as_ptr() }, &mut implemented);
    (b, implemented)
}

table! {
    0 pfnPrecacheModel = PrecacheModel, 1 pfnPrecacheSound = PrecacheSound, 2 pfnSetModel = SetModel,
    3 pfnModelIndex = ModelIndex, 4 pfnModelFrames = ModelFrames, 5 pfnSetSize = SetSize, 6 pfnChangeLevel = ChangeLevel, 7 pfnGetSpawnParms,
    8 pfnSaveSpawnParms, 9 pfnVecToYaw = VecToYaw, 10 pfnVecToAngles = VecToAngles, 11 pfnMoveToOrigin, 12 pfnChangeYaw, 13 pfnChangePitch,
    14 pfnFindEntityByString = FindEntityByString, 15 pfnGetEntityIllum, 16 pfnFindEntityInSphere = FindEntityInSphere, 17 pfnFindClientInPVS = FindClientInPVS,
    18 pfnEntitiesInPVS, 19 pfnMakeVectors = MakeVectors, 20 pfnAngleVectors = AngleVectors,
    21 pfnCreateEntity = CreateEntity, 22 pfnRemoveEntity = RemoveEntity, 23 pfnCreateNamedEntity = CreateNamedEntity,
    24 pfnMakeStatic, 25 pfnEntIsOnFloor, 26 pfnDropToFloor = DropToFloor, 27 pfnWalkMove, 28 pfnSetOrigin = SetOrigin,
    29 pfnEmitSound = EmitSound, 30 pfnEmitAmbientSound = EmitAmbientSound, 31 pfnTraceLine = TraceLine, 32 pfnTraceToss = TraceToss, 33 pfnTraceMonsterHull = TraceMonsterHull,
    34 pfnTraceHull = TraceHull, 35 pfnTraceModel = TraceModel, 36 pfnTraceTexture = TraceTexture, 37 pfnTraceSphere = TraceSphere,
    38 pfnGetAimVector = GetAimVector,
    39 pfnServerCommand = ServerCommand, 40 pfnServerExecute = ServerExecute, 41 pfnClientCommand = variadic::client_command(),
    42 pfnParticleEffect, 43 pfnLightStyle = LightStyle, 44 pfnDecalIndex = DecalIndex, 45 pfnPointContents = PointContents,
    46 pfnMessageBegin = MessageBegin, 47 pfnMessageEnd = MessageEnd, 48 pfnWriteByte = WriteByte,
    49 pfnWriteChar = WriteChar, 50 pfnWriteShort = WriteShort, 51 pfnWriteLong = WriteLong,
    52 pfnWriteAngle = WriteAngle, 53 pfnWriteCoord = WriteCoord, 54 pfnWriteString = WriteString,
    55 pfnWriteEntity = WriteEntity, 56 pfnCVarRegister = CVarRegister, 57 pfnCVarGetFloat = CVarGetFloat,
    58 pfnCVarGetString = CVarGetString, 59 pfnCVarSetFloat = CVarSetFloat, 60 pfnCVarSetString = CVarSetString,
    61 pfnAlertMessage = variadic::alert_message(), 62 pfnEngineFprintf,
    63 pfnPvAllocEntPrivateData = PvAllocEntPrivateData, 64 pfnPvEntPrivateData = PvEntPrivateData,
    65 pfnFreeEntPrivateData = FreeEntPrivateData, 66 pfnSzFromIndex = SzFromIndex, 67 pfnAllocString = AllocString,
    68 pfnGetVarsOfEnt = GetVarsOfEnt, 69 pfnPEntityOfEntOffset = PEntityOfEntOffset,
    70 pfnEntOffsetOfPEntity = EntOffsetOfPEntity, 71 pfnIndexOfEdict = IndexOfEdict,
    72 pfnPEntityOfEntIndex = PEntityOfEntIndex, 73 pfnFindEntityByVars = FindEntityByVars, 74 pfnGetModelPtr = GetModelPtr,
    75 pfnRegUserMsg = RegUserMsg, 76 pfnAnimationAutomove, 77 pfnGetBonePosition = GetBonePosition, 78 pfnFunctionFromName,
    79 pfnNameForFunction, 80 pfnClientPrintf, 81 pfnServerPrint = ServerPrint, 82 pfnCmd_Args = Cmd_Args, 83 pfnCmd_Argv = Cmd_Argv,
    84 pfnCmd_Argc = Cmd_Argc, 85 pfnGetAttachment = GetAttachment, 86 pfnCRC32_Init = CRC32_Init, 87 pfnCRC32_ProcessBuffer, 88 pfnCRC32_ProcessByte,
    89 pfnCRC32_Final, 90 pfnRandomLong = RandomLong, 91 pfnRandomFloat = RandomFloat, 92 pfnSetView = SetView,
    93 pfnTime = Time, 94 pfnCrosshairAngle, 95 pfnLoadFileForMe = LoadFileForMe, 96 pfnFreeFile = FreeFile,
    97 pfnEndSection, 98 pfnCompareFileTime, 99 pfnGetGameDir = GetGameDir, 100 pfnCvar_RegisterVariable,
    101 pfnFadeClientVolume, 102 pfnSetClientMaxspeed = SetClientMaxspeed, 103 pfnCreateFakeClient = CreateFakeClient, 104 pfnRunPlayerMove = RunPlayerMove,
    105 pfnNumberOfEntities = NumberOfEntities, 106 pfnGetInfoKeyBuffer = GetInfoKeyBuffer, 107 pfnInfoKeyValue = InfoKeyValue,
    108 pfnSetKeyValue = SetKeyValue, 109 pfnSetClientKeyValue = SetClientKeyValue, 110 pfnIsMapValid = IsMapValid, 111 pfnStaticDecal = StaticDecal,
    112 pfnPrecacheGeneric = PrecacheGeneric, 113 pfnGetPlayerUserId = GetPlayerUserId, 114 pfnBuildSoundMsg,
    115 pfnIsDedicatedServer = IsDedicatedServer, 116 pfnCVarGetPointer = CVarGetPointer, 117 pfnGetPlayerWONId = GetPlayerWONId,
    118 pfnInfo_RemoveKey = Info_RemoveKey, 119 pfnGetPhysicsKeyValue = GetPhysicsKeyValue, 120 pfnSetPhysicsKeyValue = SetPhysicsKeyValue,
    121 pfnGetPhysicsInfoString = GetPhysicsInfoString,
    122 pfnPrecacheEvent = PrecacheEvent, 123 pfnPlaybackEvent = PlaybackEvent, 124 pfnSetFatPVS = SetFatPVS, 125 pfnSetFatPAS = SetFatPAS,
    126 pfnCheckVisibility = CheckVisibility, 127 pfnDeltaSetField, 128 pfnDeltaUnsetField, 129 pfnDeltaAddEncoder = DeltaAddEncoder,
    130 pfnGetCurrentPlayer = GetCurrentPlayer, 131 pfnCanSkipPlayer = CanSkipPlayer, 132 pfnDeltaFindField, 133 pfnDeltaSetFieldByIndex,
    134 pfnDeltaUnsetFieldByIndex, 135 pfnSetGroupMask, 136 pfnCreateInstancedBaseline, 137 pfnCvar_DirectSet = Cvar_DirectSet,
    138 pfnForceUnmodified = ForceUnmodified, 139 pfnGetPlayerStats = GetPlayerStats, 140 pfnAddServerCommand = AddServerCommand,
    141 pfnVoice_GetClientListening = Voice_GetClientListening, 142 pfnVoice_SetClientListening = Voice_SetClientListening, 143 pfnGetPlayerAuthId = GetPlayerAuthId, 144 pfnSequenceGet,
    145 pfnSequencePickSentence, 146 pfnGetFileSize = GetFileSize, 147 pfnGetApproxWavePlayLen = GetApproxWavePlayLen, 148 pfnIsCareerMatch = IsCareerMatch,
    149 pfnGetLocalizedStringLength, 150 pfnRegisterTutorMessageShown, 151 pfnGetTimesTutorMessageShown,
    152 pfnProcessTutorMessageDecayBuffer, 153 pfnConstructTutorMessageDecayBuffer, 154 pfnResetTutorMessageDecayData,
    155 pfnQueryClientCvarValue, 156 pfnQueryClientCvarValue2, 157 pfnCheckParm = CheckParm,
    158 pfnPEntityOfEntIndexAllEntities = PEntityOfEntIndexAllEntities,
}

/// The slots whose entry is an out-parameter stub (reports and stops, or zero-fills), not an implementation.
const OUT_PARAM_STUBS: [usize; 7] = [32, 37, 38, 77, 85, 86, 139];

/// Which slots have a trampoline, for the coverage table.
pub(crate) fn implemented() -> [bool; SLOTS] {
    let mut v = build().1;
    for i in OUT_PARAM_STUBS {
        v[i] = false;
    }
    v
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `Sound_GetApproxWavePlayLen` as `snd_utils.c:85-120` computes it.
    #[test]
    fn approx_wave_play_len_is_cs() {
        let wav = |avg: i32, total: usize| {
            let mut b = vec![0u8; total];
            b[0..4].copy_from_slice(b"RIFF");
            b[8..12].copy_from_slice(b"WAVE");
            b[12..16].copy_from_slice(b"fmt ");
            b[28..32].copy_from_slice(&avg.to_le_bytes());
            b
        };
        // 22,050 bytes a second (8-bit mono 22,050 Hz): 22,178 bytes are 1,000 ms after the 128-byte allowance.
        assert_eq!(approx_wave_play_len(Some(&wav(22_050, 22_178))), 1000);
        assert_eq!(approx_wave_play_len(Some(&wav(500, 628))), 1000, "the formula for rates under 1,000");
        assert_eq!(approx_wave_play_len(None), 0);
        assert_eq!(approx_wave_play_len(Some(&wav(22_050, 35))), 0, "shorter than the header");
        let mut not = wav(22_050, 1000);
        not[12..16].copy_from_slice(b"LIST");
        assert_eq!(approx_wave_play_len(Some(&not)), 0);
    }

    /// `Info_RemoveKey` as `common/infostring.c:230-284` behaves (S4 6e: the map cycle's rules).
    #[test]
    fn info_remove_key_cuts_the_first_pair_whose_key_begins_with_the_name() {
        let run = |s: &str, k: &str| {
            let mut b = s.as_bytes().to_vec();
            b.push(0);
            b.extend_from_slice(b"tail");
            let r = info_remove_key(&mut b, k.as_bytes());
            let n = b.iter().position(|&c| c == 0).unwrap();
            (r, String::from_utf8(b[..n].to_vec()).unwrap())
        };
        assert_eq!(run("\\a\\1\\minplayers\\4\\b\\2", "minplayers"), (true, "\\a\\1\\b\\2".into()));
        assert_eq!(run("\\a\\1\\b\\2", "b"), (true, "\\a\\1".into()));
        assert_eq!(run("\\minplayers\\4\\x\\y", "min"), (true, "\\x\\y".into()), "C compares strlen(key) bytes");
        assert_eq!(run("\\a\\1", "abc"), (false, "\\a\\1".into()));
        assert_eq!(run("\\a\\1", "a\\b"), (false, "\\a\\1".into()), "a key with a backslash is refused");
        assert_eq!(run("a\\1\\b\\2", "a"), (true, "\\b\\2".into()), "no leading backslash");
        assert_eq!(run("", "a"), (false, "".into()));
    }

    #[test]
    fn the_table_follows_the_census_order() {
        assert_eq!(FIELDS, ENGINE_FUNCS, "the table's fields, in order, are the census names");
        let (t, implemented) = build();
        // SAFETY: our own table.
        let t = unsafe { &*t.as_ptr() };
        assert!(t.pfnTraceToss.is_some() && t.pfnEngineFprintf.is_some(), "stubs fill every unimplemented slot");
        assert!(super::implemented()[41], "ClientCommand is implemented (M3 playtest)");
        assert!(super::implemented()[45], "PointContents is implemented (M3: the C4 and grenades)");
        assert!(implemented[67] && implemented[32], "the table marks every non-generic entry");
        assert!(!super::implemented()[32], "an out-parameter stub is not an implementation");
        assert!(super::implemented()[35] && super::implemented()[105], "TraceModel and NumberOfEntities are implemented (S4-R R2)");
        assert!(super::implemented()[34], "TraceHull is implemented (M3: the knife, second playtest)");
        assert!(super::implemented()[31], "TraceLine is implemented (task 6c)");
        assert_eq!(LOG_NAMES[1], "eng.PrecacheSound");
    }

    #[test]
    fn a_stub_in_continue_mode_reports_zero_fills_and_returns_zero() {
        let heap = crate::heap::CHeap::new(4, 64).unwrap();
        let _a = crate::adapter::test_install(heap, crate::Config { on_unsupported: OnUnsupported::Continue, ..crate::Config::default() });
        let (t, _) = build();
        // SAFETY: our own table.
        let t = unsafe { &*t.as_ptr() };
        let before = report::snapshot().unsupported[32];
        // The trace result as plain bytes (so its padding is initialized too), aligned for the C layout, all 0xFF.
        #[repr(C, align(8))]
        struct Buf([u8; core::mem::size_of::<CTrace>()]);
        let mut buf = Buf([0xFF; core::mem::size_of::<CTrace>()]);
        // SAFETY: the stub writes only the trace result, every byte of it, through this pointer.
        unsafe { t.pfnTraceToss.unwrap()(ptr::null_mut(), ptr::null_mut(), buf.0.as_mut_ptr().cast::<CTrace>()) };
        assert!(buf.0.iter().all(|&b| b == 0), "out-parameters zero-filled");
        // SAFETY: the generic stub ignores its arguments.
        let r = unsafe { t.pfnGetEntityIllum.unwrap()(ptr::null_mut()) };
        assert_eq!(r, 0);
        assert_eq!(report::snapshot().unsupported[32], before + 1);
    }

    /// Run in a child process (`abort` cannot be caught): the parent test re-runs this binary with a filter and an
    /// environment variable, and checks it was killed by `SIGABRT` with the report line on stderr. Not under Miri,
    /// which cannot spawn processes.
    #[test]
    #[cfg_attr(miri, ignore = "spawns a process")]
    fn a_stub_stops_the_process_by_default() {
        const CHILD: &str = "CSRS_GAMEDLL_STOP_CHILD";
        if std::env::var_os(CHILD).is_some() {
            let heap = crate::heap::CHeap::new(4, 64).unwrap();
            let _a = crate::adapter::test_install(heap, crate::Config::default());
            let (t, _) = build();
            // SAFETY: our own table; the stub stops before it reads anything.
            unsafe { (*t.as_ptr()).pfnGetEntityIllum.unwrap()(ptr::null_mut()) };
            unreachable!("the stub returned");
        }
        let out = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--exact", "engfuncs::tests::a_stub_stops_the_process_by_default", "--nocapture", "--test-threads=1"])
            .env(CHILD, "1")
            .output()
            .unwrap();
        let err = String::from_utf8_lossy(&out.stderr);
        assert!(!out.status.success(), "the child must not succeed: {err}");
        #[cfg(unix)]
        {
            use std::os::unix::process::ExitStatusExt;
            assert_eq!(out.status.signal(), Some(6), "SIGABRT: {err}");
        }
        assert!(err.contains("pfnGetEntityIllum (engine slot 15)"), "{err}");
    }

    #[test]
    fn a_panic_poisons_and_every_later_entry_is_refused() {
        assert!(!report::is_poisoned());
        let r = guard("test.first", 7, || -> i32 { panic!("boom") });
        assert_eq!(r, 7);
        assert!(report::is_poisoned());
        let mut ran = false;
        assert_eq!(guard("test.second", 1, || {
            ran = true;
            0
        }), 1);
        assert!(!ran, "refused without running");
        assert_eq!(report::snapshot().refused_poisoned, 1);
        let p = std::panic::catch_unwind(report::reraise_if_poisoned).unwrap_err();
        assert_eq!(panic_text(&*p), "boom", "the first panic is re-raised with its payload");
        report::clear_poison();
    }

    #[test]
    fn memfgets_matches_xash() {
        let heap = crate::heap::CHeap::new(4, 64).unwrap();
        let p = heap.mem.lend_file(b"ab\ncdef\ng");
        let mut buf = [0 as c_char; 4];
        let mut off: c_int = 0;
        let ok = crate::adapter::test_install(heap.clone(), crate::Config::default());
        let read = |off: &mut c_int, buf: &mut [c_char; 4]| {
            // SAFETY: a lent buffer, our own offset and line buffer.
            let r = unsafe { pm_memfgets(p, 9, off, buf.as_mut_ptr(), 4) };
            (!r.is_null()).then(|| unsafe { CStr::from_ptr(buf.as_ptr()) }.to_bytes().to_vec())
        };
        assert_eq!(read(&mut off, &mut buf).as_deref(), Some(&b"ab\n"[..]));
        assert_eq!(off, 3);
        // "cdef\n" does not fit: cut to three bytes, but the offset moves past the whole line.
        assert_eq!(read(&mut off, &mut buf).as_deref(), Some(&b"cde"[..]));
        assert_eq!(off, 8);
        assert_eq!(read(&mut off, &mut buf).as_deref(), Some(&b"g"[..]));
        assert_eq!(read(&mut off, &mut buf), None);
        drop(ok);
        assert!(heap.mem.return_file(p.cast()));
    }

    #[test]
    fn engine_vectors_of_a_yaw() {
        let (f, r, u) = engine_angle_vectors([0.0, 90.0, 0.0]);
        assert!(f[0].abs() < 1e-6 && (f[1] - 1.0).abs() < 1e-6);
        assert!((r[0] - 1.0).abs() < 1e-6, "right of +y is +x");
        assert_eq!(u, [0.0, 0.0, 1.0]);
    }
}
