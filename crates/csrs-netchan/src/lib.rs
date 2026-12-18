// SPDX-License-Identifier: GPL-3.0-or-later
//! The engine's network channel for protocol 49 (Xash3D), stage S3 task 3.
//!
//! - [`packet`]: datagram classes and the netchan header, without state;
//! - [`split`]: split datagrams (`-2`);
//! - [`cookie`]: `NET_EXT_NETCHAN_COOKIE` negotiation and wire form;
//! - [`chan`]: the stateful channel (sequencing, reliable data, fragments, LZSS);
//! - [`random`]: `COM_RandomLong`, injectable;
//! - [`info`]: `Q_atoi`, info strings, `COM_HexConvert`.
//!
//! GoldSrc protocol 48 (munge, bzip2, its split header and fragment offsets in bytes) is out of
//! scope and not implemented.

#![forbid(unsafe_code)]
pub mod chan;
pub mod cookie;
pub mod info;
pub mod packet;
pub mod random;
pub mod split;
