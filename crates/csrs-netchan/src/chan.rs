// SPDX-License-Identifier: GPL-3.0-or-later
//! The stateful channel: `netchan_t` and `Netchan_Setup`, `Netchan_Process`, `Netchan_TransmitBits`,
//! `Netchan_CreateFragments`, `Netchan_CopyNormalFragments` (`engine/common/net_chan.c`).
//!
//! **Kept:**
//! - sequencing and the reliable bit protocol, fragment queues and reassembly, the cookie, qport and
//!   LZSS, with the engine's arithmetic and its quirks;
//! - the persistent buffers. `message` and `reliable_buf` are zeroed only at setup and never
//!   cleared after that, as in the C. Their old bits decide what spills into the last byte of a
//!   datagram.
//!
//! **Left out:** rate and choke (`cleartime`, `Netchan_CanPacket`), flow statistics, the file stream's
//! file semantics (stream 1 is reassembled as raw bytes), bzip2 and munge (GoldSrc only).
//!
//! **Sequence arithmetic, as in the C:**
//! - 32-bit unsigned, with the two flag bits masked off on receive;
//! - the server starts at a random value in 1..2^27-1, the client at 1;
//! - nothing handles wrapping. After 2^30 packets the masked sequence restarts near 0, and every
//!   packet is then dropped as stale. The engine's comment (`net_chan.c:249-252`) accepts this.

use std::collections::VecDeque;

use csrs_bitio::BitWriter;

use crate::packet::{self, Frag, Header, Layout, FRAGMENTS, MAX_STREAMS, RELIABLE, SEQ_MASK};
use crate::random::RandomLong;

/// `NET_MAX_PAYLOAD` (`MAX_INIT_MSG`, 0x30000 without `XASH_LOW_MEMORY`) plus `HEADER_BYTES` (34),
/// padded to 16: `NET_MAX_MESSAGE`.
pub const NET_MAX_MESSAGE: usize = (0x30000 + 8 + MAX_STREAMS * 13).div_ceil(16) * 16;
/// `NET_MAX_FRAGMENT`.
pub const NET_MAX_FRAGMENT: usize = 65535;
/// `MAX_RELIABLE_PAYLOAD`.
pub const MAX_RELIABLE_PAYLOAD: usize = 1400;
/// `MAX_NETCHAN_FRAGBUFS_PER_STREAM`.
pub const MAX_FRAGBUFS_PER_STREAM: usize = 8192;
/// `net_sequence_window`'s default.
pub const DEFAULT_SEQUENCE_WINDOW: u32 = 256;
/// `svc_nop` and `clc_nop`, used to pad short packets.
pub const NOP: i32 = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Sock {
    Server,
    Client,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Config {
    pub sock: Sock,
    pub qport: u16,
    /// `NETCHAN_USE_LZSS`: set for every non-local connection.
    pub use_lzss: bool,
    /// `NETCHAN_USE_COOKIE`; the value comes from [`Netchan::set_cookie`].
    pub use_cookie: bool,
    /// A local (loopback) peer: no padding of short packets.
    pub local: bool,
    /// `net_sequence_window` (0 disables; not used with the cookie).
    pub sequence_window: u32,
}

/// The peer's `pfnBlockSize` answers for one transmit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct BlockSizes {
    /// `FRAGSIZE_FRAG`: fragment chunk size.
    pub frag: usize,
    /// `FRAGSIZE_SPLIT`: split size, 0 when the peer did not negotiate `NET_EXT_SPLITSIZE`.
    pub split: usize,
    /// `FRAGSIZE_UNRELIABLE`.
    pub unreliable: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct FragBuf {
    bufferid: u32,
    data: Vec<u8>,
    bits: usize,
}

/// Why `process` dropped a packet. The channel state is unchanged in every case.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Drop {
    /// Cookie in use and fewer than 16 bytes.
    Truncated,
    CookieMismatch { got: u64 },
    QportMismatch { got: u16 },
    BadFragments,
    Duplicate { sequence: u32 },
    OutOfOrder { sequence: u32, at: u32 },
    /// Without the cookie: more than `sequence_window` ahead.
    Window { sequence: u32, at: u32 },
}

/// A packet `process` accepted.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Accepted {
    pub header: Header,
    /// Packets lost before this one (`net_drop`).
    pub dropped: i32,
    /// The message, as bits `start_bit..end_bit` of `data`; `None` when only fragments came (the
    /// engine returns false then, after updating its state).
    pub message: Option<Message>,
    /// A stream whose fragment ids are not 1, 2, 3... in list order. The client engine reconnects
    /// on this (`net_chan.c:802-808`); the server only goes on.
    pub fragment_gap: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Message {
    pub data: Vec<u8>,
    pub start_bit: usize,
    pub end_bit: usize,
}

/// A reassembled normal-stream buffer (`Netchan_CopyNormalFragments`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Assembled {
    /// The message: decompressed if it was LZSS. Empty if decompression failed: the engine then
    /// hands on a message of length 0.
    pub data: Vec<u8>,
    /// The bytes as they came, before decompression.
    pub raw: Vec<u8>,
    pub lzss: Option<Result<(), csrs_lzss::Error>>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AssembleError {
    /// `net_message_buffer` overflow.
    Overflow(usize),
    /// LZSS header size 0 or larger than `NET_MAX_MESSAGE`.
    LzssSize(u32),
}

#[derive(Clone, Debug)]
pub struct Netchan {
    pub config: Config,
    cookie: u64,

    pub incoming_sequence: u32,
    pub incoming_acknowledged: u32,
    pub incoming_reliable_acknowledged: u32,
    pub incoming_reliable_sequence: u32,
    pub outgoing_sequence: u32,
    pub reliable_sequence: u32,
    pub last_reliable_sequence: u32,

    /// `chan->message`: reliable data waiting to go (write into it with [`Netchan::message`]).
    message: BitWriter,
    reliable_buf: Vec<u8>,
    /// Bits.
    pub reliable_length: usize,

    waitlist: [VecDeque<(Vec<FragBuf>, u32)>; MAX_STREAMS],
    fragbufs: [VecDeque<FragBuf>; MAX_STREAMS],
    fragbufcount: [u32; MAX_STREAMS],
    reliable_fragment: [bool; MAX_STREAMS],
    reliable_fragid: [u32; MAX_STREAMS],
    frag_startpos: [usize; MAX_STREAMS],
    frag_length: [usize; MAX_STREAMS],

    incoming: [Vec<FragBuf>; MAX_STREAMS],
    /// The bytes held in `incoming`, per stream.
    incoming_bytes: [usize; MAX_STREAMS],
    incoming_ready: [bool; MAX_STREAMS],
}

impl Netchan {
    /// `Netchan_Setup`. The server draws its first outgoing sequence from `rng`.
    pub fn setup(config: Config, rng: &mut impl RandomLong) -> Self {
        let outgoing_sequence = match config.sock {
            Sock::Server => rng.random_long(1, (1 << 27) - 1) as u32,
            Sock::Client => 1,
        };
        Netchan {
            config,
            cookie: 0,
            incoming_sequence: 0,
            incoming_acknowledged: 0,
            incoming_reliable_acknowledged: 0,
            incoming_reliable_sequence: 0,
            outgoing_sequence,
            reliable_sequence: 0,
            last_reliable_sequence: 0,
            message: BitWriter::new(NET_MAX_MESSAGE),
            reliable_buf: vec![0; NET_MAX_MESSAGE],
            reliable_length: 0,
            waitlist: Default::default(),
            fragbufs: Default::default(),
            fragbufcount: [0; MAX_STREAMS],
            reliable_fragment: [false; MAX_STREAMS],
            reliable_fragid: [0; MAX_STREAMS],
            frag_startpos: [0; MAX_STREAMS],
            frag_length: [0; MAX_STREAMS],
            incoming: Default::default(),
            incoming_bytes: [0; MAX_STREAMS],
            incoming_ready: [false; MAX_STREAMS],
        }
    }

    /// `Netchan_SetCookie`.
    pub fn set_cookie(&mut self, cookie: u64) {
        self.cookie = cookie;
    }
    pub fn cookie(&self) -> u64 {
        self.cookie
    }

    /// `chan->message`, the reliable data buffer.
    pub fn message(&mut self) -> &mut BitWriter {
        &mut self.message
    }

    /// `Netchan_Clear` (`net_chan.c:385-436`), which the server runs on every connected client at a level change
    /// (`SV_ActivateServer`, `sv_init.c:630-640`): the reliable message in flight is forgotten, every fragment queue
    /// (waiting, outgoing and incoming) emptied and each stream's fragment state reset. The sequence numbers and the
    /// unsent reliable buffer ([`Netchan::message`]) are kept, as in C. `cleartime` and the flow statistics live with
    /// the caller here.
    pub fn clear(&mut self) {
        for i in 0..MAX_STREAMS {
            self.waitlist[i].clear();
            self.fragbufs[i].clear();
            self.incoming[i].clear();
            self.incoming_bytes[i] = 0;
            self.reliable_fragid[i] = 0;
            self.reliable_fragment[i] = false;
            self.fragbufcount[i] = 0;
            self.frag_startpos[i] = 0;
            self.frag_length[i] = 0;
            self.incoming_ready[i] = false;
        }
        self.reliable_length = 0;
    }

    /// Whether anything reliable is queued or in flight (unsent bits, a reliable message awaiting its ack, or
    /// fragments).
    pub fn reliable_pending(&self) -> bool {
        self.message.pos() > 0 || self.reliable_length > 0 || (0..MAX_STREAMS).any(|i| !self.waitlist[i].is_empty() || !self.fragbufs[i].is_empty())
    }

    fn layout_in(&self) -> Layout {
        Layout { cookie: self.config.use_cookie, qport: self.config.sock == Sock::Server }
    }

    /// `Netchan_Process`: one received netchan datagram.
    pub fn process(&mut self, d: &[u8]) -> Result<Accepted, Drop> {
        if self.config.use_cookie && d.len() < 16 {
            return Err(Drop::Truncated);
        }
        let h = packet::parse_header(d, self.layout_in());
        if let Some(c) = h.cookie {
            if c != self.cookie {
                return Err(Drop::CookieMismatch { got: c });
            }
        }
        if let Some(q) = h.qport {
            if q != self.config.qport {
                return Err(Drop::QportMismatch { got: q });
            }
        }
        if h.frags.is_some() && !packet::validate(&h, d.len() * 8) {
            return Err(Drop::BadFragments);
        }
        let sequence = h.w1 & SEQ_MASK;
        let sequence_ack = h.w2 & SEQ_MASK;
        let reliable_message = h.w1 >> 31;
        let reliable_ack = h.w2 >> 31;

        if sequence <= self.incoming_sequence {
            return Err(if sequence == self.incoming_sequence {
                Drop::Duplicate { sequence }
            } else {
                Drop::OutOfOrder { sequence, at: self.incoming_sequence }
            });
        }
        let window = self.config.sequence_window;
        if !self.config.use_cookie
            && self.incoming_sequence != 0
            && window > 0
            && sequence > self.incoming_sequence.wrapping_add(window)
        {
            return Err(Drop::Window { sequence, at: self.incoming_sequence });
        }
        let dropped = sequence.wrapping_sub(self.incoming_sequence.wrapping_add(1)) as i32;

        if reliable_ack == self.reliable_sequence && sequence_ack >= self.last_reliable_sequence {
            self.reliable_length = 0;
        }
        self.incoming_sequence = sequence;
        self.incoming_acknowledged = sequence_ack;
        self.incoming_reliable_acknowledged = reliable_ack;
        if reliable_message != 0 {
            self.incoming_reliable_sequence ^= 1;
        }

        let mut fragment_gap = false;
        let message = if let Some(frags) = h.frags {
            let split = packet::split_fragments(d, &h);
            for (i, f) in frags.iter().enumerate() {
                let Some(f) = f else { continue };
                if f.fragid != 0 {
                    if let Some(idx) = self.find_or_allocate(i, f.fragid) {
                        let data = split.fragments[i].clone().unwrap_or_default();
                        let held = self.incoming_bytes[i] - self.incoming[i][idx].data.len() + data.len();
                        // Departure from C (docs/s4r-remediation.md, D2): a server holds at most one engine message
                        // per stream from a client; fragments that never complete would otherwise grow without end.
                        if self.config.sock == Sock::Server && held > NET_MAX_MESSAGE {
                            self.incoming[i].clear();
                            self.incoming_bytes[i] = 0;
                            self.incoming_ready[i] = false;
                            continue;
                        }
                        self.incoming_bytes[i] = held;
                        self.incoming[i][idx].data = data;
                        self.incoming[i][idx].bits = f.length as usize;
                    }
                    fragment_gap |= self.check_for_completion(i, f.count());
                }
            }
            (split.end_bit > h.bits).then_some(Message { data: split.rest, start_bit: h.bits, end_bit: split.end_bit })
        } else {
            Some(Message { data: d.to_vec(), start_bit: h.bits, end_bit: d.len() * 8 })
        };
        Ok(Accepted { header: h, dropped, message, fragment_gap })
    }

    /// `Netchan_FindBufferById` with `allocate`: matches the whole fragid; a new buffer goes in by
    /// `Netchan_AddBufferToList`.
    fn find_or_allocate(&mut self, stream: usize, fragid: u32) -> Option<usize> {
        let list = &mut self.incoming[stream];
        if let Some(i) = list.iter().position(|b| b.bufferid == fragid) {
            return Some(i);
        }
        if list.len() >= MAX_FRAGBUFS_PER_STREAM {
            return None;
        }
        let buf = FragBuf { bufferid: fragid, data: Vec::new(), bits: 0 };
        Some(add_buffer_to_list(list, buf))
    }

    /// `Netchan_CheckForCompletion`; returns whether the ids were out of step.
    fn check_for_completion(&mut self, stream: usize, total: i32) -> bool {
        let list = &self.incoming[stream];
        if list.is_empty() {
            return false;
        }
        let mut gap = false;
        for (c, b) in list.iter().enumerate() {
            if (b.bufferid >> 16 & 0xffff) as usize != c + 1 {
                gap = true;
            }
        }
        if list.len() as i32 == total {
            self.incoming_ready[stream] = true;
        }
        gap
    }

    /// The fragment bytes held for `stream` until it completes.
    pub fn incoming_bytes(&self, stream: usize) -> usize {
        self.incoming_bytes[stream]
    }

    pub fn incoming_ready(&self, stream: usize) -> bool {
        self.incoming_ready[stream]
    }

    /// `Netchan_CopyNormalFragments`: the completed normal-stream buffer, if any.
    pub fn copy_normal_fragments(&mut self) -> Option<Result<Assembled, AssembleError>> {
        let raw = self.take_stream(0)?;
        if raw.len() > NET_MAX_MESSAGE {
            return Some(Err(AssembleError::Overflow(raw.len())));
        }
        if !(self.config.use_lzss && csrs_lzss::is_compressed(&raw)) {
            return Some(Ok(Assembled { data: raw.clone(), raw, lzss: None }));
        }
        let size = csrs_lzss::actual_size(&raw).unwrap();
        if size == 0 || size as usize > NET_MAX_MESSAGE {
            return Some(Err(AssembleError::LzssSize(size)));
        }
        Some(Ok(match csrs_lzss::decompress(&raw, NET_MAX_MESSAGE) {
            Ok(d) => Assembled { data: d.data, raw, lzss: Some(Ok(())) },
            Err(e) => Assembled { data: Vec::new(), raw, lzss: Some(Err(e)) },
        }))
    }

    /// A completed stream's bytes, concatenated in list order, and the stream reset. For stream 1
    /// this is the raw file-stream data (its file header is not interpreted here).
    pub fn take_stream(&mut self, stream: usize) -> Option<Vec<u8>> {
        if !self.incoming_ready[stream] {
            return None;
        }
        self.incoming_ready[stream] = false;
        let list = std::mem::take(&mut self.incoming[stream]);
        self.incoming_bytes[stream] = 0;
        if list.is_empty() {
            return None;
        }
        let mut out = Vec::new();
        for b in &list {
            out.extend_from_slice(&b.data[..b.bits.div_ceil(8)]);
        }
        Some(out)
    }

    /// `Netchan_CreateFragments`: queues `msg` (its first `bytes` bytes) as a fragmented reliable
    /// buffer, after any reliable data already waiting in `message`.
    pub fn create_fragments(&mut self, msg: &BitWriter, chunk: usize) {
        if self.message.bytes_written() > 0 {
            let m = std::mem::replace(&mut self.message, BitWriter::new(0));
            self.create_fragments_inner(&m, chunk);
            self.message = m;
            self.message.clear();
        }
        self.create_fragments_inner(msg, chunk);
    }

    /// `Netchan_CreateFragments_`.
    fn create_fragments_inner(&mut self, msg: &BitWriter, chunk: usize) {
        let written = msg.bytes_written();
        if written == 0 {
            return;
        }
        let mut data = msg.data()[..written].to_vec();
        // `LZSS_IsCompressed( MSG_GetData( msg ), MSG_GetMaxBytes( msg ))`: the buffer's capacity,
        // not the written size, decides whether the header check may look.
        let looks_compressed = msg.data().len() > csrs_lzss::HEADER && &msg.data()[..4] == csrs_lzss::MAGIC;
        if self.config.use_lzss && !looks_compressed {
            if let Some(c) = csrs_lzss::compress(&data) {
                if !c.is_empty() && c.len() < data.len() {
                    data = c;
                }
            }
        }
        let mut bufs = Vec::new();
        for (n, piece) in data.chunks(chunk.max(1)).enumerate() {
            bufs.push(FragBuf { bufferid: n as u32 + 1, data: piece.to_vec(), bits: piece.len() * 8 });
        }
        let count = bufs.len() as u32;
        self.waitlist[0].push_back((bufs, count));
    }

    /// `Netchan_FragSend`: move a waiting buffer chain into each idle stream.
    fn frag_send(&mut self) {
        for i in 0..MAX_STREAMS {
            if !self.fragbufs[i].is_empty() {
                continue;
            }
            if let Some((bufs, count)) = self.waitlist[i].pop_front() {
                self.fragbufs[i] = bufs.into();
                self.fragbufcount[i] = count;
            }
        }
    }

    /// `Netchan_TransmitBits`: the datagram to send now, with `length` bits of unreliable `data`.
    /// `None` when `message` has overflowed (the engine prints an error and sends nothing).
    /// The caller splits it with [`crate::split::Splitter`] when `sizes.split` asks for that.
    pub fn transmit(&mut self, data: &[u8], length: usize, sizes: BlockSizes) -> Option<Vec<u8>> {
        if self.message.overflowed() {
            return None;
        }
        let mut send_reliable = self.incoming_acknowledged > self.last_reliable_sequence
            && self.incoming_reliable_acknowledged != self.reliable_sequence;

        if self.reliable_length == 0 {
            self.frag_send();
            let mut send_from_regular = self.message.bytes_written() > 0;
            let send_from_frag = [!self.fragbufs[0].is_empty(), !self.fragbufs[1].is_empty()];

            if send_from_regular && send_from_frag[0] {
                let maxsize = if sizes.split == 0 { MAX_RELIABLE_PAYLOAD } else { sizes.split };
                send_from_regular = false;
                // Bytes plus bits shifted down, as the C writes it.
                if self.message.bytes_written() + ((length as u32) >> 3) as usize > maxsize {
                    let m = std::mem::replace(&mut self.message, BitWriter::new(0));
                    self.create_fragments_inner(&m, sizes.frag);
                    self.message = m;
                    self.message.clear();
                }
            }

            let mut send_frag = false;
            for i in 0..MAX_STREAMS {
                self.frag_startpos[i] = 0;
                self.reliable_fragment[i] = false;
                self.reliable_fragid[i] = 0;
                self.frag_length[i] = 0;
                send_frag |= send_from_frag[i];
            }
            if send_from_regular || send_frag {
                self.reliable_sequence ^= 1;
                send_reliable = true;
            }
            if send_from_regular {
                let n = self.message.bytes_written();
                self.reliable_buf[..n].copy_from_slice(&self.message.data()[..n]);
                self.reliable_length = self.message.pos();
                self.message.clear();
                self.frag_startpos = [self.reliable_length; MAX_STREAMS];
            }
            for i in 0..MAX_STREAMS {
                let Some(front) = self.fragbufs[i].front() else { continue };
                let fragment_size = front.bits.div_ceil(8);
                let newpayloadsize = (self.reliable_length + (fragment_size << 3)).div_ceil(8);
                if send_from_frag[i] && newpayloadsize < NET_MAX_FRAGMENT {
                    let pbuf = self.fragbufs[i].pop_front().unwrap();
                    self.reliable_fragid[i] = (pbuf.bufferid & 0xffff) << 16 | (self.fragbufcount[i] & 0xffff);
                    let mut temp = BitWriter::with_background(std::mem::take(&mut self.reliable_buf));
                    temp.seek(self.reliable_length);
                    temp.write_bits(&pbuf.data, pbuf.bits);
                    self.reliable_buf = temp.into_data();
                    self.reliable_length += pbuf.bits;
                    self.frag_length[i] = pbuf.bits;
                    self.reliable_fragment[i] = true;
                    for j in i + 1..MAX_STREAMS {
                        self.frag_startpos[j] += self.frag_length[i];
                    }
                }
            }
        }

        let mut send = BitWriter::new(NET_MAX_MESSAGE);
        let mut w1 = self.outgoing_sequence | if send_reliable { RELIABLE } else { 0 };
        let w2 = self.incoming_sequence | self.incoming_reliable_sequence << 31;
        let send_reliable_fragment = self.reliable_fragment.iter().any(|&f| f);
        if send_reliable && send_reliable_fragment {
            w1 |= FRAGMENTS;
        }
        self.outgoing_sequence = self.outgoing_sequence.wrapping_add(1);

        let frags = (send_reliable && send_reliable_fragment).then(|| {
            let mut f = [None; MAX_STREAMS];
            for (i, slot) in f.iter_mut().enumerate() {
                if self.reliable_fragment[i] {
                    *slot = Some(Frag {
                        flag: 1,
                        fragid: self.reliable_fragid[i],
                        offset: self.frag_startpos[i] as i32,
                        length: self.frag_length[i] as i32,
                    });
                }
            }
            f
        });
        let h = Header {
            cookie: self.config.use_cookie.then_some(self.cookie),
            w1,
            w2,
            qport: (self.config.sock == Sock::Client).then_some(self.config.qport),
            frags,
            bits: 0,
            overflowed: false,
        };
        packet::write_header(&mut send, &h);

        if send_reliable {
            send.write_bits(&self.reliable_buf, self.reliable_length);
            self.last_reliable_sequence = self.outgoing_sequence.wrapping_sub(1);
        }
        // Otherwise "unreliable message overflow": the data is dropped.
        if length > 0 && (send.bytes_written() + length) >> 3 <= sizes.unreliable {
            send.write_bits(data, length);
        }
        if send.bytes_written() < 16 && !self.config.local {
            for _ in send.bytes_written()..16 {
                send.write_byte(NOP);
            }
        }
        Some(send.finish())
    }
}

/// `Netchan_AddBufferToList`, including its quirk: the head is never compared, so a buffer with a
/// lower index than the head goes after it (`net_chan.c:603-640`). Returns the new buffer's index.
fn add_buffer_to_list(list: &mut Vec<FragBuf>, buf: FragBuf) -> usize {
    if list.is_empty() {
        list.push(buf);
        return 0;
    }
    let id2 = buf.bufferid >> 16 & 0xffff;
    for i in 1..list.len() {
        if list[i].bufferid >> 16 & 0xffff > id2 {
            list.insert(i, buf);
            return i;
        }
    }
    list.push(buf);
    list.len() - 1
}
