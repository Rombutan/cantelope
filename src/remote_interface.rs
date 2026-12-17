//! The UDP remote interface.
//!
//! Server -> client: a bitcode `Message`, at most `MTU` bytes.
//! Client -> server: a bitcode `Reply`.
//!
//! `Data::CanData` is laid out as a little-endian u32 id (with SocketCAN's
//! extended-frame flag) followed by 0 to 8 data bytes.
#![allow(dead_code)] // each binary only uses one side of the link

use bitcode::{Decode, Encode};
use std::collections::VecDeque;
use std::fmt;

pub const MTU: usize = 512; // Bytes
const FNV_OFFSET: u64 = 0xcbf29ce484222325;
const FNV_PRIME: u64 = 0x100000001b3;

/// How many received hashes the receiver reports back.
pub const ACK_LEN: usize = 20;
/// How many received frames the receiver remembers, to drop resends.
const DEDUPE_LEN: usize = 256;

// SocketCAN's extended-frame flag and 29-bit id mask
const EFF_FLAG: u32 = 0x8000_0000;
const EFF_MASK: u32 = 0x1FFF_FFFF;

#[derive(Encode, Decode, Clone, Debug, PartialEq)]
pub enum DictValue {
    Bool(bool),
    I8(i8),
    I32(i32),
    I64(i64),
    F32(f32),
    F64(f64),
}

#[derive(Encode, Decode, Clone, Debug, PartialEq)]
pub enum Data {
    CanData(Vec<u8>),
    DictData(Vec<(String, DictValue)>),
}

#[derive(Encode, Decode, Clone, Debug, PartialEq)]
pub struct Frame {
    pub timestamp: f64,
    pub data: Data,
}

#[derive(Encode, Decode, Debug, PartialEq)]
pub struct Message {
    pub count: u32,
    pub frames: Vec<Frame>,
}

#[derive(Encode, Decode, Debug, PartialEq)]
pub enum Reply {
    /// `count` is the `Message` being answered; `hashes` are the most recent
    /// `ACK_LEN` frame hashes received, oldest first.
    Ack { count: u32, hashes: Vec<u8> },
    /// Frames going upstream (the Send button). The server ignores these.
    Frames(Message),
}

#[derive(Debug)]
pub struct TooLarge {
    pub size: usize,
    pub max: usize,
}

impl fmt::Display for TooLarge {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "encoded message is {} bytes, exceeds limit of {}",
            self.size, self.max
        )
    }
}

impl std::error::Error for TooLarge {}

impl Message {
    // Encode, failing if too big for mtu
    pub fn encode_checked(&self) -> Result<Vec<u8>, TooLarge> {
        let bytes = bitcode::encode(self);
        if bytes.len() > MTU {
            Err(TooLarge {
                size: bytes.len(),
                max: MTU,
            })
        } else {
            Ok(bytes)
        }
    }
}

struct Fnv(u64);

impl Fnv {
    fn new() -> Self {
        Fnv(FNV_OFFSET)
    }

    fn write(&mut self, bytes: &[u8]) {
        for &b in bytes {
            self.0 ^= b as u64;
            self.0 = self.0.wrapping_mul(FNV_PRIME);
        }
    }

    fn u8(&mut self, v: u8) { self.write(&[v]); }
    fn u32(&mut self, v: u32) { self.write(&v.to_le_bytes()); }
    fn u64(&mut self, v: u64) { self.write(&v.to_le_bytes()); }

    /// Lengths are always hashed as u32, never usize, so 32/64-bit targets agree.
    fn len(&mut self, n: usize) { self.u32(n as u32); }

    fn f32(&mut self, v: f32) { self.u32(v.to_bits()); }
    fn f64(&mut self, v: f64) { self.u64(v.to_bits()); }

    fn str(&mut self, s: &str) {
        self.len(s.len());
        self.write(s.as_bytes());
    }

    /// XOR-fold the 64-bit state down to 8 bits so every bit contributes.
    fn finish_u8(&self) -> u8 {
        let mut x = self.0;
        x ^= x >> 32;
        x ^= x >> 16;
        x ^= x >> 8;
        x as u8
    }
}

impl DictValue {
    fn hash_into(&self, h: &mut Fnv) {
        match self {
            DictValue::Bool(v) => { h.u8(0); h.u8(*v as u8); }
            DictValue::I8(v)   => { h.u8(1); h.u8(*v as u8); }
            DictValue::I32(v)  => { h.u8(2); h.u32(*v as u32); }
            DictValue::I64(v)  => { h.u8(3); h.u64(*v as u64); }
            DictValue::F32(v)  => { h.u8(4); h.f32(*v); }
            DictValue::F64(v)  => { h.u8(5); h.f64(*v); }
        }
    }
}

impl Data {
    fn hash_into(&self, h: &mut Fnv) {
        match self {
            Data::CanData(bytes) => {
                h.u8(0);
                h.len(bytes.len());
                h.write(bytes);
            }
            Data::DictData(entries) => {
                h.u8(1);
                h.len(entries.len());
                for (key, value) in entries {
                    h.str(key);
                    value.hash_into(h);
                }
            }
        }
    }
}

impl Frame {
    /// Platform-independent 8-bit hash of this frame.
    pub fn hash8(&self) -> u8 {
        let mut h = Fnv::new();
        h.f64(self.timestamp);
        self.data.hash_into(&mut h);
        h.finish_u8()
    }

    /// Builds a CAN frame. `data` beyond 8 bytes is cut off.
    pub fn can(timestamp: f64, id: u32, extended: bool, data: &[u8]) -> Self {
        let id = if extended {
            (id & EFF_MASK) | EFF_FLAG
        } else {
            id
        };
        let mut bytes = id.to_le_bytes().to_vec();
        bytes.extend_from_slice(&data[..data.len().min(8)]);
        Frame {
            timestamp,
            data: Data::CanData(bytes),
        }
    }
}

/// Splits `Data::CanData` into (id, extended, data); None if it is too short.
pub fn can_parts(bytes: &[u8]) -> Option<(u32, bool, &[u8])> {
    let (id, data) = bytes.split_first_chunk::<4>()?;
    let raw = u32::from_le_bytes(*id);
    let id = raw & EFF_MASK;
    Some((id, raw & EFF_FLAG != 0 || id > 0x7FF, data))
}

struct Pending {
    frame: Frame,
    hash: u8,
    /// `count` of the first `Message` this frame went out in.
    first_sent: Option<u32>,
}

/// Sender side: every frame not yet confirmed, oldest first. Each datagram
/// carries all of them, so the oldest are dropped when they no longer fit.
#[derive(Default)]
pub struct SendWindow {
    pending: VecDeque<Pending>,
    count: u32,
}

impl SendWindow {
    fn encode(&self) -> Result<Vec<u8>, TooLarge> {
        Message {
            count: self.count,
            frames: self.pending.iter().map(|p| p.frame.clone()).collect(),
        }
        .encode_checked()
    }

    /// Queues a frame. Returns a datagram to send right away when the window is
    /// full of frames that have never been sent, so none is dropped unsent.
    #[must_use]
    pub fn push(&mut self, frame: Frame) -> Option<Vec<u8>> {
        let hash = frame.hash8();
        self.pending.push_back(Pending {
            frame,
            hash,
            first_sent: None,
        });

        let mut full = None;
        while let Err(e) = self.encode() {
            if self.pending.len() == 1 {
                eprintln!("Dropping frame: {}", e);
                self.pending.clear();
            } else if self.pending[0].first_sent.is_some() {
                self.pending.pop_front();
            } else {
                let newest = self.pending.pop_back();
                full = self.datagram();
                self.pending.extend(newest);
            }
        }
        full
    }

    /// The next datagram: everything unconfirmed. None if there is nothing.
    pub fn datagram(&mut self) -> Option<Vec<u8>> {
        while !self.pending.is_empty() {
            match self.encode() {
                Ok(bytes) => {
                    let count = self.count;
                    for p in &mut self.pending {
                        p.first_sent.get_or_insert(count);
                    }
                    self.count = self.count.wrapping_add(1);
                    return Some(bytes);
                }
                // `count` itself can grow by a byte between calls
                Err(_) => {
                    self.pending.pop_front();
                }
            }
        }
        None
    }

    /// Drops confirmed frames. A hash only counts for frames that were in the
    /// acknowledged message, so an 8-bit collision can't confirm a lost frame.
    pub fn ack(&mut self, count: u32, hashes: &[u8]) {
        self.pending.retain(|p| {
            let in_message = p
                .first_sent
                .is_some_and(|first| count.wrapping_sub(first) < u32::MAX / 2);
            !(in_message && hashes.contains(&p.hash))
        });
    }
}

/// Receiver side: drops resent frames and builds the acks.
#[derive(Default)]
pub struct Receiver {
    recent: VecDeque<u8>,
    seen: VecDeque<Frame>,
}

impl Receiver {
    /// Takes one datagram; returns the frames not seen before (oldest first)
    /// and the acks to send back. A datagram can hold more than `ACK_LEN`
    /// frames, so there is one ack per `ACK_LEN` of them. Panics on dictionary data.
    pub fn receive(
        &mut self,
        datagram: &[u8],
    ) -> Result<(Vec<Frame>, Vec<Vec<u8>>), bitcode::Error> {
        let message: Message = bitcode::decode(datagram)?;
        let mut new = Vec::new();
        let mut acks = Vec::new();
        let total = message.frames.len();

        for (i, frame) in message.frames.into_iter().enumerate() {
            if matches!(frame.data, Data::DictData(_)) {
                panic!("Dictionary data received: only CAN data is supported");
            }

            // Resends are recorded again, otherwise a lost ack is never repaired
            self.recent.push_back(frame.hash8());
            if self.recent.len() > ACK_LEN {
                self.recent.pop_front();
            }

            // Compare whole frames: hashes are too short to identify one
            if !self.seen.contains(&frame) {
                self.seen.push_back(frame.clone());
                if self.seen.len() > DEDUPE_LEN {
                    self.seen.pop_front();
                }
                new.push(frame);
            }

            if (i + 1) % ACK_LEN == 0 || i + 1 == total {
                acks.push(bitcode::encode(&Reply::Ack {
                    count: message.count,
                    hashes: self.recent.iter().copied().collect(),
                }));
            }
        }

        Ok((new, acks))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(n: u32) -> Frame {
        Frame::can(1_797_000_000.0 + n as f64 * 0.001, 0x123, false, &n.to_le_bytes().repeat(2))
    }

    fn decode(bytes: &[u8]) -> Message {
        bitcode::decode(bytes).unwrap()
    }

    #[test]
    fn can_round_trip() {
        let f = Frame::can(1.0, 0x18FF_0001, true, &[1, 2, 3]);
        let Data::CanData(bytes) = &f.data else { panic!() };
        assert_eq!(can_parts(bytes), Some((0x18FF_0001, true, &[1u8, 2, 3][..])));
        assert_eq!(can_parts(&[1, 2]), None);
    }

    #[test]
    fn every_frame_is_sent_and_datagrams_are_full() {
        let mut window = SendWindow::default();
        let mut sent = Vec::new();
        let mut per_message = 0;
        for n in 0..5000 {
            if let Some(d) = window.push(frame(n)) {
                assert!(d.len() <= MTU && d.len() > MTU - 24, "{} bytes", d.len());
                let m = decode(&d);
                per_message = m.frames.len();
                sent.extend(m.frames);
            }
        }
        sent.extend(decode(&window.datagram().unwrap()).frames);
        for n in 0..5000 {
            assert!(sent.contains(&frame(n)), "frame {n} never sent");
        }
        println!("frames per full message: {per_message}");
    }

    #[test]
    fn lossy_link_delivers_in_order_without_duplicates() {
        let mut window = SendWindow::default();
        let mut receiver = Receiver::default();
        let mut got = Vec::new();
        for n in 0..2000u32 {
            assert!(window.push(frame(n)).is_none());
            let d = window.datagram().unwrap();
            if n % 3 == 0 {
                continue; // datagram lost
            }
            let (new, acks) = receiver.receive(&d).unwrap();
            got.extend(new);
            if n % 5 == 0 {
                continue; // acks lost
            }
            apply(&mut window, &acks);
        }
        if let Some(d) = window.datagram() {
            got.extend(receiver.receive(&d).unwrap().0);
        }
        assert_eq!(got, (0..2000).map(frame).collect::<Vec<_>>());
    }

    fn apply(window: &mut SendWindow, acks: &[Vec<u8>]) {
        for ack in acks {
            let Reply::Ack { count, hashes } = bitcode::decode(ack).unwrap() else {
                panic!()
            };
            assert!(hashes.len() <= ACK_LEN);
            window.ack(count, &hashes);
        }
    }

    #[test]
    fn a_full_datagram_is_confirmed_completely() {
        let mut window = SendWindow::default();
        let full = (0..100).find_map(|n| window.push(frame(n))).unwrap();
        assert!(decode(&full).frames.len() > ACK_LEN);
        let (_, acks) = Receiver::default().receive(&full).unwrap();
        apply(&mut window, &acks);
        // only the frame that didn't fit is left
        assert_eq!(decode(&window.datagram().unwrap()).frames.len(), 1);
    }

    #[test]
    fn colliding_hash_does_not_confirm_a_newer_frame() {
        let mut window = SendWindow::default();
        assert!(window.push(frame(0)).is_none());
        window.datagram().unwrap(); // message 0
        assert!(window.push(frame(1)).is_none());
        window.datagram().unwrap(); // message 1, lost
        // a late ack for message 0 that happens to contain frame 1's hash
        window.ack(0, &[frame(0).hash8(), frame(1).hash8()]);
        assert_eq!(decode(&window.datagram().unwrap()).frames, vec![frame(1)]);
    }

    #[test]
    fn hello_and_ping_are_not_replies() {
        assert!(bitcode::decode::<Reply>(b"Please connecto bro").is_err());
        assert!(bitcode::decode::<Reply>(b"timeout-ping").is_err());
    }

    #[test]
    #[should_panic(expected = "Dictionary")]
    fn dictionary_data_panics() {
        let m = Message {
            count: 0,
            frames: vec![Frame {
                timestamp: 0.0,
                data: Data::DictData(vec![("a".into(), DictValue::Bool(true))]),
            }],
        };
        let _ = Receiver::default().receive(&m.encode_checked().unwrap());
    }
}
