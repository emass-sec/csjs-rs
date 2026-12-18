/* SPDX-License-Identifier: GPL-3.0-or-later */
/* S4 task 3b: the oracle for csrs-text. Linked against the engine's own public/crtlib.c, built with the
 * flags of the SSE2 reference engine. Reads a corpus (records: u32 length, bytes) on stdin and writes, per
 * record, little-endian: Q_atoi (i32), Q_atof (bits), Q_atov(3) (3 x bits), then for each tokenizer
 * configuration the tokens of COM_ParseFileSafe: per token u8 1, i32 len, u8 quoted, u32 strlen, bytes,
 * u32 offset of the next call; then u8 0. The loop stops when the call returns NULL or stops moving. */
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <stdint.h>

int Q_atoi( const char *str );
float Q_atof( const char *str );
void Q_atov( float *vec, const char *str, size_t siz );
char *COM_ParseFileSafe( char *data, char *token, const int size, unsigned int flags, int *len, int *quoted );

static const struct { unsigned flags; int size; } configs[] = {
	{ 0, 2048 }, { 1, 32768 }, { 0x7f, 64 }, { 0, 4 }, { 0x42, 16 }, { 0x14, 2 }, { 0x08, 1 }, { 0x24, 256 },
};

static void put( const void *p, size_t n ) { fwrite( p, 1, n, stdout ); }
static void u8( uint8_t v ) { put( &v, 1 ); }
static void u32( uint32_t v ) { put( &v, 4 ); }

int main( void )
{
	static char token[32768];
	uint32_t n;
	while( fread( &n, 4, 1, stdin ) == 1 )
	{
		char *data = malloc( n + 1 );
		if( fread( data, 1, n, stdin ) != n ) return 1;
		data[n] = 0;
		int32_t i = Q_atoi( data );
		float f = Q_atof( data ), v[3];
		Q_atov( v, data, 3 );
		put( &i, 4 ); put( &f, 4 ); put( v, 12 );
		for( size_t c = 0; c < sizeof( configs ) / sizeof( configs[0] ); c++ )
		{
			char *p = data;
			for( int k = 0; k < 100000; k++ )
			{
				int len = 0, quoted = 0;
				char *next = COM_ParseFileSafe( p, token, configs[c].size, configs[c].flags, &len, &quoted );
				if( !next ) break;
				u8( 1 ); put( &len, 4 ); u8( quoted ? 1 : 0 );
				uint32_t sl = configs[c].size ? strlen( token ) : 0;
				u32( sl ); put( token, sl ); u32( (uint32_t)( next - data ));
				if( next == p ) break;
				p = next;
			}
			u8( 0 );
		}
		free( data );
	}
	return 0;
}
