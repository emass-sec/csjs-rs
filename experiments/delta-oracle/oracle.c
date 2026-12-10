// SPDX-License-Identifier: GPL-3.0-or-later
// Delta oracle (S3 task 4): a command-line driver around the engine's own, unmodified delta code
// (engine/common/net_encode.c, net_buffer.c and public/crtlib.c from the read-only fork, compiled by
// build.sh). It answers one command per input line, so csrs-delta can be compared with the C on the
// same inputs. This file is our own; it contains no engine code, only calls into it and the stubs
// the engine expects from the rest of the program (console, errors, memory, file loading, globals).
//
// Commands (hex is lowercase, two digits per byte; "-" means empty):
//   SIZES                                   -> SIZES usercmd event movevars clientdata weapon entity
//   INIT <delta.lst path>                   -> OK          (Delta_Init: server tables)
//   TABLES                                  -> BITS n hex  (Delta_WriteDescriptionToClient)
//   PARSETABLES n hex                       -> OK used     (client: svc_deltatable messages, then Delta_InitClient)
//   UNSET table i,j,..|-                    -> OK          (fields the registered encoder unsets; tables 5-7)
//   ENC kind tb a b c from to               -> BITS n hex r
//   DEC kind tb a b from n hex              -> STATE used r to
//   TESTBL player tb from to                -> COUNT n
//   RING next count state...                -> OK          (client packet_entities ring for baseline offsets)
// kind: U usercmd, E event, M movevars, C clientdata, W weapon (a = index),
//       N entity (ENC: a = force, b = delta type, c = baseline offset; DEC: a = number, b = delta type).
#include "common.h"
#include "client.h"
#include "net_encode.h"
#include <setjmp.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>

// ---- globals and stubs the engine code links against -----------------------------------------
host_parm_t host;
client_t cl;
client_static_t cls;
clgame_static_t clgame;
convar_t net_send_debug, net_recv_debug;
static gameinfo_t gameinfo;
static fs_globals_t fs_globals;
fs_globals_t *FI = &fs_globals;
static const char *delta_path;
static jmp_buf on_error;

const char *CL_MsgInfo( int cmd ) { (void)cmd; return "?"; }
void Con_Printf( const char *fmt, ... ) { (void)fmt; }
void Con_DPrintf( const char *fmt, ... ) { (void)fmt; }
void Con_Reportf( const char *fmt, ... ) { (void)fmt; }
static void fail( const char *what, const char *fmt, va_list ap )
{
	char buf[1024];
	vsnprintf( buf, sizeof( buf ), fmt, ap );
	for( char *p = buf; *p; p++ ) if( *p == '\n' ) *p = ' ';
	printf( "ERR %s %s\n", what, buf );
	fflush( stdout );
	longjmp( on_error, 1 );
}
void Host_Error( const char *fmt, ... ) { va_list ap; va_start( ap, fmt ); fail( "host", fmt, ap ); }
void Sys_Error( const char *fmt, ... ) { va_list ap; va_start( ap, fmt ); fail( "sys", fmt, ap ); }

// Allocations carry their size so _Mem_Realloc can zero the grown part, as the engine's zone does
// when asked to clear.
typedef struct { size_t size; size_t pad; } hdr_t;
void *_Mem_Alloc( poolhandle_t pool, size_t size, qboolean clear, const char *f, int l )
{
	(void)pool; (void)f; (void)l;
	hdr_t *h = malloc( sizeof( hdr_t ) + size );
	h->size = size;
	if( clear ) memset( h + 1, 0, size );
	return h + 1;
}
void *_Mem_Realloc( poolhandle_t pool, void *ptr, size_t size, qboolean clear, const char *f, int l )
{
	if( !ptr ) return _Mem_Alloc( pool, size, clear, f, l );
	hdr_t *h = (hdr_t *)ptr - 1;
	size_t old = h->size;
	h = realloc( h, sizeof( hdr_t ) + size );
	if( clear && size > old ) memset( (byte *)( h + 1 ) + old, 0, size - old );
	h->size = size;
	return h + 1;
}
void _Mem_Free( void *ptr, const char *f, int l ) { (void)f; (void)l; if( ptr ) free( (hdr_t *)ptr - 1 ); }

byte *FS_LoadFile( const char *path, fs_offset_t *size, qboolean gamedironly )
{
	(void)path; (void)gamedironly;
	FILE *f = fopen( delta_path, "rb" );
	if( !f ) return NULL;
	fseek( f, 0, SEEK_END );
	long n = ftell( f );
	fseek( f, 0, SEEK_SET );
	byte *b = _Mem_Alloc( NULL, n + 1, true, __FILE__, __LINE__ );
	if( fread( b, 1, n, f ) != (size_t)n ) n = 0;
	fclose( f );
	b[n] = 0;
	if( size ) *size = n;
	return b;
}

// ---- hex helpers -----------------------------------------------------------------------------
static int unhex( const char *s, byte *out, int cap )
{
	if( !strcmp( s, "-" )) return 0;
	int n = (int)strlen( s ) / 2;
	if( n > cap ) n = cap;
	for( int i = 0; i < n; i++ ) { unsigned v; sscanf( s + 2 * i, "%2x", &v ); out[i] = (byte)v; }
	return n;
}
static void puthex( const byte *b, int n )
{
	if( !n ) { fputs( "-", stdout ); return; }
	for( int i = 0; i < n; i++ ) printf( "%02x", b[i] );
}

// The encoder registered for the entity tables: it unsets the fields named by UNSET. The engine
// re-activates every field before calling it (Delta_CustomEncode).
static int unset_list[3][256], unset_count[3];
static void unset_fields( int t, delta_t *fields )
{
	for( int i = 0; i < unset_count[t]; i++ ) Delta_UnsetFieldByIndex( fields, unset_list[t][i] );
}
static void enc_entity( delta_t *f, const byte *a, const byte *b ) { (void)a; (void)b; unset_fields( 0, f ); }
static void enc_player( delta_t *f, const byte *a, const byte *b ) { (void)a; (void)b; unset_fields( 1, f ); }
static void enc_custom( delta_t *f, const byte *a, const byte *b ) { (void)a; (void)b; unset_fields( 2, f ); }

static size_t kind_size( char k )
{
	switch( k )
	{
	case 'U': return sizeof( usercmd_t );
	case 'E': return sizeof( event_args_t );
	case 'M': return sizeof( movevars_t );
	case 'C': return sizeof( clientdata_t );
	case 'W': return sizeof( weapon_data_t );
	case 'N': return sizeof( entity_state_t );
	}
	return 0;
}

#define BUFSZ ( 1 << 20 )
static byte msgbuf[BUFSZ], from[4096], to[4096], in[BUFSZ];
static char line[4 * BUFSZ];

int main( void )
{
	gameinfo.max_edicts = MAX_EDICTS;
	fs_globals.GameInfo = &gameinfo;
	clgame.maxEntities = MAX_EDICTS;
	setvbuf( stdout, NULL, _IOFBF, 1 << 16 );

	while( fgets( line, sizeof( line ), stdin ))
	{
		char *argv[64]; int argc = 0;
		for( char *t = strtok( line, " \r\n" ); t && argc < 64; t = strtok( NULL, " \r\n" )) argv[argc++] = t;
		if( !argc ) continue;
		if( setjmp( on_error )) continue;
		sizebuf_t msg;
		const char *c = argv[0];

		if( !strcmp( c, "SIZES" ))
			printf( "SIZES %zu %zu %zu %zu %zu %zu\n", sizeof( usercmd_t ), sizeof( event_args_t ), sizeof( movevars_t ),
				sizeof( clientdata_t ), sizeof( weapon_data_t ), sizeof( entity_state_t ));
		else if( !strcmp( c, "INIT" ))
		{
			delta_path = argv[1];
			Delta_Init();
			Delta_AddEncoder( (char *)"Entity_Encode", enc_entity );
			Delta_AddEncoder( (char *)"Player_Encode", enc_player );
			Delta_AddEncoder( (char *)"Custom_Encode", enc_custom );
			puts( "OK" );
		}
		else if( !strcmp( c, "TABLES" ))
		{
			memset( msgbuf, 0, sizeof( msgbuf ));
			MSG_Init( &msg, "tables", msgbuf, sizeof( msgbuf ));
			Delta_WriteDescriptionToClient( &msg );
			printf( "BITS %d ", MSG_GetNumBitsWritten( &msg ));
			puthex( msgbuf, MSG_GetNumBytesWritten( &msg ));
			puts( "" );
		}
		else if( !strcmp( c, "PARSETABLES" ))
		{
			int bits = atoi( argv[1] );
			memset( in, 0, sizeof( in ));
			unhex( argv[2], in, sizeof( in ));
			MSG_StartReading( &msg, in, ( bits + 7 ) / 8, 0, bits );
			Delta_Shutdown();
			while( MSG_GetNumBitsLeft( &msg ) >= 8 )
			{
				int at = MSG_GetNumBitsRead( &msg );
				if( MSG_ReadByte( &msg ) != svc_deltatable ) { MSG_SeekToBit( &msg, at, SEEK_SET ); break; }
				Delta_ParseTableField( &msg );
			}
			Delta_InitClient();
			printf( "OK %d\n", MSG_GetNumBitsRead( &msg ));
		}
		else if( !strcmp( c, "UNSET" ))
		{
			int t = atoi( argv[1] ) - DT_ENTITY_STATE_T;
			unset_count[t] = 0;
			if( strcmp( argv[2], "-" ))
				for( char *p = strtok( argv[2], "," ); p; p = strtok( NULL, "," )) unset_list[t][unset_count[t]++] = atoi( p );
			puts( "OK" );
		}
		else if( !strcmp( c, "ENC" ))
		{
			char k = argv[1][0];
			double tb = strtod( argv[2], NULL );
			int a = atoi( argv[3] ), b = atoi( argv[4] ), cc = atoi( argv[5] ), r = 0;
			memset( from, 0, sizeof( from )); memset( to, 0, sizeof( to ));
			unhex( argv[6], from, kind_size( k ));
			unhex( argv[7], to, kind_size( k ));
			memset( msgbuf, 0, sizeof( msgbuf ));
			MSG_Init( &msg, "enc", msgbuf, sizeof( msgbuf ));
			switch( k )
			{
			case 'U': MSG_WriteDeltaUsercmd( &msg, (usercmd_t *)from, (usercmd_t *)to ); break;
			case 'E': MSG_WriteDeltaEvent( &msg, (event_args_t *)from, (event_args_t *)to ); break;
			case 'M': r = MSG_WriteDeltaMovevars( &msg, (movevars_t *)from, (movevars_t *)to ); break;
			case 'C': MSG_WriteClientData( &msg, (clientdata_t *)from, (clientdata_t *)to, tb ); break;
			case 'W': MSG_WriteWeaponData( &msg, (weapon_data_t *)from, (weapon_data_t *)to, tb, a ); break;
			case 'N': MSG_WriteDeltaEntity( (entity_state_t *)from, (entity_state_t *)to, &msg, a, b, tb, cc ); break;
			}
			printf( "BITS %d ", MSG_GetNumBitsWritten( &msg ));
			// The bytes a datagram would carry: the last one with its pad bits as the buffer holds
			// them (spill, or leftovers of a write the encoder sought back over).
			puthex( msgbuf, MSG_GetNumBytesWritten( &msg ));
			printf( " %d\n", r );
		}
		else if( !strcmp( c, "DEC" ))
		{
			char k = argv[1][0];
			double tb = strtod( argv[2], NULL );
			int a = atoi( argv[3] ), b = atoi( argv[4] ), r = 0;
			int bits = atoi( argv[6] );
			memset( from, 0, sizeof( from )); memset( to, 0, sizeof( to )); memset( in, 0, 8192 );
			unhex( argv[5], from, kind_size( k ));
			unhex( argv[7], in, sizeof( in ));
			MSG_StartReading( &msg, in, ( bits + 7 ) / 8, 0, bits );
			switch( k )
			{
			case 'U': MSG_ReadDeltaUsercmd( &msg, (usercmd_t *)from, (usercmd_t *)to ); break;
			case 'E': MSG_ReadDeltaEvent( &msg, (event_args_t *)from, (event_args_t *)to ); break;
			case 'M': MSG_ReadDeltaMovevars( &msg, (movevars_t *)from, (movevars_t *)to ); break;
			case 'C': MSG_ReadClientData( &msg, (clientdata_t *)from, (clientdata_t *)to, tb ); break;
			case 'W': memcpy( to, from, sizeof( weapon_data_t )); MSG_ReadWeaponData( &msg, (weapon_data_t *)from, (weapon_data_t *)to, tb ); break;
			case 'N': r = MSG_ReadDeltaEntity( &msg, (entity_state_t *)from, (entity_state_t *)to, a, b, tb ); break;
			}
			printf( "STATE %d %d ", MSG_CheckOverflow( &msg ) ? -1 : MSG_GetNumBitsRead( &msg ), r );
			puthex( to, kind_size( k ));
			puts( "" );
		}
		else if( !strcmp( c, "TESTBL" ))
		{
			memset( from, 0, sizeof( from )); memset( to, 0, sizeof( to ));
			unhex( argv[3], from, sizeof( entity_state_t ));
			unhex( argv[4], to, sizeof( entity_state_t ));
			printf( "COUNT %d\n", Delta_TestBaseline( (entity_state_t *)from, (entity_state_t *)to, atoi( argv[1] ), strtod( argv[2], NULL )));
		}
		else if( !strcmp( c, "RING" ))
		{
			static entity_state_t ring[1024];
			int next = atoi( argv[1] ), count = atoi( argv[2] );
			cls.packet_entities = ring;
			cls.num_client_entities = 1024;
			cls.next_client_entities = next;
			for( int i = 0; i < count; i++ )
			{
				memset( &ring[( next - count + i ) & 1023], 0, sizeof( entity_state_t ));
				unhex( argv[3 + i], (byte *)&ring[( next - count + i ) & 1023], sizeof( entity_state_t ));
			}
			puts( "OK" );
		}
		else printf( "ERR unknown %s\n", c );
		fflush( stdout );
	}
	return 0;
}
