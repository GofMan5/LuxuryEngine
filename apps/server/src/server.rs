//! Authoritative headless dedicated server (`UdpTransport`, fixed 30/60 Hz `FixedClock`,
//! `World3D`, `SpatialAoiGrid` + delta snapshots, `HitboxHistory`, `ServerAntiCheat`, RCON).

use glam::Vec3;
use luxury_core::FixedClock;
use luxury_net::{
    AsyncCheckpointSaver, BitWriter, ChannelKind, ClientDeltaBaseline, EntityNetState,
    HitboxHistory, HitboxSample, NetworkId, ReliableEndpoint, ServerAntiCheat, SessionKey,
    SpatialAoiGrid, TickInput, UdpTransport, WORLD_DELTA_VERSION, WorldDeltaEntry,
    WorldDeltaSnapshot, decode_input, encode_welcome,
};
pub use luxury_net::{MSG_CONNECT, MSG_DISCONNECT, MSG_INPUT, MSG_KICK, MSG_SNAPSHOT, MSG_WELCOME};
use luxury_runtime::{Body3D, Move3D, World3D};
use std::collections::HashMap;
use std::io;
use std::net::SocketAddr;
use std::path::PathBuf;
use std::time::Duration;
use uuid::Uuid;

#[derive(Debug, Clone)]
pub struct ServerConfig {
    pub bind_addr: String,
    pub tick_rate_hz: u32,
    pub max_clients: usize,
    pub client_timeout_secs: f32,
    pub session_key: SessionKey,
    pub rcon_token: Option<String>,
    pub checkpoint_path: Option<PathBuf>,
    pub max_anticheat_violations: u32,
}

impl Default for ServerConfig {
    fn default() -> Self {
        Self {
            bind_addr: "127.0.0.1:7777".to_owned(),
            tick_rate_hz: 30,
            max_clients: 100,
            client_timeout_secs: 15.0,
            session_key: SessionKey::default(),
            rcon_token: None,
            checkpoint_path: None,
            max_anticheat_violations: 5,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RconCommand {
    Status,
    ListClients,
    Kick(u64),
    SaveCheckpoint,
}

struct ClientSession {
    addr: SocketAddr,
    client_id: u64,
    net_id: NetworkId,
    body_id: Uuid,
    endpoint: ReliableEndpoint,
    baseline: ClientDeltaBaseline,
    last_heard_ms: f64,
    last_input: TickInput,
    air_secs: f32,
    violations: u32,
}

pub struct DedicatedServer {
    config: ServerConfig,
    transport: UdpTransport,
    clock: FixedClock,
    pub world: World3D,
    clients_by_addr: HashMap<SocketAddr, u64>,
    sessions: HashMap<u64, ClientSession>,
    next_client_id: u64,
    tick: u64,
    elapsed_ms: f64,
    aoi_grid: SpatialAoiGrid,
    hitbox_history: HitboxHistory,
    anticheat: ServerAntiCheat,
    checkpoint_saver: Option<AsyncCheckpointSaver>,
}

impl DedicatedServer {
    pub fn bind(config: ServerConfig, world: World3D) -> io::Result<Self> {
        let transport = UdpTransport::bind(&config.bind_addr)?;
        let hz = config.tick_rate_hz.clamp(10, 120);
        let step = Duration::from_secs_f64(1.0 / f64::from(hz));
        let clock = FixedClock::new(
            step,
            Duration::from_millis(100),
            std::num::NonZeroU32::new(8).expect("non-zero"),
        )
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidInput, format!("{e:?}")))?;
        let checkpoint_saver = config
            .checkpoint_path
            .as_ref()
            .map(|p| AsyncCheckpointSaver::spawn(p.clone()));
        Ok(Self {
            config,
            transport,
            clock,
            world,
            clients_by_addr: HashMap::new(),
            sessions: HashMap::new(),
            next_client_id: 1,
            tick: 0,
            elapsed_ms: 0.0,
            aoi_grid: SpatialAoiGrid::default(),
            hitbox_history: HitboxHistory::default(),
            anticheat: ServerAntiCheat::default(),
            checkpoint_saver,
        })
    }

    pub fn local_addr(&self) -> io::Result<SocketAddr> {
        self.transport.local_addr()
    }

    pub fn client_count(&self) -> usize {
        self.sessions.len()
    }

    pub fn tick(&self) -> u64 {
        self.tick
    }

    pub fn execute_rcon(&mut self, token: &str, cmd: RconCommand) -> Result<String, &'static str> {
        let Some(expected) = self.config.rcon_token.as_deref() else {
            return Err("RCON_DISABLED");
        };
        if token != expected || expected.is_empty() {
            return Err("RCON_UNAUTHORIZED");
        }
        match cmd {
            RconCommand::Status => Ok(format!(
                "tick={} clients={} max_clients={}",
                self.tick,
                self.sessions.len(),
                self.config.max_clients
            )),
            RconCommand::ListClients => {
                let ids: Vec<String> = self.sessions.keys().map(|id| id.to_string()).collect();
                Ok(ids.join(","))
            }
            RconCommand::Kick(cid) => {
                if self.remove_client(cid, "kicked by rcon") {
                    Ok(format!("kicked {cid}"))
                } else {
                    Err("CLIENT_NOT_FOUND")
                }
            }
            RconCommand::SaveCheckpoint => {
                let queued = self.trigger_checkpoint();
                Ok(format!("checkpoint_queued={queued}"))
            }
        }
    }

    fn trigger_checkpoint(&self) -> bool {
        let Some(saver) = &self.checkpoint_saver else {
            return false;
        };
        let mut entries = Vec::with_capacity(self.sessions.len());
        for s in self.sessions.values() {
            if let Some(body) = self.world.body(s.body_id) {
                entries.push(WorldDeltaEntry {
                    id: s.body_id,
                    kind: "player".to_owned(),
                    position: body.position,
                    rotation_xyzw: body.rotation.to_array(),
                    state_json: format!("{{\"client_id\":{}}}", s.client_id),
                });
            }
        }
        saver.enqueue(WorldDeltaSnapshot {
            format_version: WORLD_DELTA_VERSION,
            tick: self.tick,
            saved_unix_ms: self.elapsed_ms as u64,
            entries,
        })
    }

    fn remove_client(&mut self, client_id: u64, reason: &str) -> bool {
        let Some(mut sess) = self.sessions.remove(&client_id) else {
            return false;
        };
        self.clients_by_addr.remove(&sess.addr);
        let mut w = BitWriter::with_capacity_bytes(32);
        w.write_u8(MSG_KICK);
        w.write_bytes(reason.as_bytes());
        let pkt = sess.endpoint.build_packet(
            ChannelKind::ReliableOrdered,
            w.as_bytes(),
            self.elapsed_ms,
            &self.config.session_key,
        );
        let _ = self.transport.send_to(sess.addr, &pkt);
        true
    }

    pub fn advance(&mut self, frame_dt: Duration) -> io::Result<u32> {
        let plan = self.clock.advance(frame_dt);
        let step_dt = self.clock.step();
        let step_secs = step_dt.as_secs_f32();
        for _ in 0..plan.steps {
            self.tick_once(step_secs)?;
        }
        Ok(plan.steps)
    }

    pub fn tick_once(&mut self, step_secs: f32) -> io::Result<()> {
        self.elapsed_ms += f64::from(step_secs) * 1000.0;
        self.drain_incoming()?;
        self.simulate_step(step_secs)?;
        self.replicate_all()?;
        self.expire_timed_out_clients();
        self.tick += 1;
        Ok(())
    }

    fn drain_incoming(&mut self) -> io::Result<()> {
        while let Some((addr, packet)) = self.transport.recv_from()? {
            if let Some(&cid) = self.clients_by_addr.get(&addr) {
                let mut messages = Vec::new();
                if let Some(sess) = self.sessions.get_mut(&cid)
                    && sess.endpoint.receive_packet(
                        &packet,
                        self.elapsed_ms,
                        &self.config.session_key,
                    )
                {
                    sess.last_heard_ms = self.elapsed_ms;
                    while let Some(msg) = sess.endpoint.pop_ordered() {
                        messages.push(msg);
                    }
                    while let Some(msg) = sess.endpoint.pop_unordered() {
                        messages.push(msg);
                    }
                }
                for msg in messages {
                    self.handle_client_message(cid, &msg);
                }
            } else {
                self.try_accept_client(addr, &packet);
            }
        }
        Ok(())
    }

    fn try_accept_client(&mut self, addr: SocketAddr, packet: &[u8]) {
        if self.sessions.len() >= self.config.max_clients {
            return;
        }
        let mut endpoint = ReliableEndpoint::default();
        if !endpoint.receive_packet(packet, self.elapsed_ms, &self.config.session_key) {
            return;
        }
        let msg = endpoint.pop_ordered().or_else(|| endpoint.pop_unordered());
        let Some(msg) = msg else {
            return;
        };
        if msg.first().copied() != Some(MSG_CONNECT) {
            return;
        }
        let cid = self.next_client_id;
        self.next_client_id += 1;
        let net_id = NetworkId(1_000 + cid);
        let body_id = Uuid::from_u128(0x5000_0000 + u128::from(cid));
        let spawn = [(cid as f32) * 2.5, 1.0, 0.0];
        let _ = self
            .world
            .insert(body_id, Body3D::dynamic_box(spawn, [0.35, 0.9, 0.35]));

        let welcome = encode_welcome(cid, net_id, self.tick);
        let welcome_pkt = endpoint.build_packet(
            ChannelKind::ReliableOrdered,
            &welcome,
            self.elapsed_ms,
            &self.config.session_key,
        );
        let _ = self.transport.send_to(addr, &welcome_pkt);

        self.clients_by_addr.insert(addr, cid);
        self.sessions.insert(
            cid,
            ClientSession {
                addr,
                client_id: cid,
                net_id,
                body_id,
                endpoint,
                baseline: ClientDeltaBaseline::default(),
                last_heard_ms: self.elapsed_ms,
                last_input: TickInput::default(),
                air_secs: 0.0,
                violations: 0,
            },
        );
    }

    fn handle_client_message(&mut self, cid: u64, msg: &[u8]) {
        let Some(&kind) = msg.first() else {
            return;
        };
        match kind {
            MSG_INPUT => {
                if let Some((input, ack_tick)) = decode_input(msg)
                    && let Some(sess) = self.sessions.get_mut(&cid)
                {
                    sess.last_input = input;
                    sess.baseline.acknowledge_tick(ack_tick);
                }
            }
            MSG_DISCONNECT => {
                self.remove_client(cid, "client disconnect");
            }
            _ => {}
        }
    }

    fn simulate_step(&mut self, step_secs: f32) -> io::Result<()> {
        let step_dur = Duration::from_secs_f32(step_secs);
        self.world
            .step(step_dur, Move3D::default())
            .map_err(|e| io::Error::other(format!("{e:?}")))?;

        let mut hb = Vec::with_capacity(self.sessions.len());
        let mut anticheat_hits = Vec::new();
        for (&cid, sess) in &mut self.sessions {
            let input = sess.last_input;
            let move_dir = Vec3::new(
                f32::from(input.move_xz[0]) / 127.0,
                0.0,
                f32::from(input.move_xz[1]) / 127.0,
            );
            if let Some(body) = self.world.body(sess.body_id) {
                let prev = Vec3::from(body.position);
                let horiz_vel = move_dir.normalize_or_zero() * 5.5;
                let next = prev + horiz_vel * step_secs;
                if horiz_vel.length_squared() > 1e-6 {
                    if self
                        .anticheat
                        .validate_move(
                            &self.world,
                            sess.body_id,
                            prev,
                            next,
                            step_secs,
                            sess.air_secs,
                        )
                        .is_ok()
                    {
                        sess.violations = sess.violations.saturating_sub(1);
                        let _ = self.world.set_body_velocity(
                            sess.body_id,
                            [horiz_vel.x, body.velocity[1], horiz_vel.z],
                        );
                    } else {
                        let _ = self
                            .world
                            .set_body_velocity(sess.body_id, [0.0, body.velocity[1], 0.0]);
                        sess.violations = sess.violations.saturating_add(1);
                        if sess.violations >= self.config.max_anticheat_violations {
                            anticheat_hits.push(cid);
                        }
                    }
                } else if body.velocity[0].abs() > 1e-5 || body.velocity[2].abs() > 1e-5 {
                    let _ = self
                        .world
                        .set_body_velocity(sess.body_id, [0.0, body.velocity[1], 0.0]);
                }
                if body.grounded {
                    sess.air_secs = 0.0;
                } else {
                    sess.air_secs += step_secs;
                }
                hb.push(HitboxSample {
                    id: sess.net_id,
                    center: next,
                    half_extents: Vec3::from(body.half_extents),
                });
            }
        }
        for cid in anticheat_hits {
            self.remove_client(cid, "anticheat violation");
        }
        self.hitbox_history.record(self.elapsed_ms * 0.001, hb);
        Ok(())
    }

    fn replicate_all(&mut self) -> io::Result<()> {
        let mut all_states = Vec::with_capacity(self.sessions.len());
        for s in self.sessions.values() {
            if let Some(b) = self.world.body(s.body_id) {
                all_states.push(EntityNetState::from_world_pos(
                    s.net_id,
                    b.position,
                    b.rotation,
                    b.velocity,
                    u16::from(b.grounded),
                    255,
                    0,
                ));
            }
        }
        self.aoi_grid.rebuild(&all_states);
        let state_map: HashMap<NetworkId, EntityNetState> =
            all_states.iter().map(|s| (s.id, *s)).collect();

        for sess in self.sessions.values_mut() {
            let obs = state_map
                .get(&sess.net_id)
                .map_or([0.0; 3], EntityNetState::world_pos);
            let aoi = self.aoi_grid.query_client_aoi(obs, 300.0, self.tick);
            let relevant: Vec<EntityNetState> = aoi
                .iter()
                .filter_map(|(id, _)| state_map.get(id).copied())
                .collect();
            let delta = sess.baseline.encode_delta(self.tick, &relevant);
            sess.baseline.record_sent(self.tick, &relevant);
            let mut payload = Vec::with_capacity(1 + delta.len());
            payload.push(MSG_SNAPSHOT);
            payload.extend_from_slice(&delta);
            let pkt = sess.endpoint.build_packet(
                ChannelKind::UnreliableSequenced,
                &payload,
                self.elapsed_ms,
                &self.config.session_key,
            );
            let _ = self.transport.send_to(sess.addr, &pkt);
            for retx in sess
                .endpoint
                .collect_retransmits(self.elapsed_ms, &self.config.session_key)
            {
                let _ = self.transport.send_to(sess.addr, &retx);
            }
        }
        Ok(())
    }

    fn expire_timed_out_clients(&mut self) {
        let timeout_ms = f64::from(self.config.client_timeout_secs) * 1000.0;
        let expired: Vec<u64> = self
            .sessions
            .iter()
            .filter(|(_, s)| self.elapsed_ms - s.last_heard_ms > timeout_ms)
            .map(|(&cid, _)| cid)
            .collect();
        for cid in expired {
            self.remove_client(cid, "timeout");
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use luxury_net::decode_delta_snapshot;

    fn loopback_client_send_connect(
        client_ep: &mut ReliableEndpoint,
        sock: &mut UdpTransport,
        server_addr: SocketAddr,
        key: &SessionKey,
    ) {
        let pkt = client_ep.build_packet(ChannelKind::ReliableOrdered, &[MSG_CONNECT], 0.0, key);
        sock.send_to(server_addr, &pkt).unwrap();
    }

    #[test]
    fn dedicated_server_accepts_udp_clients_replicates_deltas_and_rcon() {
        let mut world = World3D::new();
        world
            .insert(
                Uuid::from_u128(1),
                Body3D::static_box([0.0, -0.5, 0.0], [100.0, 0.5, 100.0]),
            )
            .unwrap();
        let cfg = ServerConfig {
            bind_addr: "127.0.0.1:0".to_owned(),
            tick_rate_hz: 30,
            max_clients: 16,
            rcon_token: Some("secret-token".to_owned()),
            ..Default::default()
        };
        let mut server = DedicatedServer::bind(cfg.clone(), world).unwrap();
        let server_addr = server.local_addr().unwrap();

        let mut c1_ep = ReliableEndpoint::default();
        let mut c1_sock = UdpTransport::bind("127.0.0.1:0").unwrap();
        let mut c2_ep = ReliableEndpoint::default();
        let mut c2_sock = UdpTransport::bind("127.0.0.1:0").unwrap();

        loopback_client_send_connect(&mut c1_ep, &mut c1_sock, server_addr, &cfg.session_key);
        loopback_client_send_connect(&mut c2_ep, &mut c2_sock, server_addr, &cfg.session_key);

        let mut c1_welcome = false;
        let mut c1_snapshots = 0usize;
        for step in 0..20u64 {
            server.tick_once(1.0 / 30.0).unwrap();
            let now = (step as f64) * 33.3;
            while let Some((_, raw)) = c1_sock.recv_from().unwrap() {
                if c1_ep.receive_packet(&raw, now, &cfg.session_key) {
                    while let Some(m) = c1_ep.pop_ordered() {
                        if m.first() == Some(&MSG_WELCOME) {
                            c1_welcome = true;
                        }
                    }
                    while let Some(m) = c1_ep.pop_unordered() {
                        if m.first() == Some(&MSG_SNAPSHOT)
                            && decode_delta_snapshot(&m[1..]).is_ok()
                        {
                            c1_snapshots += 1;
                        }
                    }
                }
            }
            while let Some((_, raw)) = c2_sock.recv_from().unwrap() {
                c2_ep.receive_packet(&raw, now, &cfg.session_key);
            }
            let mut iw = BitWriter::with_capacity_bytes(16);
            iw.write_u8(MSG_INPUT);
            iw.write_var_u64(step + 1);
            iw.write_u8(127u8);
            iw.write_u8(0);
            iw.write_u16(0);
            iw.write_u16(0);
            iw.write_var_u64(0);
            let inp = c1_ep.build_packet(
                ChannelKind::UnreliableSequenced,
                iw.as_bytes(),
                now,
                &cfg.session_key,
            );
            c1_sock.send_to(server_addr, &inp).unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }

        assert!(c1_welcome, "client 1 must receive MSG_WELCOME");
        assert!(c1_snapshots >= 1, "client 1 must receive delta snapshots");
        assert_eq!(server.client_count(), 2);

        // Unauthorized RCON rejected; authorized status + kick succeeds.
        assert_eq!(
            server.execute_rcon("wrong", RconCommand::Status),
            Err("RCON_UNAUTHORIZED")
        );
        let status = server
            .execute_rcon("secret-token", RconCommand::Status)
            .unwrap();
        assert!(status.contains("clients=2"));
        let list = server
            .execute_rcon("secret-token", RconCommand::ListClients)
            .unwrap();
        assert!(list.contains('1') && list.contains('2'));
        let cp = server
            .execute_rcon("secret-token", RconCommand::SaveCheckpoint)
            .unwrap();
        assert!(cp.starts_with("checkpoint_queued="));
        server
            .execute_rcon("secret-token", RconCommand::Kick(2))
            .unwrap();
        assert_eq!(server.client_count(), 1);
    }

    #[test]
    fn openworld4k_100_clients_nav_audio_profiler_soak() {
        use luxury_core::{MemorySnapshot, ProfileCategory, ProfileSpan, ProfilerTimeline};
        use luxury_runtime::{
            AudioBusKind, ChunkedNavMesh, SpatialAudioEngine2, SpatialVoiceInput, find_path,
        };
        use std::time::Instant;

        let mut world = World3D::new();
        // 4096x4096 m terrain floor + obstacle pillar + 64 scattered world cover props.
        world
            .insert(
                Uuid::from_u128(10_000),
                Body3D::static_box([0.0, -0.5, 0.0], [2048.0, 0.5, 2048.0]),
            )
            .unwrap();
        world
            .insert(
                Uuid::from_u128(10_001),
                Body3D::static_box([32.0, 1.5, 32.0], [4.0, 1.5, 4.0]),
            )
            .unwrap();
        for i in 0..64u128 {
            let x = -1500.0 + ((i % 8) as f32) * 400.0;
            let z = -1500.0 + ((i / 8) as f32) * 400.0;
            world
                .insert(
                    Uuid::from_u128(10_100 + i),
                    Body3D::static_box([x, 1.0, z], [2.0, 1.0, 2.0]),
                )
                .unwrap();
        }

        let mut nav = ChunkedNavMesh::default();
        nav.build_tile(0, 0, &world, 12.0, 45.0);
        let path = find_path(&nav, Vec3::new(16.0, 0.0, 32.0), Vec3::new(48.0, 0.0, 32.0))
            .expect("path must route around central pillar in 64x64 m tile");
        assert!(path.len() >= 2);

        let cfg = ServerConfig {
            bind_addr: "127.0.0.1:0".to_owned(),
            tick_rate_hz: 30,
            max_clients: 100,
            ..Default::default()
        };
        let mut server = DedicatedServer::bind(cfg.clone(), world).unwrap();
        let server_addr = server.local_addr().unwrap();

        let mut clients: Vec<(ReliableEndpoint, UdpTransport)> = (0..100)
            .map(|_| {
                let mut ep = ReliableEndpoint::default();
                let mut sock = UdpTransport::bind("127.0.0.1:0").unwrap();
                loopback_client_send_connect(&mut ep, &mut sock, server_addr, &cfg.session_key);
                (ep, sock)
            })
            .collect();

        let mut audio = SpatialAudioEngine2::default();
        let voices: Vec<SpatialVoiceInput> = (0..36u128)
            .map(|i| SpatialVoiceInput {
                id: Uuid::from_u128(20_000 + i),
                bus: AudioBusKind::Sfx,
                position: Vec3::new(10.0 + (i as f32) * 2.5, 1.5, 25.0),
                velocity: Vec3::new(1.0, 0.0, 0.0),
                priority: (i % 10) as u8,
                base_gain: 0.9,
                max_distance: 250.0,
            })
            .collect();

        let timeline = ProfilerTimeline::default();
        let mut total_tick_ns: u128 = 0;
        let ticks = 12u64;
        for step in 0..ticks {
            let t0 = Instant::now();
            server.tick_once(1.0 / 30.0).unwrap();
            let dt = t0.elapsed();
            total_tick_ns += dt.as_nanos();

            let evaluated = audio.evaluate_frame(
                &server.world,
                Vec3::new(20.0, 1.6, 25.0),
                Vec3::X,
                Vec3::ZERO,
                &voices,
                step,
            );
            assert!(!evaluated.is_empty() && evaluated.len() <= audio.max_voices);

            timeline.record_span(ProfileSpan {
                name: "server.tick".to_owned(),
                category: ProfileCategory::Network,
                thread_id: 1,
                start_us: step * 33_333,
                duration_us: dt.as_micros() as u64,
            });
            timeline.record_snapshot(MemorySnapshot {
                frame: step,
                timestamp_us: step * 33_333,
                vram_bytes: 512 * 1024 * 1024,
                ram_arena_bytes: 256 * 1024 * 1024,
                net_tx_bps: 120_000,
                net_rx_bps: 48_000,
            });

            let now = (step as f64) * 33.3;
            for (ep, sock) in &mut clients {
                while let Some((_, raw)) = sock.recv_from().unwrap() {
                    ep.receive_packet(&raw, now, &cfg.session_key);
                }
            }
        }

        assert_eq!(
            server.client_count(),
            100,
            "all 100 loopback clients connected"
        );
        let avg_tick_ms = (total_tick_ns as f64) / (ticks as f64) / 1_000_000.0;
        let budget_ms = if cfg!(debug_assertions) { 150.0 } else { 16.6 };
        assert!(
            avg_tick_ms < budget_ms,
            "100-client openworld4k tick exceeded {budget_ms}ms budget: {avg_tick_ms:.3} ms"
        );
        let trace_json = timeline.export_chrome_trace_json();
        assert!(trace_json.contains("\"traceEvents\""));
        assert!(trace_json.contains("\"server.tick\""));
        assert!(trace_json.contains("\"MemoryAndNet\""));
    }

    #[test]
    fn dedicated_server_and_two_net_clients_replicate_and_sync_world3d() {
        let mut world = World3D::new();
        world
            .insert(
                Uuid::from_u128(1),
                Body3D::static_box([0.0, -0.5, 0.0], [100.0, 0.5, 100.0]),
            )
            .unwrap();
        let cfg = ServerConfig {
            bind_addr: "127.0.0.1:0".to_owned(),
            tick_rate_hz: 30,
            max_clients: 16,
            ..Default::default()
        };
        let mut server = DedicatedServer::bind(cfg.clone(), world).unwrap();
        let addr = server.local_addr().unwrap().to_string();

        let mut c1 = luxury_net::NetClient3D::connect(&addr, cfg.session_key).unwrap();
        let mut c2 = luxury_net::NetClient3D::connect(&addr, cfg.session_key).unwrap();

        for step in 0..30u64 {
            server.tick_once(1.0 / 30.0).unwrap();
            let dir1 = if step < 15 { [1.0, 0.0] } else { [0.0, 1.0] };
            let dir2 = [-1.0, 0.0];
            c1.poll_and_send(1.0 / 30.0, dir1, 0.0, 0).unwrap();
            c2.poll_and_send(1.0 / 30.0, dir2, 0.0, 0).unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }

        assert!(c1.is_connected(), "client 1 must receive MSG_WELCOME");
        assert!(c2.is_connected(), "client 2 must receive MSG_WELCOME");
        assert_ne!(c1.local_net_id(), c2.local_net_id());
        assert!(c1.remote_count() >= 1, "client 1 sees client 2");
        assert!(c2.remote_count() >= 1, "client 2 sees client 1");
        assert!(!c1.remote_peer_boxes().is_empty());
        assert!(c1.last_server_tick() >= 5);
        assert!(
            c1.local_predicted_pos()[0] > 2.5,
            "client 1 predictor must reconcile with server spawn+movement: {:?}",
            c1.local_predicted_pos()
        );

        c1.disconnect();
        c2.disconnect();
        for _ in 0..5 {
            server.tick_once(1.0 / 30.0).unwrap();
            std::thread::sleep(Duration::from_millis(1));
        }
        assert_eq!(server.client_count(), 0);
    }

    #[test]
    fn dedicated_server_clamps_and_kicks_repeated_anticheat_violations() {
        let mut world = World3D::new();
        world
            .insert(
                Uuid::from_u128(1),
                Body3D::static_box([0.0, -0.5, 0.0], [100.0, 0.5, 100.0]),
            )
            .unwrap();
        let cfg = ServerConfig {
            bind_addr: "127.0.0.1:0".to_owned(),
            tick_rate_hz: 30,
            max_clients: 8,
            max_anticheat_violations: 3,
            ..Default::default()
        };
        let mut server = DedicatedServer::bind(cfg.clone(), world).unwrap();
        // Tighten server speed limit below the 5.5 m/s move impulse to trigger Speedhack on sustained inputs.
        server.anticheat.config.max_speed_mps = 1.0;
        let addr = server.local_addr().unwrap().to_string();
        let mut client = luxury_net::NetClient3D::connect(&addr, cfg.session_key).unwrap();

        for _ in 0..20 {
            server.tick_once(1.0 / 30.0).unwrap();
            client
                .poll_and_send(1.0 / 30.0, [1.0, 0.0], 0.0, 0)
                .unwrap();
            std::thread::sleep(Duration::from_millis(2));
        }

        assert_eq!(server.client_count(), 0, "cheating client must be kicked");
        assert!(
            !client.is_connected(),
            "client must observe MSG_KICK disconnect"
        );
    }
}
