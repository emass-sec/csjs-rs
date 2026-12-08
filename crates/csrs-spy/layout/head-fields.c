/* SPDX-License-Identifier: GPL-3.0-or-later */
/* Checks the playermove_t field table in src/compare.rs (HEAD_FIELDS) against the engine headers,
 * plus the edict and globals offsets src/bin/pm-replay.rs uses. Compile-only: gcc -m32 -fsyntax-only. */
#include <stddef.h>
#include "xash3d_types.h"
#include "const.h"
#include "progdefs.h"
#include "edict.h"
#include "eiface.h"
#include "q_client.h"
#include "pmove.h"
#include "pm_defs.h"
#define A(t, f, o) _Static_assert(offsetof(t, f) == o, #t "." #f)
A(playermove_t, player_index, 0);
A(playermove_t, server, 4);
A(playermove_t, multiplayer, 8);
A(playermove_t, time, 12);
A(playermove_t, frametime, 16);
A(playermove_t, forward, 20);
A(playermove_t, right, 32);
A(playermove_t, up, 44);
A(playermove_t, origin, 56);
A(playermove_t, angles, 68);
A(playermove_t, oldangles, 80);
A(playermove_t, velocity, 92);
A(playermove_t, movedir, 104);
A(playermove_t, basevelocity, 116);
A(playermove_t, view_ofs, 128);
A(playermove_t, flDuckTime, 140);
A(playermove_t, bInDuck, 144);
A(playermove_t, flTimeStepSound, 148);
A(playermove_t, iStepLeft, 152);
A(playermove_t, flFallVelocity, 156);
A(playermove_t, punchangle, 160);
A(playermove_t, flSwimTime, 172);
A(playermove_t, flNextPrimaryAttack, 176);
A(playermove_t, effects, 180);
A(playermove_t, flags, 184);
A(playermove_t, usehull, 188);
A(playermove_t, gravity, 192);
A(playermove_t, friction, 196);
A(playermove_t, oldbuttons, 200);
A(playermove_t, waterjumptime, 204);
A(playermove_t, dead, 208);
A(playermove_t, deadflag, 212);
A(playermove_t, spectator, 216);
A(playermove_t, movetype, 220);
A(playermove_t, onground, 224);
A(playermove_t, waterlevel, 228);
A(playermove_t, watertype, 232);
A(playermove_t, oldwaterlevel, 236);
A(playermove_t, sztexturename, 240);
A(playermove_t, chtexturetype, 496);
A(playermove_t, maxspeed, 500);
A(playermove_t, clientmaxspeed, 504);
A(playermove_t, iuser1, 508);
A(playermove_t, iuser2, 512);
A(playermove_t, iuser3, 516);
A(playermove_t, iuser4, 520);
A(playermove_t, fuser1, 524);
A(playermove_t, fuser2, 528);
A(playermove_t, fuser3, 532);
A(playermove_t, fuser4, 536);
A(playermove_t, vuser1, 540);
A(playermove_t, vuser2, 552);
A(playermove_t, vuser3, 564);
A(playermove_t, vuser4, 576);
A(playermove_t, numphysent, 588);
A(playermove_t, physents, 592);
A(edict_t, free, 0);
A(edict_t, pvPrivateData, 124);
A(globalvars_t, maxClients, 144);
A(physent_t, model, 48);
A(physent_t, studiomodel, 52);
A(physent_t, info, 80);
int csrs_head_fields_ok;
