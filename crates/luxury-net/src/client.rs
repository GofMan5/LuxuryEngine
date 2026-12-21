//! Live UDP multiplayer client (`NetClient3D`) integrating `UdpTransport`, `ReliableEndpoint`,
//! `ClientPredictor`, `decode_delta_snapshot`, and `EntityInterpolator`.

use crate::{
    ChannelKind, ClientPredictor, EntityInterpolator, EntityNetState, MSG_CONNECT, MSG_DISCONNECT,
    MSG_KICK, MSG_SNAPSHOT, MSG_WELCOME, NetworkId, PredictedState, ReliableEndpoint, SessionKey,
    TickInput, UdpTransport, decode_delta_snapshot, decode_welcome, encode_input,
};
use glam::{Quat, Vec3};
use std::collections::HashMap;
use std::io;
use std::net::{SocketAddr, ToSocketAddrs};

pub struct NetClient3D {
    transport: UdpTransport,
    server_addr: SocketAddr,
    session_key: SessionKey,
    endpoint: ReliableEndpoint,
    pub predictor: ClientPredictor,
    interpolators: HashMap<NetworkId, EntityInterpolator>,
    remote_states: HashMap<NetworkId, EntityNetState>,
    local_client_id: Option<u64>,
    local_net_id: Option<NetworkId>,
    last_server_tick: u64,
    client_tick: u64,
    elapsed_ms: f64,
    connected: bool,
}

impl NetClient3D {
    pub fn connect(server_addr: &str, session_key: SessionKey) -> io::Result<Self> {
        let addr = server_addr
            .to_socket_addrs()?
            .next()
            .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "invalid server address"))?;
        let bind_addr = if addr.is_ipv6() {
            "[::]:0"
        } else {
            "0.0.0.0:0"
        };
        let transport = UdpTransport::bind(bind_addr)?;
        let mut endpoint = ReliableEndpoint::default();
        let pkt = endpoint.build_packet(
            ChannelKind::ReliableOrdered,
            &[MSG_CONNECT],
            0.0,
            &session_key,
        );
        transport.send_to(addr, &pkt)?;
        Ok(Self {
            transport,
            server_addr: addr,
            session_key,
            endpoint,
            predictor: ClientPredictor::new(Vec3::ZERO, 5.5),
            interpolators: HashMap::new(),
            remote_states: HashMap::new(),
            local_client_id: None,
            local_net_id: None,
            last_server_tick: 0,
            client_tick: 0,
            elapsed_ms: 0.0,
            connected: false,
        })
    }

    pub fn is_connected(&self) -> bool {
        self.connected
    }

    pub fn local_client_id(&self) -> Option<u64> {
        self.local_client_id
    }

    pub fn local_net_id(&self) -> Option<NetworkId> {
        self.local_net_id
    }

    pub fn last_server_tick(&self) -> u64 {
        self.last_server_tick
    }

    pub fn remote_count(&self) -> usize {
        self.remote_states
            .keys()
            .filter(|&&id| Some(id) != self.local_net_id)
            .count()
    }

    pub fn local_predicted_pos(&self) -> [f32; 3] {
        self.predictor.smoothed_render_pos().to_array()
    }

    pub fn poll_and_send(
        &mut self,
        dt_secs: f32,
        move_xz: [f32; 2],
        yaw_rad: f32,
        buttons: u16,
    ) -> io::Result<usize> {
        let dt = dt_secs.clamp(0.0001, 0.25);
        self.elapsed_ms += f64::from(dt) * 1000.0;

        while let Some((src, raw)) = self.transport.recv_from()? {
            if src != self.server_addr {
                continue;
            }
            if !self
                .endpoint
                .receive_packet(&raw, self.elapsed_ms, &self.session_key)
            {
                continue;
            }
            let mut msgs = Vec::new();
            while let Some(m) = self.endpoint.pop_ordered() {
                msgs.push(m);
            }
            while let Some(m) = self.endpoint.pop_unordered() {
                msgs.push(m);
            }
            for msg in msgs {
                self.handle_server_message(&msg);
            }
        }

        if self.connected {
            self.client_tick = self.client_tick.wrapping_add(1);
            let mx = (move_xz[0].clamp(-1.0, 1.0) * 127.0).round() as i8;
            let mz = (move_xz[1].clamp(-1.0, 1.0) * 127.0).round() as i8;
            let yaw_norm = yaw_rad.rem_euclid(std::f32::consts::TAU) / std::f32::consts::TAU;
            let yaw_q16 = ((yaw_norm - 0.5) * 65534.0)
                .round()
                .clamp(-32767.0, 32767.0) as i16;
            let input = TickInput {
                tick: self.client_tick,
                move_xz: [mx, mz],
                yaw_q16,
                buttons,
            };
            self.predictor.push_and_predict(input, dt);
            self.predictor.decay_visual_error(dt);
            let payload = encode_input(input, self.last_server_tick);
            let pkt = self.endpoint.build_packet(
                ChannelKind::UnreliableSequenced,
                &payload,
                self.elapsed_ms,
                &self.session_key,
            );
            let _ = self.transport.send_to(self.server_addr, &pkt);
        }

        for retx in self
            .endpoint
            .collect_retransmits(self.elapsed_ms, &self.session_key)
        {
            let _ = self.transport.send_to(self.server_addr, &retx);
        }

        Ok(self.remote_states.len())
    }

    pub fn remote_peer_boxes(&self) -> Vec<(NetworkId, [f32; 3], [f32; 4])> {
        let render_time = self.elapsed_ms * 0.001;
        let mut out = Vec::new();
        for (&id, state) in &self.remote_states {
            if Some(id) == self.local_net_id {
                continue;
            }
            if let Some(interp) = self.interpolators.get(&id)
                && let Some((pos, rot)) = interp.sample(render_time)
            {
                out.push((id, pos.to_array(), rot.to_array()));
            } else {
                out.push((id, state.world_pos(), state.rotation.to_array()));
            }
        }
        out.sort_by_key(|(id, _, _)| id.0);
        out
    }

    pub fn disconnect(&mut self) {
        if self.connected {
            let pkt = self.endpoint.build_packet(
                ChannelKind::ReliableOrdered,
                &[MSG_DISCONNECT],
                self.elapsed_ms,
                &self.session_key,
            );
            let _ = self.transport.send_to(self.server_addr, &pkt);
            self.connected = false;
        }
    }

    fn handle_server_message(&mut self, msg: &[u8]) {
        let Some(&kind) = msg.first() else {
            return;
        };
        match kind {
            MSG_WELCOME => {
                if let Some(w) = decode_welcome(msg) {
                    self.local_client_id = Some(w.client_id);
                    self.local_net_id = Some(w.net_id);
                    self.last_server_tick = w.server_tick;
                    self.connected = true;
                }
            }
            MSG_SNAPSHOT => {
                if msg.len() > 1
                    && let Ok(snap) = decode_delta_snapshot(&msg[1..])
                {
                    if snap.tick > self.last_server_tick {
                        self.last_server_tick = snap.tick;
                    }
                    let ts = self.elapsed_ms * 0.001;
                    for upd in snap.updates {
                        let mut cur =
                            self.remote_states
                                .get(&upd.id)
                                .copied()
                                .unwrap_or(EntityNetState {
                                    id: upd.id,
                                    cell: [0, 0, 0],
                                    local_pos: [0.0; 3],
                                    rotation: Quat::IDENTITY,
                                    velocity: [0.0; 3],
                                    flags: 0,
                                    health_q8: 255,
                                    anim_state: 0,
                                });
                        if let (Some(c), Some(p)) = (upd.cell, upd.local_pos) {
                            cur.cell = c;
                            cur.local_pos = p;
                        }
                        if let Some(r) = upd.rotation {
                            cur.rotation = r;
                        }
                        if let Some(v) = upd.velocity {
                            cur.velocity = v;
                        }
                        if let Some(f) = upd.flags {
                            cur.flags = f;
                        }
                        if let Some(h) = upd.health_q8 {
                            cur.health_q8 = h;
                        }
                        if let Some(a) = upd.anim_state {
                            cur.anim_state = a;
                        }
                        let pos = Vec3::from(cur.world_pos());
                        let rot = cur.rotation;
                        if Some(upd.id) == self.local_net_id {
                            self.predictor.reconcile(
                                PredictedState {
                                    tick: snap.tick,
                                    position: pos,
                                    velocity: Vec3::from(cur.velocity),
                                    grounded: (cur.flags & 1) != 0,
                                },
                                1.0 / 30.0,
                            );
                        }
                        self.remote_states.insert(upd.id, cur);
                        self.interpolators
                            .entry(upd.id)
                            .or_default()
                            .push_snapshot(ts, pos, rot);
                    }
                    for despawn_id in snap.despawns {
                        self.remote_states.remove(&despawn_id);
                        self.interpolators.remove(&despawn_id);
                    }
                }
            }
            MSG_KICK => {
                self.connected = false;
            }
            _ => {}
        }
    }
}
