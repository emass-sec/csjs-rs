// SPDX-License-Identifier: GPL-3.0-or-later
// S4-R R3: a command-line driver for the engine's own lag compensation. It includes the unmodified
// engine/server/sv_pmove.c (read-only from the fork) to reach its static SV_SetupMoveInterpolant and
// SV_RestoreMoveInterpolant, and defines only the state and the few functions they use. Everything else in
// sv_pmove.c is dropped by the linker (--gc-sections). Floats travel as their bit patterns, in hex.
//
// Input, one scene per block (whitespace separated; f = float bits, d = double bits, all hex):
//   S maxclients me latency:f lerp_msec next_messageinterval:d realtime:d maxunlag:f unlagpush:f unlag:f lc nframes
//   P spawned origin:3f absmin:3f absmax:3f                  (maxclients lines, client 0 first)
//   F senttime:d nstates { number origin:3f health effects }  (nframes lines, the newest sent first)
//   M k origin:3f                                            (zero or more: the game moved player k meanwhile)
//   E
// Output per scene:
//   U has_update
//   I k active moving firstframe nointerp mins:3f maxs:3f curpos:3f oldpos:3f newpos:3f finalpos:3f   (per client)
//   A k origin:3f   (after the setup)    R k origin:3f   (after the restore)
//   .
#include "sv_pmove.c"

server_static_t svs;
server_t sv;
svgame_static_t svgame;
host_parm_t host;
int SV_UPDATE_BACKUP = 64;
convar_t sv_unlag, sv_maxunlag, sv_unlagpush;

void SV_LinkEdict( edict_t *ent, qboolean touch_triggers ) { (void)ent; (void)touch_triggers; }
void Cvar_DirectSet( convar_t *var, const char *value ) { var->value = Q_atof( value ); }
static int allow_lag( void ) { return 1; }

static unsigned rx( void ) { unsigned v; if( scanf( "%x", &v ) != 1 ) exit( 2 ); return v; }
static float rf( void ) { unsigned v = rx(); float f; memcpy( &f, &v, 4 ); return f; }
static double rd( void ) { unsigned long long v; double d; if( scanf( "%llx", &v ) != 1 ) exit( 2 ); memcpy( &d, &v, 8 ); return d; }
static int ri( void ) { int v; if( scanf( "%d", &v ) != 1 ) exit( 2 ); return v; }
static void rv( vec3_t v ) { v[0] = rf(); v[1] = rf(); v[2] = rf(); }
static void wv( const vec3_t v ) { for( int k = 0; k < 3; k++ ) { unsigned u; memcpy( &u, &v[k], 4 ); printf( " %x", u ); } }

int main( void )
{
	static sv_client_t clients[MAX_CLIENTS];
	static edict_t edicts[MAX_CLIENTS + 1];
	static client_frame_t frames[64];
	static entity_state_t packets[64 * 64];
	char tag[4];

	svs.clients = clients;
	svs.packet_entities = packets;
	svs.num_client_entities = 64 * 64;
	svgame.dllFuncs.pfnAllowLagCompensation = allow_lag;
	while( scanf( "%3s", tag ) == 1 )
	{
		if( tag[0] != 'S' ) return 2;
		memset( clients, 0, sizeof( clients ));
		memset( edicts, 0, sizeof( edicts ));
		memset( frames, 0, sizeof( frames ));
		svs.maxclients = ri();
		int me = ri();
		sv_client_t *cl = &clients[me];
		cl->latency = rf();
		cl->lastcmd.lerp_msec = (short)ri();
		cl->next_messageinterval = rd();
		host.realtime = rd();
		sv_maxunlag.value = rf();
		sv_unlagpush.value = rf();
		sv_unlag.value = rf();
		if( ri()) SetBits( cl->flags, FCL_LAG_COMPENSATION );
		int nframes = ri();
		for( int i = 0; i < svs.maxclients; i++ )
		{
			if( scanf( "%3s", tag ) != 1 || tag[0] != 'P' ) return 2;
			clients[i].edict = &edicts[i + 1];
			clients[i].state = ri() ? cs_spawned : cs_connected;
			rv( edicts[i + 1].v.origin ); rv( edicts[i + 1].v.absmin ); rv( edicts[i + 1].v.absmax );
		}
		// The newest sent is frames[outgoing_sequence - 1].
		cl->frames = frames;
		cl->netchan.outgoing_sequence = 1000;
		int next = 0;
		for( int i = 0; i < nframes; i++ )
		{
			if( scanf( "%3s", tag ) != 1 || tag[0] != 'F' ) return 2;
			client_frame_t *f = &frames[(1000 - (i + 1)) & SV_UPDATE_MASK];
			f->senttime = rd();
			f->num_entities = ri();
			f->first_entity = next;
			for( int j = 0; j < f->num_entities; j++ )
			{
				entity_state_t *s = &packets[next++ % svs.num_client_entities];
				memset( s, 0, sizeof( *s ));
				s->number = ri(); rv( s->origin ); s->health = ri(); s->effects = ri();
			}
		}
		SV_SetupMoveInterpolant( cl );
		printf( "U %d\n", has_update );
		for( int i = 0; i < svs.maxclients; i++ )
		{
			sv_interp_t *l = &svgame.interp[i];
			printf( "I %d %d %d %d %d", i, l->active, l->moving, l->firstframe, l->nointerp );
			wv( l->mins ); wv( l->maxs ); wv( l->curpos ); wv( l->oldpos ); wv( l->newpos ); wv( l->finalpos );
			printf( "\n" );
		}
		for( int i = 0; i < svs.maxclients; i++ ) { printf( "A %d", i ); wv( edicts[i + 1].v.origin ); printf( "\n" ); }
		while( scanf( "%3s", tag ) == 1 && tag[0] == 'M' )
		{
			int k = ri();
			rv( edicts[k + 1].v.origin );
		}
		if( tag[0] != 'E' ) return 2;
		SV_RestoreMoveInterpolant( cl );
		for( int i = 0; i < svs.maxclients; i++ ) { printf( "R %d", i ); wv( edicts[i + 1].v.origin ); printf( "\n" ); }
		printf( ".\n" );
		fflush( stdout );
	}
	return 0;
}
