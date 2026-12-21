//! Resident GPU memory management (`unsafe_code = "forbid"`):
//!
//! - [`SubAllocator`]: coalescing free-list block allocator inside mega-buffers.
//! - [`GpuBufferArena`]: multi-pool resident vertex/index/skin mega-buffers with
//!   deferred `+3` frame reclamation (safe against 3 frames-in-flight).
//! - [`VramBudgetGovernor`]: LRU texture VRAM residency tracker and targeted
//!   eviction selector under budget pressure.
use std::collections::{HashMap, VecDeque};

/// Minimum frames to wait before reusing a freed GPU sub-allocation.
pub const DEFERRED_RECLAIM_FRAMES: u64 = 3;
/// Default geometry mega-buffer pool size (16 MiB, grows on demand).
pub const DEFAULT_GEOMETRY_POOL_BYTES: u64 = 16 * 1024 * 1024;
/// Default soft VRAM residency ceiling (512 MiB).
pub const DEFAULT_TEXTURE_VRAM_BUDGET_BYTES: u64 = 512 * 1024 * 1024;

/// Snapshot of resident GPU memory usage and pool fragmentation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct VramStats {
    pub buffer_pool_count: usize,
    pub buffer_capacity_bytes: u64,
    pub buffer_used_bytes: u64,
    pub deferred_frees: usize,
    pub texture_vram_bytes: u64,
    pub texture_budget_bytes: u64,
    pub evicted_textures_total: u64,
    pub render_target_vram_bytes: u64,
}

impl VramStats {
    /// Total accounted resident GPU bytes (mega-buffers + cached textures + active render targets).
    pub const fn total_vram_bytes(&self) -> u64 {
        self.buffer_used_bytes + self.texture_vram_bytes + self.render_target_vram_bytes
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct FreeSpan {
    offset: u64,
    size: u64,
}

/// Coalescing address-ordered free-list allocator over `[0..capacity)`.
#[derive(Debug, Clone)]
pub struct SubAllocator {
    capacity: u64,
    used_bytes: u64,
    free_spans: Vec<FreeSpan>,
}

impl SubAllocator {
    /// Creates an allocator managing `capacity` bytes.
    pub fn new(capacity: u64) -> Self {
        let free_spans = if capacity > 0 {
            vec![FreeSpan {
                offset: 0,
                size: capacity,
            }]
        } else {
            Vec::new()
        };
        Self {
            capacity,
            used_bytes: 0,
            free_spans,
        }
    }

    pub fn capacity(&self) -> u64 {
        self.capacity
    }

    pub fn used_bytes(&self) -> u64 {
        self.used_bytes
    }

    /// Allocates `size` bytes aligned to `align` (power of two >= 1).
    /// Returns the starting byte offset, or `None` if no contiguous span fits.
    pub fn alloc(&mut self, size: u64, align: u64) -> Option<u64> {
        let size = size.max(1);
        let align = align.max(1).next_power_of_two();
        let mask = align - 1;

        for idx in 0..self.free_spans.len() {
            let span = self.free_spans[idx];
            let aligned_offset = (span.offset + mask) & !mask;
            let padding = aligned_offset.saturating_sub(span.offset);
            let total_needed = padding.checked_add(size)?;
            if span.size < total_needed {
                continue;
            }
            let alloc_end = aligned_offset + size;
            let span_end = span.offset + span.size;

            // Replace current span with optional prefix and suffix spans.
            self.free_spans.remove(idx);
            let mut insert_pos = idx;
            if padding > 0 {
                self.free_spans.insert(
                    insert_pos,
                    FreeSpan {
                        offset: span.offset,
                        size: padding,
                    },
                );
                insert_pos += 1;
            }
            if span_end > alloc_end {
                self.free_spans.insert(
                    insert_pos,
                    FreeSpan {
                        offset: alloc_end,
                        size: span_end - alloc_end,
                    },
                );
            }
            self.used_bytes += size;
            return Some(aligned_offset);
        }
        None
    }

    /// Frees a previously allocated `[offset..offset+size)` range and coalesces
    /// adjacent free neighbors in address order.
    pub fn free(&mut self, offset: u64, size: u64) {
        let size = size.max(1);
        self.used_bytes = self.used_bytes.saturating_sub(size);
        let insert_idx = self
            .free_spans
            .binary_search_by_key(&offset, |s| s.offset)
            .unwrap_or_else(|i| i);
        self.free_spans
            .insert(insert_idx, FreeSpan { offset, size });

        // Coalesce with right neighbor first, then left neighbor.
        if insert_idx + 1 < self.free_spans.len() {
            let curr = self.free_spans[insert_idx];
            let right = self.free_spans[insert_idx + 1];
            if curr.offset + curr.size == right.offset {
                self.free_spans[insert_idx].size += right.size;
                self.free_spans.remove(insert_idx + 1);
            }
        }
        if insert_idx > 0 {
            let left = self.free_spans[insert_idx - 1];
            let curr = self.free_spans[insert_idx];
            if left.offset + left.size == curr.offset {
                self.free_spans[insert_idx - 1].size += curr.size;
                self.free_spans.remove(insert_idx);
            }
        }
    }

    pub fn free_span_count(&self) -> usize {
        self.free_spans.len()
    }
}

/// Sub-allocated GPU buffer slice referencing a resident mega-buffer pool.
#[derive(Clone, Debug)]
pub struct BufferSlice {
    pub buffer: wgpu::Buffer,
    pub pool_index: u32,
    pub offset: u64,
    pub size: u64,
}

impl BufferSlice {
    /// Returns the sub-allocated `wgpu::BufferSlice` inside the backing mega-buffer.
    #[inline]
    pub fn slice(&self) -> wgpu::BufferSlice<'_> {
        self.buffer.slice(self.offset..self.offset + self.size)
    }
}

#[derive(Debug, Clone, Copy)]
struct DeferredFree {
    ready_frame: u64,
    pool_index: u32,
    offset: u64,
    size: u64,
}

struct ArenaPool {
    buffer: wgpu::Buffer,
    allocator: SubAllocator,
}

/// Expandable multi-pool GPU mega-buffer arena with `+3` frame deferred reclamation.
pub struct GpuBufferArena {
    label: &'static str,
    pool_size_bytes: u64,
    usage: wgpu::BufferUsages,
    pools: Vec<ArenaPool>,
    deferred: VecDeque<DeferredFree>,
}

impl GpuBufferArena {
    pub fn new(label: &'static str, pool_size_bytes: u64, usage: wgpu::BufferUsages) -> Self {
        Self {
            label,
            pool_size_bytes: pool_size_bytes.max(64 * 1024),
            usage: usage | wgpu::BufferUsages::COPY_DST,
            pools: Vec::new(),
            deferred: VecDeque::new(),
        }
    }

    /// Reclaims allocations whose GPU frames-in-flight delay has elapsed.
    pub fn reclaim(&mut self, current_frame: u64) {
        while let Some(&front) = self.deferred.front() {
            if front.ready_frame > current_frame {
                break;
            }
            self.deferred.pop_front();
            if let Some(pool) = self.pools.get_mut(front.pool_index as usize) {
                pool.allocator.free(front.offset, front.size);
            }
        }
    }

    /// Sub-allocates and uploads `data` aligned to `align` into an existing
    /// mega-buffer pool, allocating a new pool only when needed.
    pub fn allocate_and_upload(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        data: &[u8],
        align: u64,
    ) -> BufferSlice {
        let size = (data.len() as u64).max(4);
        let padded_len = (size + 3) & !3;
        for (pool_idx, pool) in self.pools.iter_mut().enumerate() {
            if let Some(offset) = pool.allocator.alloc(padded_len, align) {
                if !data.is_empty() {
                    queue.write_buffer(&pool.buffer, offset, data);
                }
                return BufferSlice {
                    buffer: pool.buffer.clone(),
                    pool_index: pool_idx as u32,
                    offset,
                    size: data.len() as u64,
                };
            }
        }

        let new_pool_bytes = self
            .pool_size_bytes
            .max(padded_len.next_power_of_two())
            .max(align);
        let buffer = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(self.label),
            size: new_pool_bytes,
            usage: self.usage,
            mapped_at_creation: false,
        });
        let mut allocator = SubAllocator::new(new_pool_bytes);
        let offset = allocator
            .alloc(padded_len, align)
            .expect("fresh pool holds requested allocation");
        if !data.is_empty() {
            queue.write_buffer(&buffer, offset, data);
        }
        let pool_index = self.pools.len() as u32;
        self.pools.push(ArenaPool {
            buffer: buffer.clone(),
            allocator,
        });
        BufferSlice {
            buffer,
            pool_index,
            offset,
            size: data.len() as u64,
        }
    }

    /// Schedules a slice for safe reclamation after `DEFERRED_RECLAIM_FRAMES`.
    pub fn free_deferred(&mut self, slice: &BufferSlice, current_frame: u64) {
        let size = slice.size.max(4);
        let padded_len = (size + 3) & !3;
        self.deferred.push_back(DeferredFree {
            ready_frame: current_frame.saturating_add(DEFERRED_RECLAIM_FRAMES),
            pool_index: slice.pool_index,
            offset: slice.offset,
            size: padded_len,
        });
    }

    pub fn pool_count(&self) -> usize {
        self.pools.len()
    }

    pub fn capacity_bytes(&self) -> u64 {
        self.pools.iter().map(|p| p.allocator.capacity()).sum()
    }

    pub fn used_bytes(&self) -> u64 {
        self.pools.iter().map(|p| p.allocator.used_bytes()).sum()
    }

    pub fn deferred_count(&self) -> usize {
        self.deferred.len()
    }
}

/// LRU VRAM budget tracker for resident textures (`(key, is_srgb)`).
#[derive(Debug, Clone)]
pub struct VramBudgetGovernor {
    budget_bytes: u64,
    used_bytes: u64,
    evicted_total: u64,
    entries: HashMap<(u64, bool), TextureEntry>,
}

#[derive(Debug, Clone, Copy)]
struct TextureEntry {
    bytes: u64,
    last_used_frame: u64,
}

impl Default for VramBudgetGovernor {
    fn default() -> Self {
        Self::new(DEFAULT_TEXTURE_VRAM_BUDGET_BYTES)
    }
}

impl VramBudgetGovernor {
    pub fn new(budget_bytes: u64) -> Self {
        Self {
            budget_bytes: budget_bytes.max(1024 * 1024),
            used_bytes: 0,
            evicted_total: 0,
            entries: HashMap::new(),
        }
    }

    pub fn budget_bytes(&self) -> u64 {
        self.budget_bytes
    }

    pub fn used_bytes(&self) -> u64 {
        self.used_bytes
    }

    pub fn evicted_total(&self) -> u64 {
        self.evicted_total
    }

    pub fn touch(&mut self, key: (u64, bool), frame: u64) {
        if let Some(entry) = self.entries.get_mut(&key) {
            entry.last_used_frame = frame;
        }
    }

    pub fn register(&mut self, key: (u64, bool), bytes: u64, frame: u64) {
        if let Some(prev) = self.entries.insert(
            key,
            TextureEntry {
                bytes,
                last_used_frame: frame,
            },
        ) {
            self.used_bytes = self.used_bytes.saturating_sub(prev.bytes);
        }
        self.used_bytes = self.used_bytes.saturating_add(bytes);
    }

    /// Selects least-recently-used texture keys from earlier frames until
    /// `used_bytes + needed_bytes <= budget_bytes` (or count limit reached).
    pub fn collect_evictions(
        &mut self,
        current_frame: u64,
        needed_bytes: u64,
        max_entries: usize,
    ) -> Vec<(u64, bool)> {
        let mut over_bytes = self
            .used_bytes
            .saturating_add(needed_bytes)
            .saturating_sub(self.budget_bytes);
        let over_entries = self
            .entries
            .len()
            .saturating_sub(max_entries.saturating_sub(1));
        if over_bytes == 0 && over_entries == 0 {
            return Vec::new();
        }
        let mut candidates: Vec<((u64, bool), TextureEntry)> = self
            .entries
            .iter()
            .filter(|(_, meta)| meta.last_used_frame < current_frame)
            .map(|(&k, &v)| (k, v))
            .collect();
        candidates.sort_unstable_by_key(|(_, v)| v.last_used_frame);

        let mut evicted = Vec::new();
        for (key, _meta) in candidates {
            if over_bytes == 0 && evicted.len() >= over_entries {
                break;
            }
            if let Some(removed) = self.entries.remove(&key) {
                self.used_bytes = self.used_bytes.saturating_sub(removed.bytes);
                over_bytes = over_bytes.saturating_sub(removed.bytes);
                self.evicted_total = self.evicted_total.saturating_add(1);
                evicted.push(key);
            }
        }
        evicted
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sub_allocator_coalesces_adjacent_freed_blocks_and_aligns() {
        let mut alloc = SubAllocator::new(1024);
        let a = alloc.alloc(100, 16).unwrap();
        let b = alloc.alloc(120, 64).unwrap();
        let c = alloc.alloc(64, 16).unwrap();
        assert_eq!(a, 0);
        assert_eq!(b % 64, 0);
        assert!(b >= 100);
        assert!(c >= b + 120);

        alloc.free(b, 120);
        alloc.free(a, 100);
        alloc.free(c, 64);
        // After freeing all allocations, everything must coalesce back cleanly.
        assert_eq!(alloc.used_bytes(), 0);
        // Full 1024-byte span is available again in a single block (padding gaps included).
        assert_eq!(alloc.free_span_count(), 1);
        assert_eq!(alloc.alloc(1024, 1), Some(0));
    }

    #[test]
    fn vram_governor_evicts_oldest_textures_first() {
        let mut gov = VramBudgetGovernor::new(1024 * 1024);
        gov.register((1, true), 512 * 1024, 1);
        gov.register((2, true), 512 * 1024, 2);
        gov.touch((1, true), 5);
        // Adding 400 KiB on frame 6 must evict key (2, true) touched on frame 2, keeping (1, true).
        let evicted = gov.collect_evictions(6, 400 * 1024, 100);
        assert_eq!(evicted, vec![(2, true)]);
        assert_eq!(gov.evicted_total(), 1);
    }
}
