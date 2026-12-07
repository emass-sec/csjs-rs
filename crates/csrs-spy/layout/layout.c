/* SPDX-License-Identifier: GPL-3.0-or-later */
/* i386 offsets the spy's PM_Move recorder relies on, read from the engine's own
 * headers (compiled to LLVM IR only; nothing runs). Output pasted into src/layout.rs. */
#include <stddef.h>
#include "xash3d_types.h"
#include "const.h"
#include "progdefs.h"
#include "edict.h"
#include "eiface.h"
#include "q_client.h"
#include "pmove.h"
#include "pm_defs.h"
#include "com_model.h"
#define S(t) sizeof(t)
#define O(t, f) offsetof(t, f)
const unsigned long layout[] = {
	S(playermove_t), O(playermove_t, numphysent), O(playermove_t, physents), O(playermove_t, nummoveent),
	O(playermove_t, numvisent), O(playermove_t, cmd), O(playermove_t, numtouch), O(playermove_t, physinfo),
	O(playermove_t, movevars), O(playermove_t, player_mins), O(playermove_t, player_maxs),
	O(playermove_t, player_index), O(playermove_t, server), O(playermove_t, time), O(playermove_t, frametime), O(playermove_t, origin), O(playermove_t, angles), O(playermove_t, velocity), O(playermove_t, basevelocity), O(playermove_t, flags), O(playermove_t, usehull), O(playermove_t, onground), O(playermove_t, waterlevel), O(playermove_t, dead), O(playermove_t, movetype), O(playermove_t, friction), O(playermove_t, maxspeed), O(playermove_t, clientmaxspeed),
	O(usercmd_t, msec), O(usercmd_t, viewangles), O(usercmd_t, forwardmove), O(usercmd_t, buttons),
	O(playermove_t, PM_Info_ValueForKey), O(playermove_t, PM_Particle), O(playermove_t, PM_TestPlayerPosition), O(playermove_t, Con_NPrintf), O(playermove_t, Con_DPrintf), O(playermove_t, Con_Printf), O(playermove_t, Sys_FloatTime), O(playermove_t, PM_StuckTouch), O(playermove_t, PM_PointContents), O(playermove_t, PM_TruePointContents), O(playermove_t, PM_HullPointContents), O(playermove_t, PM_PlayerTrace), O(playermove_t, PM_TraceLine), O(playermove_t, RandomLong), O(playermove_t, RandomFloat), O(playermove_t, PM_GetModelType), O(playermove_t, PM_GetModelBounds), O(playermove_t, PM_HullForBsp), O(playermove_t, PM_TraceModel), O(playermove_t, COM_FileSize), O(playermove_t, COM_LoadFile), O(playermove_t, COM_FreeFile), O(playermove_t, memfgets), O(playermove_t, PM_PlaySound), O(playermove_t, PM_TraceTexture), O(playermove_t, PM_PlaybackEventFull), O(playermove_t, PM_PlayerTraceEx), O(playermove_t, PM_TestPlayerPositionEx), O(playermove_t, PM_TraceLineEx), O(playermove_t, PM_TraceSurface), O(playermove_t, runfuncs), O(playermove_t, usehull), O(playermove_t, touchindex), O(playermove_t, visents), O(playermove_t, moveents), O(physent_t, name), O(physent_t, player), O(physent_t, origin), O(physent_t, model), O(physent_t, studiomodel), O(physent_t, mins), O(physent_t, maxs), O(physent_t, info), O(physent_t, angles), O(physent_t, solid), O(physent_t, skin), O(physent_t, rendermode), O(physent_t, frame), O(physent_t, sequence), O(physent_t, controller), O(physent_t, blending), O(physent_t, movetype), O(physent_t, takedamage), O(physent_t, blooddecal), O(physent_t, team), O(physent_t, classnumber), O(physent_t, iuser1), O(physent_t, fuser1), O(physent_t, vuser1), O(model_t, name), O(model_t, type), O(model_t, hulls), O(pmtrace_t, allsolid), O(pmtrace_t, startsolid), O(pmtrace_t, inopen), O(pmtrace_t, inwater), O(pmtrace_t, fraction), O(pmtrace_t, endpos), O(pmtrace_t, plane), O(pmtrace_t, ent), O(pmtrace_t, deltavelocity), O(pmtrace_t, hitgroup),
	O(hull_t, clipnodes16), O(hull_t, planes), O(hull_t, firstclipnode), O(hull_t, lastclipnode), O(hull_t, clip_mins), O(hull_t, clip_maxs),
	S(physent_t), S(model_t), S(hull_t), S(trace_t), S(pmtrace_t), S(pmplane_t),
	O(edict_t, v), O(entvars_t, classname), O(entvars_t, origin), O(entvars_t, velocity), O(entvars_t, basevelocity), O(entvars_t, angles), O(entvars_t, v_angle), O(entvars_t, fixangle), O(entvars_t, movetype), O(entvars_t, flags), O(entvars_t, health), O(entvars_t, waterlevel), O(entvars_t, groundentity), O(entvars_t, absmin), O(entvars_t, absmax), O(entvars_t, model), O(entvars_t, targetname), O(TraceResult, fAllSolid), O(TraceResult, fStartSolid), O(TraceResult, flFraction), O(TraceResult, vecEndPos), O(TraceResult, pHit), O(globalvars_t, time), O(globalvars_t, frametime), O(globalvars_t, mapname), O(playermove_t, bInDuck), O(playermove_t, flTimeStepSound), O(playermove_t, flDuckTime), O(playermove_t, flSwimTime), O(playermove_t, flFallVelocity), O(playermove_t, waterjumptime), O(playermove_t, oldbuttons), O(playermove_t, watertype), O(playermove_t, gravity), O(playermove_t, iuser1), O(playermove_t, spectator), O(playermove_t, punchangle), O(playermove_t, iStepLeft), O(playermove_t, fuser2), O(playermove_t, multiplayer),
	S(edict_t), S(entvars_t), S(TraceResult), S(globalvars_t),
	O(physent_t, info), O(physent_t, player), O(physent_t, solid), O(physent_t, skin), O(physent_t, movetype), O(physent_t, origin), O(playermove_t, basevelocity), O(playermove_t, oldwaterlevel), O(playermove_t, friction), O(playermove_t, dead), O(playermove_t, maxspeed), O(pmtrace_t, plane), O(pmtrace_t, fraction), O(pmtrace_t, endpos),
	S(usercmd_t), S(movevars_t), S(pmtrace_t), S(enginefuncs_t), S(DLL_FUNCTIONS),
};
