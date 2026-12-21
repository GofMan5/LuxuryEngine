//! Shared wire protocol constants and codecs for `DedicatedServer` and `NetClient3D`.

use crate::{BitReader, BitWriter, NetworkId, TickInput};

pub const MSG_CONNECT: u8 = 1;
pub const MSG_INPUT: u8 = 2;
pub const MSG_DISCONNECT: u8 = 3;
pub const MSG_WELCOME: u8 = 10;
pub const MSG_SNAPSHOT: u8 = 11;
pub const MSG_KICK: u8 = 12;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WelcomeMessage {
    pub client_id: u64,
    pub net_id: NetworkId,
    pub server_tick: u64,
}

pub fn encode_welcome(client_id: u64, net_id: NetworkId, server_tick: u64) -> Vec<u8> {
    let mut w = BitWriter::with_capacity_bytes(32);
    w.write_u8(MSG_WELCOME);
    w.write_var_u64(client_id);
    w.write_var_u64(net_id.0);
    w.write_var_u64(server_tick);
    w.into_bytes()
}

pub fn decode_welcome(msg: &[u8]) -> Option<WelcomeMessage> {
    if msg.first().copied() != Some(MSG_WELCOME) {
        return None;
    }
    let mut r = BitReader::new(&msg[1..]);
    let client_id = r.read_var_u64().ok()?;
    let net_id = NetworkId(r.read_var_u64().ok()?);
    let server_tick = r.read_var_u64().ok()?;
    Some(WelcomeMessage {
        client_id,
        net_id,
        server_tick,
    })
}

pub fn encode_input(input: TickInput, ack_tick: u64) -> Vec<u8> {
    let mut w = BitWriter::with_capacity_bytes(24);
    w.write_u8(MSG_INPUT);
    w.write_var_u64(input.tick);
    w.write_u8(input.move_xz[0] as u8);
    w.write_u8(input.move_xz[1] as u8);
    w.write_u16(input.yaw_q16 as u16);
    w.write_u16(input.buttons);
    w.write_var_u64(ack_tick);
    w.into_bytes()
}

pub fn decode_input(msg: &[u8]) -> Option<(TickInput, u64)> {
    if msg.first().copied() != Some(MSG_INPUT) {
        return None;
    }
    let mut r = BitReader::new(&msg[1..]);
    let tick = r.read_var_u64().ok()?;
    let mx = r.read_u8().ok()? as i8;
    let mz = r.read_u8().ok()? as i8;
    let yaw = r.read_u16().ok()? as i16;
    let buttons = r.read_u16().ok()?;
    let ack_tick = r.read_var_u64().ok()?;
    Some((
        TickInput {
            tick,
            move_xz: [mx, mz],
            yaw_q16: yaw,
            buttons,
        },
        ack_tick,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn welcome_and_input_roundtrip_exact() {
        let w = encode_welcome(7, NetworkId(1007), 42);
        let decoded_w = decode_welcome(&w).expect("welcome decode");
        assert_eq!(decoded_w.client_id, 7);
        assert_eq!(decoded_w.net_id, NetworkId(1007));
        assert_eq!(decoded_w.server_tick, 42);

        let inp = TickInput {
            tick: 19,
            move_xz: [-127, 64],
            yaw_q16: -1024,
            buttons: 0x05,
        };
        let encoded = encode_input(inp, 17);
        let (decoded_inp, ack) = decode_input(&encoded).expect("input decode");
        assert_eq!(decoded_inp, inp);
        assert_eq!(ack, 17);
    }
}
