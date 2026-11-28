/* SPDX-License-Identifier: GPL-3.0-or-later */
/* Throwaway experiment: sizes and selected offsets of the engine <-> game
 * interface structs on several targets. Compiled to LLVM IR only; the numbers
 * are read from the constant initialiser, so nothing has to run. */
#include <stddef.h>
#include "xash3d_types.h"
#include "const.h"
#include "progdefs.h"
#include "edict.h"
#include "eiface.h"
#include "q_client.h"
#include "pmove.h"
#include "pm_defs.h"
#include "entity_state.h"
#include "weaponinfo.h"
#include "physint.h"

#define S(t) sizeof(t)
#define O(t, f) offsetof(t, f)
const unsigned long layout[] = {
	S(edict_t), O(edict_t, pvPrivateData), O(edict_t, v),
	S(entvars_t), O(entvars_t, origin), O(entvars_t, ltime), O(entvars_t, pContainingEntity), O(entvars_t, euser4),
	S(globalvars_t), O(globalvars_t, time), O(globalvars_t, pStringBase),
	S(playermove_t), O(playermove_t, physents), O(playermove_t, cmd), O(playermove_t, movevars), O(playermove_t, PM_Info_ValueForKey),
	S(physent_t), S(usercmd_t), S(entity_state_t), S(clientdata_t), S(weapon_data_t),
	S(KeyValueData), S(TraceResult), S(enginefuncs_t), S(DLL_FUNCTIONS), S(NEW_DLL_FUNCTIONS), S(physics_interface_t),
};
