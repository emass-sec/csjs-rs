// SPDX-License-Identifier: GPL-3.0-or-later
//! i686 Linux only: the exports the engine calls, the forwarding to the real ReGameDLL, and the hooks.
//!
//! Load chain: engine `-dll <this library>` -> this library -> `cs_server.so` (a `DT_NEEDED` dependency,
//! see build.rs). The real exports are found with `dlsym(RTLD_NEXT, ..)`, which searches the objects
//! after this one, i.e. the dependency. Entity class-name lookups by the engine (`dlsym` on this
//! library's handle) fall through to the dependency because this library does not define them.
//!
//! All engine and game table entries use the C calling convention (caller cleans the stack).
#![allow(clippy::missing_safety_doc)]

use core::ffi::{c_char, c_int, c_void, CStr};
use std::fs::{self, File, OpenOptions};
use std::io::{BufWriter, Write};
use std::path::PathBuf;
use std::sync::Mutex;

use crate::record::{self, pm, Arg, MessageRecorder, PmBefore};

core::arch::global_asm!(include_str!(concat!(env!("OUT_DIR"), "/tramps.s")), options(att_syntax));

extern "C" {
    static mut csrs_spy_counts: [u32; ENGINE_SLOTS];
    static mut csrs_spy_orig: [usize; ENGINE_SLOTS];
    static csrs_spy_tramps: [usize; ENGINE_SLOTS];
    fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
}
const RTLD_NEXT: *mut c_void = -1isize as *mut c_void;

const ENGINE_SLOTS: usize = 159;
const DLL_SLOTS: usize = 50;
const INTERFACE_VERSION: c_int = 140;

// enginefuncs_t slots (src/names.rs, checked by tests/record.rs)
const E_MESSAGE_BEGIN: usize = 46;
const E_MESSAGE_END: usize = 47;
const E_WRITE_BYTE: usize = 48;
const E_WRITE_CHAR: usize = 49;
const E_WRITE_SHORT: usize = 50;
const E_WRITE_LONG: usize = 51;
const E_WRITE_ANGLE: usize = 52;
const E_WRITE_COORD: usize = 53;
const E_WRITE_STRING: usize = 54;
const E_WRITE_ENTITY: usize = 55;
const E_INDEX_OF_EDICT: usize = 71;
const E_REG_USER_MSG: usize = 75;
const E_SERVER_PRINT: usize = 81;
const E_CMD_ARGS: usize = 82;
const E_CMD_ARGV: usize = 83;
const E_CMD_ARGC: usize = 84;
// DLL_FUNCTIONS slots
const D_CLIENT_COMMAND: usize = 19;
const D_PM_INIT: usize = 35;
const D_SERVER_DEACTIVATE: usize = 22;
const D_START_FRAME: usize = 25;
const D_PM_MOVE: usize = 34;

/// Messages kept per name before they are only counted.
const KEEP_PER_NAME: u64 = 2000;
/// Census and buffers are written every this many frames.
const FLUSH_FRAMES: u32 = 100;

/// The table handed to ReGameDLL: trampolines and hooks. It must outlive the game library.
static mut SPY_TABLE: [usize; ENGINE_SLOTS] = [0; ENGINE_SLOTS];
static mut REAL_DLL: [usize; DLL_SLOTS] = [0; DLL_SLOTS];
/// What the engine's `DLL_FUNCTIONS` table holds after wrapping: the spy's hooks, the call log's wrappers,
/// or the real function. The director calls the game through these, as the engine would.
static mut ENTRY_DLL: [usize; DLL_SLOTS] = [0; DLL_SLOTS];
static mut GLOBALS: *const f32 = core::ptr::null();

struct Out {
    dir: PathBuf,
    messages: BufWriter<File>,
    pmove: BufWriter<File>,
    log: BufWriter<File>,
    recorder: MessageRecorder,
    pm_seq: u32,
    frames: u32,
}

static OUT: Mutex<Option<Out>> = Mutex::new(None);

pub(crate) fn now() -> f32 {
    unsafe { if GLOBALS.is_null() { 0.0 } else { *GLOBALS } }
}

/// The engine's `globalvars_t` (null before `GiveFnptrsToDll`).
pub(crate) unsafe fn globals_ptr() -> *const u8 {
    GLOBALS as *const u8
}

pub(crate) unsafe fn orig<F: Copy>(slot: usize) -> F {
    debug_assert_eq!(core::mem::size_of::<F>(), core::mem::size_of::<usize>());
    core::mem::transmute_copy(&csrs_spy_orig[slot])
}

pub(crate) unsafe fn count(slot: usize) {
    csrs_spy_counts[slot] = csrs_spy_counts[slot].wrapping_add(1);
}

pub(crate) unsafe fn real(name: &CStr) -> *mut c_void {
    dlsym(RTLD_NEXT, name.as_ptr())
}

pub(crate) fn server_print(text: &str) {
    unsafe {
        if csrs_spy_orig[E_SERVER_PRINT] == 0 {
            return;
        }
        let line = format!("[csrs-spy] {text}\n\0");
        let f: extern "C" fn(*const c_char) = orig(E_SERVER_PRINT);
        f(line.as_ptr().cast());
    }
}

/// A game-library function by slot, as the engine's table holds it (so the spy's hooks and the call log see
/// the call); the real function when the table was not wrapped.
pub(crate) unsafe fn dll_fn<F: Copy>(slot: usize) -> F {
    debug_assert_eq!(core::mem::size_of::<F>(), core::mem::size_of::<usize>());
    let f = if ENTRY_DLL[slot] != 0 { ENTRY_DLL[slot] } else { REAL_DLL[slot] };
    core::mem::transmute_copy(&f)
}

pub(crate) fn flush_all() {
    with_out(flush);
}

fn with_out(f: impl FnOnce(&mut Out)) {
    if let Ok(mut guard) = OUT.lock() {
        if let Some(out) = guard.as_mut() {
            f(out);
        }
    }
}

fn open_out() -> Result<Out, String> {
    let dir = PathBuf::from(std::env::var("CSRS_SPY_OUT").unwrap_or_else(|_| "/out".into()));
    fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
    let open = |name: &str| -> Result<BufWriter<File>, String> {
        let path = dir.join(name);
        let file = OpenOptions::new().create(true).write(true).truncate(true).open(&path).map_err(|e| format!("{}: {e}", path.display()))?;
        Ok(BufWriter::with_capacity(1 << 20, file))
    };
    let mut pmove = open("pmove.bin")?;
    pmove.write_all(&record::pm_header()).map_err(|e| e.to_string())?;
    crate::ffi_pm::open(&dir)?;
    if crate::ffi_calllog::open(&dir)? {
        server_print("call log on (CSRS_SPY_CALLLOG): calllog.jsonl");
    }
    Ok(Out { messages: open("messages.jsonl")?, pmove, log: open("spy.log")?, dir, recorder: MessageRecorder::new(KEEP_PER_NAME), pm_seq: 0, frames: 0 })
}

fn flush(out: &mut Out) {
    let counts = unsafe { core::ptr::addr_of!(csrs_spy_counts).read() };
    let _ = fs::write(out.dir.join("census.tsv"), record::census_tsv(&counts));
    let mut tsv = String::from("id\tname\tsize\tsent\n");
    for (id, (name, size)) in &out.recorder.user_msgs {
        let sent = out.recorder.counts.get(name).copied().unwrap_or(0);
        tsv.push_str(&format!("{id}\t{name}\t{size}\t{sent}\n"));
    }
    let mut svc: Vec<_> = out.recorder.counts.iter().filter(|(n, _)| n.starts_with("svc_") || n.starts_with("unregistered_")).collect();
    svc.sort();
    for (name, sent) in svc {
        tsv.push_str(&format!("-\t{name}\t-\t{sent}\n"));
    }
    tsv.push_str(&format!("# stray writes outside a message: {}; PM_Move records: {}\n", out.recorder.stray_writes, out.pm_seq));
    let _ = fs::write(out.dir.join("usermsgs.tsv"), tsv);
    let _ = out.messages.flush();
    let _ = out.pmove.flush();
    crate::ffi_pm::flush();
    let _ = out.log.flush();
    crate::ffi_calllog::flush();
}

// ---- engine -> game: exports -------------------------------------------------------------------

#[no_mangle]
pub unsafe extern "C" fn GiveFnptrsToDll(engfuncs: *const usize, globals: *mut c_void) {
    let real_give: Option<unsafe extern "C" fn(*const usize, *mut c_void)> = core::mem::transmute(real(c"GiveFnptrsToDll"));
    for i in 0..ENGINE_SLOTS {
        csrs_spy_orig[i] = *engfuncs.add(i);
        SPY_TABLE[i] = csrs_spy_tramps[i];
    }
    GLOBALS = globals as *const f32;
    let hooks: [(usize, usize); 14] = [
        (E_MESSAGE_BEGIN, h_message_begin as *const () as usize),
        (E_MESSAGE_END, h_message_end as *const () as usize),
        (E_WRITE_BYTE, h_write_byte as *const () as usize),
        (E_WRITE_CHAR, h_write_char as *const () as usize),
        (E_WRITE_SHORT, h_write_short as *const () as usize),
        (E_WRITE_LONG, h_write_long as *const () as usize),
        (E_WRITE_ANGLE, h_write_angle as *const () as usize),
        (E_WRITE_COORD, h_write_coord as *const () as usize),
        (E_WRITE_STRING, h_write_string as *const () as usize),
        (E_WRITE_ENTITY, h_write_entity as *const () as usize),
        (E_REG_USER_MSG, h_reg_user_msg as *const () as usize),
        // Answered by the director during a fake client's command, forwarded otherwise.
        (E_CMD_ARGS, crate::ffi_director::h_cmd_args as *const () as usize),
        (E_CMD_ARGV, crate::ffi_director::h_cmd_argv as *const () as usize),
        (E_CMD_ARGC, crate::ffi_director::h_cmd_argc as *const () as usize),
    ];
    for (slot, f) in hooks {
        SPY_TABLE[slot] = f;
    }
    match open_out() {
        Ok(out) => {
            *OUT.lock().unwrap() = Some(out);
            server_print("loaded: census, user messages and PM_Move recording on");
        }
        Err(e) => server_print(&format!("cannot open the output folder ({e}); forwarding only")),
    }
    crate::ffi_calllog::install(core::ptr::addr_of_mut!(SPY_TABLE) as *mut usize);
    match real_give {
        Some(f) => f(core::ptr::addr_of!(SPY_TABLE).cast(), globals),
        None => server_print("GiveFnptrsToDll not found in the game library (is cs_server.so loaded?)"),
    }
}

#[no_mangle]
pub unsafe extern "C" fn GetEntityAPI2(table: *mut usize, version: *mut c_int) -> c_int {
    let Some(f) = core::mem::transmute::<*mut c_void, Option<unsafe extern "C" fn(*mut usize, *mut c_int) -> c_int>>(real(c"GetEntityAPI2")) else {
        return GetEntityAPI(table, *version);
    };
    let ok = f(table, version);
    if ok != 0 {
        wrap_dll_table(table);
    }
    ok
}

#[no_mangle]
pub unsafe extern "C" fn GetEntityAPI(table: *mut usize, version: c_int) -> c_int {
    let Some(f) = core::mem::transmute::<*mut c_void, Option<unsafe extern "C" fn(*mut usize, c_int) -> c_int>>(real(c"GetEntityAPI")) else {
        server_print("neither GetEntityAPI2 nor GetEntityAPI found in the game library");
        return 0;
    };
    let ok = f(table, version);
    if ok != 0 && version == INTERFACE_VERSION {
        wrap_dll_table(table);
    }
    ok
}

/// `NEW_DLL_FUNCTIONS`: forwarded to the game library; wrapped only when the call log is on. Without this
/// export the engine's lookup reaches the game library directly (the result is the same table).
#[no_mangle]
pub unsafe extern "C" fn GetNewDLLFunctions(table: *mut usize, version: *mut c_int) -> c_int {
    let Some(f) = core::mem::transmute::<*mut c_void, Option<unsafe extern "C" fn(*mut usize, *mut c_int) -> c_int>>(real(c"GetNewDLLFunctions")) else {
        return 0;
    };
    let ok = f(table, version);
    if ok != 0 {
        crate::ffi_calllog::wrap_new(table);
    }
    ok
}

unsafe fn wrap_dll_table(table: *mut usize) {
    // Indexing, not `iter_mut`: a reference to a `static mut` is what the index avoids.
    #[allow(clippy::needless_range_loop)]
    for i in 0..DLL_SLOTS {
        REAL_DLL[i] = *table.add(i);
    }
    if REAL_DLL[D_PM_MOVE] != 0 {
        *table.add(D_PM_MOVE) = h_pm_move as *const () as usize;
    }
    if REAL_DLL[D_START_FRAME] != 0 {
        *table.add(D_START_FRAME) = h_start_frame as *const () as usize;
    }
    if REAL_DLL[D_SERVER_DEACTIVATE] != 0 {
        *table.add(D_SERVER_DEACTIVATE) = h_server_deactivate as *const () as usize;
    }
    if REAL_DLL[D_PM_INIT] != 0 {
        *table.add(D_PM_INIT) = h_pm_init as *const () as usize;
    }
    if REAL_DLL[D_CLIENT_COMMAND] != 0 {
        *table.add(D_CLIENT_COMMAND) = h_client_command as *const () as usize;
    }
    crate::ffi_calllog::wrap_dll(table);
    #[allow(clippy::needless_range_loop)]
    for i in 0..DLL_SLOTS {
        ENTRY_DLL[i] = *table.add(i);
    }
    let state = crate::ffi_pm::find_game_state(|name| real(name));
    server_print(&format!("game table wrapped (PM_Init, PM_Move, ClientCommand, StartFrame, ServerDeactivate); {state}"));
}

// ---- game -> engine: message hooks -------------------------------------------------------------

unsafe extern "C" fn h_reg_user_msg(name: *const c_char, size: c_int) -> c_int {
    count(E_REG_USER_MSG);
    let id = orig::<extern "C" fn(*const c_char, c_int) -> c_int>(E_REG_USER_MSG)(name, size);
    if !name.is_null() {
        let n = CStr::from_ptr(name).to_string_lossy().into_owned();
        with_out(|o| o.recorder.register(id, &n, size));
        crate::ffi_calllog::reg_user_msg(CStr::from_ptr(name).to_bytes(), size, id);
    }
    id
}

unsafe extern "C" fn h_message_begin(dest: c_int, msg_type: c_int, origin: *const f32, ed: *mut c_void) {
    count(E_MESSAGE_BEGIN);
    let target = if ed.is_null() { -1 } else { orig::<extern "C" fn(*mut c_void) -> c_int>(E_INDEX_OF_EDICT)(ed) };
    let o = if origin.is_null() { None } else { Some([*origin, *origin.add(1), *origin.add(2)]) };
    let mut name = None;
    with_out(|out| {
        out.recorder.begin(now(), dest, msg_type, o, target);
        name = Some(out.recorder.name_of(msg_type));
    });
    if let Some(n) = name {
        crate::ffi_calllog::message_begin(dest, msg_type, &n, o, target);
    }
    orig::<extern "C" fn(c_int, c_int, *const f32, *mut c_void)>(E_MESSAGE_BEGIN)(dest, msg_type, origin, ed);
}

unsafe extern "C" fn h_message_end() {
    count(E_MESSAGE_END);
    let mut logged = None;
    with_out(|out| {
        if crate::ffi_calllog::on() {
            logged = out.recorder.current().map(|m| (m.name.clone(), record::args_json(&m.args)));
        }
        if let Some(m) = out.recorder.end() {
            let _ = writeln!(out.messages, "{}", m.to_json());
        }
    });
    if let Some((name, args)) = logged {
        crate::ffi_calllog::message_end(&name, &args);
    }
    orig::<extern "C" fn()>(E_MESSAGE_END)();
}

macro_rules! write_int_hook {
    ($name:ident, $slot:expr, $variant:ident) => {
        unsafe extern "C" fn $name(v: c_int) {
            count($slot);
            with_out(|out| out.recorder.write(Arg::$variant(v)));
            orig::<extern "C" fn(c_int)>($slot)(v);
        }
    };
}
write_int_hook!(h_write_byte, E_WRITE_BYTE, Byte);
write_int_hook!(h_write_char, E_WRITE_CHAR, Char);
write_int_hook!(h_write_short, E_WRITE_SHORT, Short);
write_int_hook!(h_write_long, E_WRITE_LONG, Long);
write_int_hook!(h_write_entity, E_WRITE_ENTITY, Entity);

unsafe extern "C" fn h_write_angle(v: f32) {
    count(E_WRITE_ANGLE);
    with_out(|out| out.recorder.write(Arg::Angle(v)));
    orig::<extern "C" fn(f32)>(E_WRITE_ANGLE)(v);
}

unsafe extern "C" fn h_write_coord(v: f32) {
    count(E_WRITE_COORD);
    with_out(|out| out.recorder.write(Arg::Coord(v)));
    orig::<extern "C" fn(f32)>(E_WRITE_COORD)(v);
}

unsafe extern "C" fn h_write_string(s: *const c_char) {
    count(E_WRITE_STRING);
    let bytes = if s.is_null() { Vec::new() } else { CStr::from_ptr(s).to_bytes().to_vec() };
    with_out(|out| out.recorder.write(Arg::Str(bytes)));
    orig::<extern "C" fn(*const c_char)>(E_WRITE_STRING)(s);
}

// ---- engine -> game: wrapped DLL functions -----------------------------------------------------

unsafe extern "C" fn h_pm_move(ppmove: *mut u8, server: c_int) {
    let real: extern "C" fn(*mut u8, c_int) = core::mem::transmute(REAL_DLL[D_PM_MOVE]);
    if ppmove.is_null() {
        return real(ppmove, server);
    }
    let read_i32 = |off: usize| core::ptr::read_unaligned(ppmove.add(off) as *const i32);
    let mut before = PmBefore {
        head: [0; pm::HEAD],
        cmd: [0; pm::CMD_SIZE],
        nummoveent: read_i32(pm::NUMMOVEENT),
        numvisent: read_i32(pm::NUMVISENT),
        physinfo: [0; pm::PHYSINFO_SIZE],
        movevars: [0; pm::MOVEVARS_SIZE],
        hulls: [0; pm::HULLS_SIZE],
    };
    core::ptr::copy_nonoverlapping(ppmove, before.head.as_mut_ptr(), pm::HEAD);
    core::ptr::copy_nonoverlapping(ppmove.add(pm::CMD), before.cmd.as_mut_ptr(), pm::CMD_SIZE);
    core::ptr::copy_nonoverlapping(ppmove.add(pm::PHYSINFO), before.physinfo.as_mut_ptr(), pm::PHYSINFO_SIZE);
    core::ptr::copy_nonoverlapping(ppmove.add(pm::PLAYER_MINS), before.hulls.as_mut_ptr(), pm::HULLS_SIZE);
    let movevars = core::ptr::read_unaligned(ppmove.add(pm::MOVEVARS_PTR) as *const *const u8);
    if !movevars.is_null() {
        core::ptr::copy_nonoverlapping(movevars, before.movevars.as_mut_ptr(), pm::MOVEVARS_SIZE);
    }

    crate::ffi_pm::record_call(ppmove, 1, server, now(), || real(ppmove, server));

    let mut after = [0u8; pm::HEAD];
    core::ptr::copy_nonoverlapping(ppmove, after.as_mut_ptr(), pm::HEAD);
    let numtouch = read_i32(pm::NUMTOUCH);
    with_out(|out| {
        let rec = record::pm_record(out.pm_seq, server, now(), &before, &after, numtouch);
        if out.pmove.write_all(&rec).is_ok() {
            out.pm_seq += 1;
        }
    });
}

unsafe extern "C" fn h_pm_init(ppmove: *mut u8) {
    let real: extern "C" fn(*mut u8) = core::mem::transmute(REAL_DLL[D_PM_INIT]);
    crate::ffi_pm::record_call(ppmove, 0, -1, now(), || real(ppmove));
}

/// Records the command line (format v2 CLIENT_COMMAND) before the game handles it. The engine's
/// argument buffer is read through the original Cmd_Argv/Cmd_Args, so the census is unaffected.
unsafe extern "C" fn h_client_command(ed: *mut c_void) {
    let real: extern "C" fn(*mut c_void) = core::mem::transmute(REAL_DLL[D_CLIENT_COMMAND]);
    if csrs_spy_orig[E_CMD_ARGV] != 0 && csrs_spy_orig[E_CMD_ARGS] != 0 {
        // Read without counting: the census counts only the game's own calls.
        let mut line = cbytes(crate::ffi_director::argv_uncounted(0));
        let rest = cbytes(crate::ffi_director::args_uncounted());
        if !rest.is_empty() {
            line.push(b' ');
            line.extend_from_slice(&rest);
        }
        let index = if ed.is_null() { -1 } else { orig::<extern "C" fn(*mut c_void) -> c_int>(E_INDEX_OF_EDICT)(ed) };
        crate::ffi_pm::client_command(index, now(), &line);
    }
    real(ed);
}

/// A client command for `ed` through the engine's table entry (the spy's hook, and the call log's wrapper
/// when it is on), as the engine would run it.
pub(crate) unsafe fn h_client_command_pub(ed: *mut c_void) {
    dll_fn::<unsafe extern "C" fn(*mut c_void)>(D_CLIENT_COMMAND)(ed)
}

unsafe fn cbytes(p: *const c_char) -> Vec<u8> {
    if p.is_null() { Vec::new() } else { CStr::from_ptr(p).to_bytes().to_vec() }
}

unsafe extern "C" fn h_start_frame() {
    let real: extern "C" fn() = core::mem::transmute(REAL_DLL[D_START_FRAME]);
    let frametime = if GLOBALS.is_null() { 0.0 } else { *GLOBALS.add(1) };
    crate::ffi_mdump::start_frame();
    crate::ffi_calllog::frame(now(), frametime);
    crate::ffi_calllog::start_frame(|| real());
    crate::ffi_director::frame(now(), GLOBALS);
    with_out(|out| {
        out.frames = out.frames.wrapping_add(1);
        if out.frames % FLUSH_FRAMES == 0 {
            flush(out);
        }
    });
}

unsafe extern "C" fn h_server_deactivate() {
    let real: extern "C" fn() = core::mem::transmute(REAL_DLL[D_SERVER_DEACTIVATE]);
    real();
    with_out(|out| {
        let _ = writeln!(out.log, "ServerDeactivate at t={:?}, {} PM_Move records", now(), out.pm_seq);
        flush(out);
    });
}
