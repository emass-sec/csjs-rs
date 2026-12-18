// SPDX-License-Identifier: GPL-3.0-or-later
//! csrs-bitio against hand-computed bit patterns and the engine's own buffer self-test vector.

use csrs_bitio::{BitReader, BitWriter};

/// The engine's buffer self-test (`engine/common/net_buffer.c`, `Test_Buffer_Write`) writes, in
/// order: the bytes "asdf", the dword 0xa1baa1ba, the short -0x3713, the bits 1 0 1 0, and the
/// byte 0xa1: 92 bits. Its expected buffer is the 12 bytes below. The top four bits of the last
/// byte (0x7) are beyond the 92 written bits: they are what the unmasked write of the negative
/// short left behind (worked through in `src/lib.rs`), which this writer must reproduce.
const ENGINE_VECTOR: &[u8] = b"asdf\xba\xa1\xba\xa1\xed\xc8\x15\x7a";

#[test]
fn engine_self_test_vector_written_exactly() {
    let mut w = BitWriter::new(256);
    w.write_bytes(b"asdf");
    w.write_dword(0xa1ba_a1ba);
    w.write_short(-0x3713);
    for b in [true, false, true, false] {
        w.write_bit(b);
    }
    w.write_byte(0xa1);
    assert_eq!(w.pos(), 92);
    assert!(!w.overflowed());
    // Including the four bits past the end: the spill of the short is reproduced.
    assert_eq!(&w.data()[..12], ENGINE_VECTOR);
    assert_eq!(w.finish(), ENGINE_VECTOR, "12 bytes sent: 92 bits rounded up");
}

#[test]
fn engine_self_test_vector_read() {
    let mut r = BitReader::with_bits(ENGINE_VECTOR, 92);
    assert_eq!(r.bytes(4).unwrap(), b"asdf");
    assert_eq!(r.word().unwrap(), 0xa1ba);
    assert_eq!(r.dword().unwrap(), 0xc8ed_a1ba);
    assert_eq!([r.bit().unwrap(), r.bit().unwrap(), r.bit().unwrap(), r.bit().unwrap()], [true, false, true, false]);
    assert_eq!(r.byte().unwrap(), 0xa1);
    assert_eq!(r.pos(), 92);
    assert!(r.bit().is_err(), "reading past the end is an overflow");
    // The short reads back as the value written.
    let mut r = BitReader::new(ENGINE_VECTOR);
    r.seek(64).unwrap();
    assert_eq!(r.short().unwrap(), -0x3713);
}

#[test]
fn bit_order_is_lsb_first_within_bytes() {
    let mut w = BitWriter::new(8);
    w.write_ubits(0b101, 3);
    w.write_ubits(0x1f, 5);
    w.write_ubits(0x3, 2);
    assert_eq!(w.finish(), vec![0b1111_1101, 0b0000_0011]);
}

#[test]
fn unaligned_round_trip_all_widths() {
    // Every width 1..=32 at every start offset 0..=7, values with the top bit set.
    for start in 0..8usize {
        for n in 1..=32u32 {
            let v = if n == 32 { 0xdead_beef } else { (0xdead_beef_u32 & ((1 << n) - 1)) | 1 << (n - 1) };
            let mut w = BitWriter::new(16);
            w.write_ubits(0, start as u32 % 32 + 1);
            let at = w.pos();
            w.write_ubits(v, n);
            let data = w.finish();
            let mut r = BitReader::new(&data);
            r.seek(at).unwrap();
            assert_eq!(r.ubits(n).unwrap(), v, "start {start} width {n}");
        }
    }
}

#[test]
fn signed_encodings() {
    // Default (GoldSrc) form: magnitude bits, then the sign; negative = -(2^(n-1) - low bits).
    let mut w = BitWriter::new(8);
    w.write_sbits(-3, 5);
    let d = w.finish();
    let mut r = BitReader::new(&d);
    assert_eq!(r.sbits(5).unwrap(), -3);
    // -3 in 5 bits: low 4 bits of 0x80000000 - 3 = 0xd, then sign 1: 0b1_1101.
    assert_eq!(d[0] & 0x1f, 0b1_1101);
    // Alternate form (inside StartBitWriting): sign first, then |value|.
    let mut w = BitWriter::new(8);
    w.start_bit_writing();
    w.write_sbits(-3, 5);
    let d = w.finish();
    // Bit 0 is the sign (1), bits 1..=4 hold 3.
    assert_eq!(d[0] & 0x1f, 0b0_0111);
    let mut r = BitReader::new(&d);
    assert_eq!(r.sbits_alt(5).unwrap(), -3);
}

#[test]
fn write_short_follows_the_alternate_sign_mode_but_read_short_does_not() {
    // MSG_WriteShort uses the buffer's sign mode; MSG_ReadShort always reads the default form.
    let mut w = BitWriter::new(8);
    w.start_bit_writing();
    w.write_short(-1);
    let d = w.finish();
    let mut r = BitReader::new(&d);
    assert_ne!(r.short().unwrap(), -1);
    let mut r = BitReader::new(&d);
    assert_eq!(r.sbits_alt(16).unwrap(), -1);
}

#[test]
fn end_bit_writing_pads_by_seeking_so_stale_bits_survive() {
    // MSG_EndBitWriting skips to the next byte without writing: the pad bits are whatever the
    // buffer held. Emulated with a background buffer.
    let mut w = BitWriter::with_background(vec![0xff; 8]);
    w.start_bit_writing();
    w.write_ubits(0, 3);
    w.end_bit_writing();
    assert_eq!(w.pos(), 8);
    assert_eq!(w.finish(), vec![0b1111_1000]);
}

#[test]
fn byte_value_out_of_range_spills_like_the_engine() {
    // MSG_WriteByte(-1) passes 0xffffffff unmasked: 8 bits are the field, the rest spill into
    // bits not yet written, and the next write clears only its own bits.
    let mut w = BitWriter::new(8);
    w.write_byte(-1);
    assert_eq!(w.pos(), 8);
    w.write_ubits(0, 4);
    // Bits 12..32 still hold the spill.
    assert_eq!(w.data()[..4], [0xff, 0xf0, 0xff, 0xff]);
    assert_eq!(w.finish(), vec![0xff, 0xf0]);
}

#[test]
fn strings_and_empty_strings() {
    let mut w = BitWriter::new(32);
    w.write_bit(true);
    w.write_string(b"hi");
    w.write_string(b"");
    let d = w.finish();
    let mut r = BitReader::new(&d);
    assert!(r.bit().unwrap());
    assert_eq!(r.string().unwrap(), b"hi");
    assert_eq!(r.string().unwrap(), b"");
}

#[test]
fn angles_and_coords() {
    let mut w = BitWriter::new(16);
    w.write_bit_angle(90.0, 16);
    w.write_bit_angle(-90.0, 8);
    w.write_coord(-12.5);
    let d = w.finish();
    let mut r = BitReader::new(&d);
    assert_eq!(r.ubits(16).unwrap(), 0x4000);
    assert_eq!(r.ubits(8).unwrap(), 0xc0, "-90 wraps to 270");
    assert_eq!(r.short().unwrap(), -100, "coord is value * 8");
    let mut r = BitReader::new(&d);
    assert_eq!(r.bit_angle(16).unwrap(), 90.0);
    assert_eq!(r.bit_angle(8).unwrap(), -90.0, "read back folded to -180..180");
    assert_eq!(r.coord().unwrap(), -12.5);
}

#[test]
fn writer_overflow_stops_like_the_engine() {
    let mut w = BitWriter::new(1);
    w.write_byte(1);
    assert!(!w.overflowed());
    w.write_bit(true);
    assert!(w.overflowed());
    assert_eq!(w.pos(), 8, "position stays at the end");
}

#[test]
fn reader_bits_left_and_errors() {
    let d = [0u8; 2];
    let mut r = BitReader::new(&d);
    assert_eq!(r.bits_left(), 16);
    r.ubits(12).unwrap();
    let e = r.ubits(8).unwrap_err();
    assert_eq!((e.at, e.want, e.end), (12, 8, 16));
    assert_eq!(r.pos(), 12, "a failed read does not move");
}

#[test]
fn write_bits_spills_the_last_partial_byte_like_the_engine() {
    // 12 bits of [0xab, 0xfc]: 0xab, then the low 4 bits of 0xfc (0xc), with 0xf spilling above.
    let mut w = BitWriter::new(4);
    w.write_bits(&[0xab, 0xfc], 12);
    assert_eq!(w.pos(), 12);
    assert_eq!(w.data(), &[0xab, 0xfc, 0, 0]);
    // A following write clears its own field: the spill is gone where it lands.
    w.write_ubits(0, 4);
    assert_eq!(w.data(), &[0xab, 0x0c, 0, 0]);
}

#[test]
fn read_bits_masks_the_last_partial_byte() {
    let mut r = BitReader::new(&[0xab, 0xfc]);
    assert_eq!(r.read_bits(12).unwrap(), vec![0xab, 0x0c]);
    assert_eq!(r.pos(), 12);
    assert!(BitReader::new(&[0]).read_bits(9).is_err());
}

#[test]
fn excise_matches_the_engine_self_test() {
    // Test_Buffer_ExciseBits (net_buffer.c): the same vector and both cuts, with the engine's results.
    let v: &[u8] = b"asdf\xba\xa1\xba\xa1\xed\xc8\x15\x7a";
    let bits = (4 + 4 + 2 + 1) * 8 + 4;
    let mut a = v.to_vec();
    assert_eq!(csrs_bitio::excise_bits(&mut a, bits, 8, 28), 64);
    assert_eq!(&a[..8], b"a\x1b\xaa\x1b\xda\x8e\x5c\xa1");
    let mut b = v.to_vec();
    assert_eq!(csrs_bitio::excise_bits(&mut b, bits, 16, 32), bits - 32);
    assert_eq!(&b[..7], b"as\xba\xa1\xed\xc8\x15");
    let mut r = BitReader::new(&b);
    r.seek(56).unwrap();
    assert_eq!(r.ubits(4).unwrap(), 0xa);
}

#[test]
fn seek_then_write_over_existing_bits() {
    let mut w = BitWriter::with_background(vec![0xff; 2]);
    assert!(w.seek(4));
    w.write_ubits(0, 4);
    assert_eq!(w.data(), &[0x0f, 0xff]);
    assert!(!w.seek(17));
}

/// Regression (S3 task 7, fuzz target `combined`): a signed 1-bit value, as a 1-bit `DT_SIGNED`
/// delta field from a server's `svc_deltatable` carries it, is the sign alone. Writing it used to
/// ask for 0 magnitude bits and panic (the engine's write is undefined behaviour there); now it
/// writes the sign only, which the reader reads back, in both sign forms.
#[test]
fn signed_one_bit_values_are_the_sign_alone() {
    for alt in [false, true] {
        for v in [0, -1] {
            let mut w = BitWriter::new(8);
            if alt {
                w.start_bit_writing();
            }
            w.write_sbits(v, 1);
            assert_eq!(w.pos(), 1);
            let d = w.finish();
            let mut r = BitReader::new(&d);
            let got = if alt { r.sbits_alt(1).unwrap() } else { r.sbits(1).unwrap() };
            // The alternate form has no magnitude: -1 reads back as -0 = 0, its sign bit set.
            assert_eq!((got, r.pos()), (if alt { 0 } else { v }, 1), "alt {alt} v {v}");
            assert_eq!(d[0] & 1, u8::from(v < 0));
        }
    }
}
