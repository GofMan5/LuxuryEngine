//! Non-blocking hardware GPU timestamp profiler (`wgpu::Features::TIMESTAMP_QUERY`).
//!
//! Uses a ring of 3 resolve/readback slots matching frames-in-flight so queries
//! never stall the CPU render loop with `device.poll(Wait)`.

use std::sync::{
    Arc,
    atomic::{AtomicU8, Ordering},
};

const STATE_IDLE: u8 = 0;
const STATE_PENDING: u8 = 1;
const STATE_OK: u8 = 2;
const STATE_ERR: u8 = 3;

pub const MAX_TIMED_PASSES: usize = 16;
const QUERIES_PER_FRAME: u32 = (MAX_TIMED_PASSES * 2) as u32;
const RING_SLOTS: usize = 3;

#[derive(Debug, Clone, PartialEq)]
pub struct PassTiming {
    pub name: &'static str,
    pub gpu_ms: f64,
}

#[derive(Debug, Clone, Default, PartialEq)]
pub struct GpuFrameProfile {
    pub total_gpu_ms: f64,
    pub passes: Vec<PassTiming>,
    pub timestamps_supported: bool,
}

struct FrameQuerySlot {
    query_set: wgpu::QuerySet,
    resolve_buffer: wgpu::Buffer,
    readback_buffer: wgpu::Buffer,
    pass_names: Vec<&'static str>,
    recorded_bytes: u64,
    ready: Arc<AtomicU8>,
    mapped: bool,
}

/// Asynchronous multi-frame GPU timestamp query ring.
pub struct GpuTimestampProfiler {
    supported: bool,
    slots: Vec<FrameQuerySlot>,
    cursor: usize,
    frame_started: bool,
    pending_arm_slot: Option<usize>,
    last_profile: GpuFrameProfile,
}

impl GpuTimestampProfiler {
    /// Creates a profiler; disables hardware queries gracefully when the device
    /// lacks `wgpu::Features::TIMESTAMP_QUERY`.
    pub fn new(device: &wgpu::Device) -> Self {
        let supported = device.features().contains(wgpu::Features::TIMESTAMP_QUERY);
        if !supported {
            return Self {
                supported: false,
                slots: Vec::new(),
                cursor: 0,
                frame_started: false,
                pending_arm_slot: None,
                last_profile: GpuFrameProfile::default(),
            };
        }
        let byte_size = u64::from(QUERIES_PER_FRAME) * 8;
        let mut slots = Vec::with_capacity(RING_SLOTS);
        for slot_i in 0..RING_SLOTS {
            let query_set = device.create_query_set(&wgpu::QuerySetDescriptor {
                label: Some(&format!("GPU profiler timestamps {slot_i}")),
                ty: wgpu::QueryType::Timestamp,
                count: QUERIES_PER_FRAME,
            });
            let resolve_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(&format!("GPU profiler resolve {slot_i}")),
                size: byte_size,
                usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
                mapped_at_creation: false,
            });
            let readback_buffer = device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(&format!("GPU profiler readback {slot_i}")),
                size: byte_size,
                usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
                mapped_at_creation: false,
            });
            slots.push(FrameQuerySlot {
                query_set,
                resolve_buffer,
                readback_buffer,
                pass_names: Vec::with_capacity(MAX_TIMED_PASSES),
                recorded_bytes: 0,
                ready: Arc::new(AtomicU8::new(STATE_IDLE)),
                mapped: false,
            });
        }
        Self {
            supported: true,
            slots,
            cursor: 0,
            frame_started: false,
            pending_arm_slot: None,
            last_profile: GpuFrameProfile {
                timestamps_supported: true,
                ..GpuFrameProfile::default()
            },
        }
    }

    pub fn is_supported(&self) -> bool {
        self.supported
    }

    pub fn last_profile(&self) -> &GpuFrameProfile {
        &self.last_profile
    }

    /// Harvests any finished previous ring slot without blocking and resets the active slot.
    pub fn begin_frame(&mut self, queue: &wgpu::Queue) {
        if !self.supported || self.slots.is_empty() {
            return;
        }
        self.pending_arm_slot = None;
        let period_ns = f64::from(queue.get_timestamp_period());
        for slot in &mut self.slots {
            let state = slot.ready.load(Ordering::Acquire);
            if state == STATE_IDLE || state == STATE_PENDING {
                continue;
            }
            slot.ready.store(STATE_IDLE, Ordering::Release);
            if state == STATE_OK
                && !slot.pass_names.is_empty()
                && slot.recorded_bytes > 0
                && let Ok(raw) = slot
                    .readback_buffer
                    .slice(0..slot.recorded_bytes)
                    .get_mapped_range()
            {
                let (u64_chunks, _) = raw.as_chunks::<8>();
                self.last_profile.passes.clear();
                let mut total_ms = 0.0;
                for (i, &name) in slot.pass_names.iter().enumerate() {
                    let t0 = u64::from_le_bytes(u64_chunks[i * 2]);
                    let t1 = u64::from_le_bytes(u64_chunks[i * 2 + 1]);
                    let ms = (t1.saturating_sub(t0) as f64) * period_ns * 1e-6;
                    total_ms += ms;
                    self.last_profile
                        .passes
                        .push(PassTiming { name, gpu_ms: ms });
                }
                drop(raw);
                self.last_profile.total_gpu_ms = total_ms;
                self.last_profile.timestamps_supported = true;
            }
            if slot.mapped {
                slot.readback_buffer.unmap();
                slot.mapped = false;
            }
            slot.pass_names.clear();
            slot.recorded_bytes = 0;
        }

        let active = &mut self.slots[self.cursor];
        if active.mapped || active.ready.load(Ordering::Acquire) != STATE_IDLE {
            self.frame_started = false;
            return;
        }
        active.pass_names.clear();
        active.recorded_bytes = 0;
        self.frame_started = true;
    }

    /// Allocates a `(begin_query, end_query)` pair for `pass_name` inside the active frame.
    pub fn reserve_pass(&mut self, pass_name: &'static str) -> Option<(&wgpu::QuerySet, u32, u32)> {
        if !self.supported || !self.frame_started {
            return None;
        }
        let slot = &mut self.slots[self.cursor];
        let idx = slot.pass_names.len();
        if idx >= MAX_TIMED_PASSES {
            return None;
        }
        slot.pass_names.push(pass_name);
        let base = (idx * 2) as u32;
        Some((&slot.query_set, base, base + 1))
    }

    /// Resolves recorded pass timestamps into the slot readback buffer and arms async map.
    pub fn end_frame_and_resolve(&mut self, encoder: &mut wgpu::CommandEncoder) {
        if !self.supported || !self.frame_started {
            return;
        }
        self.frame_started = false;
        let idx = self.cursor;
        let slot = &mut self.slots[idx];
        let count = (slot.pass_names.len() * 2) as u32;
        if count == 0 {
            return;
        }
        let copy_bytes = u64::from(count) * 8;
        slot.recorded_bytes = copy_bytes;
        encoder.resolve_query_set(&slot.query_set, 0..count, &slot.resolve_buffer, 0);
        encoder.copy_buffer_to_buffer(
            &slot.resolve_buffer,
            0,
            &slot.readback_buffer,
            0,
            copy_bytes,
        );
        self.pending_arm_slot = Some(idx);
        self.cursor = (self.cursor + 1) % self.slots.len();
    }

    /// Arms non-blocking map on the just-submitted slot after `queue.submit`.
    pub fn arm_readback_after_submit(&mut self) {
        if !self.supported {
            return;
        }
        let Some(submitted_idx) = self.pending_arm_slot.take() else {
            return;
        };
        let slot = &mut self.slots[submitted_idx];
        if slot.recorded_bytes == 0
            || slot.mapped
            || slot.ready.load(Ordering::Acquire) != STATE_IDLE
        {
            return;
        }
        slot.mapped = true;
        slot.ready.store(STATE_PENDING, Ordering::Release);
        let ready = Arc::clone(&slot.ready);
        slot.readback_buffer
            .slice(0..slot.recorded_bytes)
            .map_async(wgpu::MapMode::Read, move |res| {
                ready.store(
                    if res.is_ok() { STATE_OK } else { STATE_ERR },
                    Ordering::Release,
                );
            });
    }
}
