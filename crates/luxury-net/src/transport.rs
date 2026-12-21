//! UDP packet framing, `Sha256` keyed session MAC, multi-channel reliability/ordering
//! (`UnreliableSequenced`, `ReliableOrdered`, `ReliableUnordered`), and deterministic Network Simulator.

use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, VecDeque};
use std::io;
use std::net::{SocketAddr, ToSocketAddrs, UdpSocket};

pub const PROTOCOL_MAGIC: u16 = 0x4C58;
pub const MAX_PACKET_BYTES: usize = 1200;
const HEADER_LEN: usize = 11;
const MAC_TAG_LEN: usize = 8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ChannelKind {
    UnreliableSequenced = 0,
    ReliableOrdered = 1,
    ReliableUnordered = 2,
}

impl ChannelKind {
    pub fn from_u8(v: u8) -> Option<Self> {
        match v {
            0 => Some(Self::UnreliableSequenced),
            1 => Some(Self::ReliableOrdered),
            2 => Some(Self::ReliableUnordered),
            _ => None,
        }
    }
}

/// 256-bit pre-shared/session key used to compute per-packet 8-byte truncated SHA-256 MAC tags.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct SessionKey(pub [u8; 32]);

impl Default for SessionKey {
    fn default() -> Self {
        Self([0x5A; 32])
    }
}

pub fn compute_packet_tag(key: &SessionKey, body: &[u8]) -> [u8; MAC_TAG_LEN] {
    let mut hasher = Sha256::new();
    hasher.update(key.0);
    hasher.update(body);
    let digest = hasher.finalize();
    let mut tag = [0u8; MAC_TAG_LEN];
    tag.copy_from_slice(&digest[..MAC_TAG_LEN]);
    tag
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PacketHeader {
    pub protocol_magic: u16,
    pub seq: u16,
    pub ack: u16,
    pub ack_bits: u32,
    pub channel: ChannelKind,
    pub msg_seq: u16,
}

impl PacketHeader {
    pub fn encode(&self, out: &mut Vec<u8>) {
        out.extend_from_slice(&self.protocol_magic.to_le_bytes());
        out.extend_from_slice(&self.seq.to_le_bytes());
        out.extend_from_slice(&self.ack.to_le_bytes());
        out.extend_from_slice(&self.ack_bits.to_le_bytes());
        out.push(self.channel as u8);
        out.extend_from_slice(&self.msg_seq.to_le_bytes());
    }

    pub fn decode(bytes: &[u8]) -> Option<Self> {
        if bytes.len() < HEADER_LEN + 2 {
            return None;
        }
        let magic = u16::from_le_bytes([bytes[0], bytes[1]]);
        if magic != PROTOCOL_MAGIC {
            return None;
        }
        let seq = u16::from_le_bytes([bytes[2], bytes[3]]);
        let ack = u16::from_le_bytes([bytes[4], bytes[5]]);
        let ack_bits = u32::from_le_bytes([bytes[6], bytes[7], bytes[8], bytes[9]]);
        let channel = ChannelKind::from_u8(bytes[10])?;
        let msg_seq = u16::from_le_bytes([bytes[11], bytes[12]]);
        Some(Self {
            protocol_magic: magic,
            seq,
            ack,
            ack_bits,
            channel,
            msg_seq,
        })
    }
}

#[inline]
fn seq_gt(a: u16, b: u16) -> bool {
    let diff = a.wrapping_sub(b);
    diff != 0 && diff < 32768
}

#[derive(Debug, Clone)]
struct PendingReliable {
    seq: u16,
    channel: ChannelKind,
    msg_seq: u16,
    payload: Vec<u8>,
    last_sent_ms: f64,
}

/// Per-peer UDP reliability, sequencing, RTT estimation, and ordered delivery state machine.
#[derive(Debug, Clone)]
pub struct ReliableEndpoint {
    next_send_seq: u16,
    next_unreliable_msg_seq: u16,
    next_reliable_ord_msg_seq: u16,
    next_reliable_unord_msg_seq: u16,

    remote_seq: u16,
    has_remote: bool,
    remote_ack_bits: u32,

    last_unreliable_recv: u16,
    has_unreliable_recv: bool,

    next_expected_ordered: u16,
    ordered_holdback: BTreeMap<u16, Vec<u8>>,
    delivered_ordered: VecDeque<Vec<u8>>,
    delivered_unreliable: VecDeque<Vec<u8>>,
    received_reliable_seqs: VecDeque<u16>,

    pending_reliable: Vec<PendingReliable>,
    send_times_ms: BTreeMap<u16, f64>,
    pub srtt_ms: f64,
    pub rttvar_ms: f64,
}

impl Default for ReliableEndpoint {
    fn default() -> Self {
        Self {
            next_send_seq: 1,
            next_unreliable_msg_seq: 1,
            next_reliable_ord_msg_seq: 1,
            next_reliable_unord_msg_seq: 1,
            remote_seq: 0,
            has_remote: false,
            remote_ack_bits: 0,
            last_unreliable_recv: 0,
            has_unreliable_recv: false,
            next_expected_ordered: 1,
            ordered_holdback: BTreeMap::new(),
            delivered_ordered: VecDeque::new(),
            delivered_unreliable: VecDeque::new(),
            received_reliable_seqs: VecDeque::new(),
            pending_reliable: Vec::new(),
            send_times_ms: BTreeMap::new(),
            srtt_ms: 50.0,
            rttvar_ms: 25.0,
        }
    }
}

impl ReliableEndpoint {
    pub fn pending_reliable_count(&self) -> usize {
        self.pending_reliable.len()
    }

    pub fn rto_ms(&self) -> f64 {
        (self.srtt_ms + 4.0 * self.rttvar_ms).clamp(60.0, 1000.0)
    }

    pub fn build_packet(
        &mut self,
        channel: ChannelKind,
        payload: &[u8],
        now_ms: f64,
        key: &SessionKey,
    ) -> Vec<u8> {
        let msg_seq = match channel {
            ChannelKind::UnreliableSequenced => {
                let s = self.next_unreliable_msg_seq;
                self.next_unreliable_msg_seq = self.next_unreliable_msg_seq.wrapping_add(1);
                s
            }
            ChannelKind::ReliableOrdered => {
                let s = self.next_reliable_ord_msg_seq;
                self.next_reliable_ord_msg_seq = self.next_reliable_ord_msg_seq.wrapping_add(1);
                s
            }
            ChannelKind::ReliableUnordered => {
                let s = self.next_reliable_unord_msg_seq;
                self.next_reliable_unord_msg_seq = self.next_reliable_unord_msg_seq.wrapping_add(1);
                s
            }
        };
        let pkt = self.encode_with_seq(self.next_send_seq, channel, msg_seq, payload, now_ms, key);
        if channel != ChannelKind::UnreliableSequenced {
            self.pending_reliable.push(PendingReliable {
                seq: self.next_send_seq,
                channel,
                msg_seq,
                payload: payload.to_vec(),
                last_sent_ms: now_ms,
            });
        }
        self.next_send_seq = self.next_send_seq.wrapping_add(1);
        pkt
    }

    fn encode_with_seq(
        &mut self,
        seq: u16,
        channel: ChannelKind,
        msg_seq: u16,
        payload: &[u8],
        now_ms: f64,
        key: &SessionKey,
    ) -> Vec<u8> {
        let header = PacketHeader {
            protocol_magic: PROTOCOL_MAGIC,
            seq,
            ack: self.remote_seq,
            ack_bits: self.remote_ack_bits,
            channel,
            msg_seq,
        };
        let mut frame = Vec::with_capacity(HEADER_LEN + 2 + payload.len() + MAC_TAG_LEN);
        header.encode(&mut frame);
        frame.extend_from_slice(payload);
        let tag = compute_packet_tag(key, &frame);
        frame.extend_from_slice(&tag);
        self.send_times_ms.insert(seq, now_ms);
        if self.send_times_ms.len() > 256 {
            let first = *self.send_times_ms.keys().next().unwrap_or(&0);
            self.send_times_ms.remove(&first);
        }
        frame
    }

    pub fn collect_retransmits(&mut self, now_ms: f64, key: &SessionKey) -> Vec<Vec<u8>> {
        let rto = self.rto_ms();
        let mut to_resend = Vec::new();
        for item in &mut self.pending_reliable {
            if now_ms - item.last_sent_ms >= rto {
                item.last_sent_ms = now_ms;
                to_resend.push((item.seq, item.channel, item.msg_seq, item.payload.clone()));
            }
        }
        to_resend
            .into_iter()
            .map(|(old_seq, ch, msg_seq, payload)| {
                let new_seq = self.next_send_seq;
                self.next_send_seq = self.next_send_seq.wrapping_add(1);
                if let Some(entry) = self.pending_reliable.iter_mut().find(|p| p.seq == old_seq) {
                    entry.seq = new_seq;
                }
                self.encode_with_seq(new_seq, ch, msg_seq, &payload, now_ms, key)
            })
            .collect()
    }

    pub fn receive_packet(&mut self, raw: &[u8], now_ms: f64, key: &SessionKey) -> bool {
        if raw.len() < HEADER_LEN + 2 + MAC_TAG_LEN {
            return false;
        }
        let body_len = raw.len() - MAC_TAG_LEN;
        let (body, tag_slice) = raw.split_at(body_len);
        if compute_packet_tag(key, body) != tag_slice {
            return false;
        }
        let Some(hdr) = PacketHeader::decode(body) else {
            return false;
        };
        let payload = &body[HEADER_LEN + 2..];

        // Process remote ACKs against our send buffer.
        self.process_ack(hdr.ack, hdr.ack_bits, now_ms);

        // Update our receive sequence window.
        if !self.has_remote {
            self.has_remote = true;
            self.remote_seq = hdr.seq;
            self.remote_ack_bits = 0;
        } else if seq_gt(hdr.seq, self.remote_seq) {
            let delta = hdr.seq.wrapping_sub(self.remote_seq);
            self.remote_ack_bits = if delta < 32 {
                (self.remote_ack_bits << delta) | (1u32 << (delta - 1))
            } else {
                0
            };
            self.remote_seq = hdr.seq;
        } else if hdr.seq != self.remote_seq {
            let delta = self.remote_seq.wrapping_sub(hdr.seq);
            if (1..=32).contains(&delta) {
                self.remote_ack_bits |= 1u32 << (delta - 1);
            }
        }

        match hdr.channel {
            ChannelKind::UnreliableSequenced => {
                if !self.has_unreliable_recv || seq_gt(hdr.msg_seq, self.last_unreliable_recv) {
                    self.has_unreliable_recv = true;
                    self.last_unreliable_recv = hdr.msg_seq;
                    if !payload.is_empty() {
                        self.delivered_unreliable.push_back(payload.to_vec());
                    }
                }
            }
            ChannelKind::ReliableOrdered => {
                if !self.received_reliable_seqs.contains(&hdr.msg_seq)
                    && (hdr.msg_seq == self.next_expected_ordered
                        || seq_gt(hdr.msg_seq, self.next_expected_ordered))
                {
                    self.ordered_holdback.insert(hdr.msg_seq, payload.to_vec());
                    while let Some(msg) = self.ordered_holdback.remove(&self.next_expected_ordered)
                    {
                        if !msg.is_empty() {
                            self.delivered_ordered.push_back(msg);
                        }
                        self.next_expected_ordered = self.next_expected_ordered.wrapping_add(1);
                    }
                }
            }
            ChannelKind::ReliableUnordered => {
                let dedup_id = hdr.msg_seq.wrapping_add(32768);
                if !self.received_reliable_seqs.contains(&dedup_id) {
                    self.received_reliable_seqs.push_back(dedup_id);
                    if self.received_reliable_seqs.len() > 512 {
                        self.received_reliable_seqs.pop_front();
                    }
                    if !payload.is_empty() {
                        self.delivered_unreliable.push_back(payload.to_vec());
                    }
                }
            }
        }
        true
    }

    pub fn pop_ordered(&mut self) -> Option<Vec<u8>> {
        self.delivered_ordered.pop_front()
    }

    pub fn pop_unordered(&mut self) -> Option<Vec<u8>> {
        self.delivered_unreliable.pop_front()
    }

    fn process_ack(&mut self, ack: u16, ack_bits: u32, now_ms: f64) {
        let acked = |seq: u16| -> bool {
            if seq == ack {
                return true;
            }
            let diff = ack.wrapping_sub(seq);
            (1..=32).contains(&diff) && ((ack_bits >> (diff - 1)) & 1) != 0
        };
        if let Some(sent_at) = self.send_times_ms.remove(&ack) {
            let sample = (now_ms - sent_at).max(1.0);
            self.rttvar_ms = 0.75 * self.rttvar_ms + 0.25 * (self.srtt_ms - sample).abs();
            self.srtt_ms = 0.875 * self.srtt_ms + 0.125 * sample;
        }
        self.pending_reliable.retain(|item| !acked(item.seq));
    }
}

/// Non-blocking `std::net::UdpSocket` wrapper bounded to `MAX_PACKET_BYTES`.
pub struct UdpTransport {
    socket: UdpSocket,
    recv_scratch: [u8; MAX_PACKET_BYTES + 64],
}

impl UdpTransport {
    pub fn bind<A: ToSocketAddrs>(addr: A) -> io::Result<Self> {
        let socket = UdpSocket::bind(addr)?;
        socket.set_nonblocking(true)?;
        Ok(Self {
            socket,
            recv_scratch: [0u8; MAX_PACKET_BYTES + 64],
        })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.socket.local_addr()
    }

    pub fn send_to(&self, addr: SocketAddr, packet: &[u8]) -> io::Result<usize> {
        if packet.len() > MAX_PACKET_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "packet exceeds MAX_PACKET_BYTES",
            ));
        }
        self.socket.send_to(packet, addr)
    }

    pub fn recv_from(&mut self) -> io::Result<Option<(SocketAddr, Vec<u8>)>> {
        match self.socket.recv_from(&mut self.recv_scratch) {
            Ok((n, addr)) => Ok(Some((addr, self.recv_scratch[..n].to_vec()))),
            Err(e) if e.kind() == io::ErrorKind::WouldBlock => Ok(None),
            Err(e) => Err(e),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct NetworkSimConfig {
    pub loss_rate: f32,
    pub base_rtt_ms: f32,
    pub jitter_ms: f32,
    pub out_of_order_rate: f32,
    pub duplicate_rate: f32,
    pub seed: u64,
}

impl Default for NetworkSimConfig {
    fn default() -> Self {
        Self {
            loss_rate: 0.0,
            base_rtt_ms: 40.0,
            jitter_ms: 10.0,
            out_of_order_rate: 0.0,
            duplicate_rate: 0.0,
            seed: 0x9E37_79B9_7F4A_7C15,
        }
    }
}

/// Deterministic packet-loss / RTT / jitter / reorder / duplicate channel simulator for CI tests.
pub struct NetworkConditionSimulator {
    cfg: NetworkSimConfig,
    rng: u64,
    in_flight: Vec<(f64, Vec<u8>)>,
}

impl NetworkConditionSimulator {
    pub fn new(cfg: NetworkSimConfig) -> Self {
        Self {
            cfg,
            rng: cfg.seed.max(1),
            in_flight: Vec::new(),
        }
    }

    fn next_unit(&mut self) -> f32 {
        let mut x = self.rng;
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        self.rng = x;
        ((x >> 40) as f32) / 16_777_216.0
    }

    pub fn send(&mut self, packet: Vec<u8>, now_ms: f64) {
        if self.next_unit() < self.cfg.loss_rate {
            return;
        }
        let one_way = f64::from(self.cfg.base_rtt_ms * 0.5);
        let jitter = f64::from(self.next_unit() * self.cfg.jitter_ms);
        let reorder_delay = if self.next_unit() < self.cfg.out_of_order_rate {
            28.0
        } else {
            0.0
        };
        let deliver_at = now_ms + one_way + jitter + reorder_delay;
        if self.next_unit() < self.cfg.duplicate_rate {
            self.in_flight.push((deliver_at + 3.0, packet.clone()));
        }
        self.in_flight.push((deliver_at, packet));
    }

    pub fn drain_ready(&mut self, now_ms: f64) -> Vec<Vec<u8>> {
        self.in_flight.sort_by(|a, b| a.0.total_cmp(&b.0));
        let split = self.in_flight.partition_point(|(t, _)| *t <= now_ms);
        self.in_flight.drain(..split).map(|(_, pkt)| pkt).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reliable_ordered_delivers_all_200_messages_under_20pct_loss_and_jitter() {
        let key = SessionKey([0x7E; 32]);
        let mut sender = ReliableEndpoint::default();
        let mut receiver = ReliableEndpoint::default();
        let sim_cfg = NetworkSimConfig {
            loss_rate: 0.20,
            base_rtt_ms: 50.0,
            jitter_ms: 20.0,
            out_of_order_rate: 0.15,
            duplicate_rate: 0.10,
            seed: 42,
        };
        let mut s_to_r = NetworkConditionSimulator::new(sim_cfg);
        let mut r_to_s = NetworkConditionSimulator::new(NetworkSimConfig {
            seed: 99,
            ..sim_cfg
        });

        let mut received = Vec::new();
        for i in 0..200u32 {
            let pkt = sender.build_packet(
                ChannelKind::ReliableOrdered,
                &i.to_le_bytes(),
                f64::from(i) * 10.0,
                &key,
            );
            s_to_r.send(pkt, f64::from(i) * 10.0);
        }

        let mut now_ms = 0.0f64;
        for _ in 0..600 {
            now_ms += 15.0;
            for pkt in s_to_r.drain_ready(now_ms) {
                receiver.receive_packet(&pkt, now_ms, &key);
                while let Some(msg) = receiver.pop_ordered() {
                    received.push(u32::from_le_bytes(msg.try_into().unwrap()));
                }
            }
            // Receiver piggybacks acks on lightweight keepalive packets.
            let ack_pkt =
                receiver.build_packet(ChannelKind::UnreliableSequenced, &[], now_ms, &key);
            r_to_s.send(ack_pkt, now_ms);
            for pkt in r_to_s.drain_ready(now_ms) {
                sender.receive_packet(&pkt, now_ms, &key);
            }
            for retx in sender.collect_retransmits(now_ms, &key) {
                s_to_r.send(retx, now_ms);
            }
            if received.len() == 200 && sender.pending_reliable_count() == 0 {
                break;
            }
        }

        assert_eq!(
            received.len(),
            200,
            "all 200 reliable ordered messages must arrive"
        );
        let expected: Vec<u32> = (0..200).collect();
        assert_eq!(received, expected, "strict FIFO order must be preserved");
    }

    #[test]
    fn session_mac_rejects_tampered_packets() {
        let key = SessionKey([0xAA; 32]);
        let mut tx = ReliableEndpoint::default();
        let mut rx = ReliableEndpoint::default();
        let mut pkt = tx.build_packet(ChannelKind::ReliableOrdered, b"hello", 0.0, &key);
        pkt[HEADER_LEN + 2] ^= 0xFF;
        assert!(!rx.receive_packet(&pkt, 10.0, &key));
    }
}
