// SPDX-License-Identifier: GPL-3.0-or-later
//! `LZSS_Decompress` on any bytes; and compress then decompress gives the input back.
#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    // The engine's fragment buffer limit (NET_MAX_PAYLOAD-sized output).
    const MAX_OUT: usize = 0x10000;
    if let Ok(d) = csrs_lzss::decompress(data, MAX_OUT) {
        assert!(d.data.len() <= MAX_OUT, "output stays within the buffer");
        assert!(d.end <= data.len());
    }
    let _ = csrs_lzss::actual_size(data);
    if let Some(c) = csrs_lzss::compress(data) {
        let d = csrs_lzss::decompress(&c, data.len().max(1)).expect("own output decompresses");
        assert_eq!(d.data, data, "round trip");
    }
});
