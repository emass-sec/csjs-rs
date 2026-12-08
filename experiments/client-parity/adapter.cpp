// SPDX-License-Identifier: GPL-3.0-or-later
// Presents the browser client's movement code (cs16-client pm_shared/*.cpp, compiled unchanged)
// to pm-replay as if it were a game library: GiveFnptrsToDll is accepted and ignored, and
// GetEntityAPI fills only the three movement slots of DLL_FUNCTIONS (indices from
// crates/csrs-spy/src/names.rs: pfnPM_Move 34, pfnPM_Init 35, pfnPM_FindTextureType 36).
// The client's own entry points (HUD_PlayerMove, HUD_PlayerMoveInit in cl_dll) call exactly
// these functions. pm-replay finds the client's global rgStuckLast by name, as for ReGameDLL.
struct playermove_s;
void PM_Move(playermove_s *ppmove, int server);
void PM_Init(playermove_s *ppmove);
char PM_FindTextureType(char *name);

#if defined(__EMSCRIPTEN__)
#define EXPORT extern "C" __attribute__((used))
#else
#define EXPORT extern "C" __attribute__((visibility("default")))
#endif

EXPORT void GiveFnptrsToDll(void *, void *) {}

EXPORT int GetEntityAPI(void **table, int version) {
	if (version != 140)
		return 0;
	table[34] = (void *)&PM_Move;
	table[35] = (void *)&PM_Init;
	table[36] = (void *)&PM_FindTextureType;
	return 1;
}
