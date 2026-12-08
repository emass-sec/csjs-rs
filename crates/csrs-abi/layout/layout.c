// SPDX-License-Identifier: GPL-3.0-or-later
// Compiled only for its record layouts (clang -fdump-record-layouts), never run. Includes the
// engine's own interface headers from a read-only mount; see run.sh.
#include <stddef.h>
#include "xash3d_types.h"
#include "const.h"
#include "cvardef.h"
#include "progdefs.h"
#include "edict.h"
#include "eiface.h"
#include "q_client.h"
#include "pmove.h"
#include "pm_defs.h"
#include "entity_state.h"
#include "weaponinfo.h"
#include "physint.h"

// One object of each type, so every record is laid out and dumped.
edict_t a1; entvars_t a2; globalvars_t a3; KeyValueData a4; TraceResult a5; struct cvar_s a6;
entity_state_t a7; clientdata_t a8; weapon_data_t a9; usercmd_t a10; enginefuncs_t a11;
DLL_FUNCTIONS a12; NEW_DLL_FUNCTIONS a13; physics_interface_t a14; playermove_t a15;
physent_t a16; pmtrace_t a17; movevars_t a18; color24 a19;

// Constants re-checked against crates/csrs-abi/src/consts.rs (name, value).
#define C(x) { #x, (long)(x) }
struct { const char *name; long value; } consts[] = {
  C(FL_CLIENT), C(FL_GODMODE), C(FL_NOTARGET), C(FL_SKIPLOCALHOST), C(FL_ONGROUND), C(FL_FAKECLIENT),
  C(FL_DUCKING), C(FL_PROXY), C(FL_SPECTATOR), C(FL_CUSTOMENTITY), C(FL_KILLME),
  C(MOVETYPE_NONE), C(MOVETYPE_WALK), C(MOVETYPE_FLY), C(MOVETYPE_TOSS), C(MOVETYPE_PUSH), C(MOVETYPE_NOCLIP),
  C(SOLID_NOT), C(SOLID_TRIGGER), C(SOLID_BBOX), C(SOLID_SLIDEBOX), C(SOLID_BSP), C(DEAD_NO),
  C(EF_NOINTERP), C(EF_NODRAW), C(ENTITY_NORMAL), C(ENTITY_BEAM), C(EFLAG_SLERP),
  C(MSG_BROADCAST), C(MSG_ONE), C(MSG_ALL), C(MSG_INIT), C(MSG_PVS), C(MSG_ONE_UNRELIABLE),
  C(FCVAR_ARCHIVE), C(FCVAR_SERVER), C(FCVAR_EXTDLL), C(FCVAR_PROTECTED),
  C(at_notice), C(at_console), C(at_aiconsole), C(at_warning), C(at_error), C(at_logged),
  C(INTERFACE_VERSION), C(NEW_DLL_FUNCTIONS_VERSION), C(SV_PHYSICS_INTERFACE_VERSION), C(MAX_PHYSENTS),
  C(MAX_MOVEENTS), C(MAX_PHYSINFO_STRING),
};
