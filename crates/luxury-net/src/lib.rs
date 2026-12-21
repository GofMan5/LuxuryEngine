//! Pure-Rust networking core: bit-level packing, reliable UDP transport + simulator,
//! AOI delta snapshot replication, prediction/reconciliation/lag-comp, persistence, and anti-cheat.

pub mod anticheat;
pub mod bitstream;
pub mod client;
pub mod persistence;
pub mod prediction;
pub mod protocol;
pub mod replication;
pub mod transport;

pub use anticheat::{AntiCheatConfig, AntiCheatViolation, ServerAntiCheat};
pub use bitstream::{BitError, BitReader, BitWriter};
pub use client::NetClient3D;
pub use persistence::{
    AsyncCheckpointSaver, WORLD_DELTA_MAGIC, WORLD_DELTA_VERSION, WorldDeltaEntry,
    WorldDeltaSnapshot, decode_world_delta, encode_world_delta, load_delta_with_recovery,
    save_delta_atomic,
};
pub use prediction::{
    ClientPredictor, EntityInterpolator, HitboxHistory, HitboxSample, InterpFrame,
    MAX_INPUT_HISTORY, MAX_LAG_COMP_WINDOW_SECS, PredictedState, TickInput,
};
pub use protocol::{
    MSG_CONNECT, MSG_DISCONNECT, MSG_INPUT, MSG_KICK, MSG_SNAPSHOT, MSG_WELCOME, WelcomeMessage,
    decode_input, decode_welcome, encode_input, encode_welcome,
};
pub use replication::{
    AOI_CELL_SIZE_M, ClientDeltaBaseline, DecodedDeltaEntry, DecodedSnapshot, EntityNetState,
    NetworkId, ReplicationTier, SpatialAoiGrid, decode_delta_snapshot,
};
pub use transport::{
    ChannelKind, MAX_PACKET_BYTES, NetworkConditionSimulator, NetworkSimConfig, PacketHeader,
    ReliableEndpoint, SessionKey, UdpTransport, compute_packet_tag,
};
