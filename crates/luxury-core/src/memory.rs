//! Data-oriented memory primitives (`std` only, `unsafe_code = "forbid"`).
//!
//! Provides generational packed [`SlotArena`] for O(1) handle lookup alongside
//! contiguous cache-friendly slice iteration, linear [`ByteArena`] for zero-malloc
//! per-frame byte staging, and [`ScratchPool`] for worker-reusable `Vec<T>` buffers.
use std::{
    fmt,
    hash::{Hash, Hasher},
    marker::PhantomData,
    ops::{Deref, DerefMut, Range},
    sync::Mutex,
};

/// Generational handle referencing an item inside a [`SlotArena`].
pub struct SlotHandle<T> {
    index: u32,
    generation: u32,
    _marker: PhantomData<fn() -> T>,
}

impl<T> Clone for SlotHandle<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for SlotHandle<T> {}

impl<T> PartialEq for SlotHandle<T> {
    fn eq(&self, other: &Self) -> bool {
        self.index == other.index && self.generation == other.generation
    }
}

impl<T> Eq for SlotHandle<T> {}

impl<T> PartialOrd for SlotHandle<T> {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl<T> Ord for SlotHandle<T> {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.index
            .cmp(&other.index)
            .then(self.generation.cmp(&other.generation))
    }
}

impl<T> Hash for SlotHandle<T> {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.index.hash(state);
        self.generation.hash(state);
    }
}

impl<T> fmt::Debug for SlotHandle<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "SlotHandle({}:v{})", self.index, self.generation)
    }
}

impl<T> SlotHandle<T> {
    /// Raw slot index (dense lookup passes through the generation check first).
    pub const fn index(self) -> u32 {
        self.index
    }

    /// Monotonic generation counter for ABA safety.
    pub const fn generation(self) -> u32 {
        self.generation
    }

    /// Packs slot and generation into a deterministic `u64` key.
    pub const fn to_u64(self) -> u64 {
        ((self.generation as u64) << 32) | (self.index as u64)
    }
}

#[derive(Debug, Clone, Copy)]
struct SlotMeta {
    generation: u32,
    dense_index: u32,
    occupied: bool,
}

/// Sparse-to-dense generational arena: O(1) random lookup/remove by [`SlotHandle`]
/// combined with tightly packed contiguous `dense` storage for SIMD/cache-local scans.
#[derive(Debug, Clone)]
pub struct SlotArena<T> {
    slots: Vec<SlotMeta>,
    free_slots: Vec<u32>,
    dense: Vec<T>,
    dense_to_slot: Vec<u32>,
}

impl<T> Default for SlotArena<T> {
    fn default() -> Self {
        Self::new()
    }
}

impl<T> SlotArena<T> {
    /// Creates an empty arena.
    pub fn new() -> Self {
        Self {
            slots: Vec::new(),
            free_slots: Vec::new(),
            dense: Vec::new(),
            dense_to_slot: Vec::new(),
        }
    }

    /// Pre-allocates slot metadata and dense storage without initial heap churn later.
    pub fn with_capacity(cap: usize) -> Self {
        Self {
            slots: Vec::with_capacity(cap),
            free_slots: Vec::with_capacity(cap / 4),
            dense: Vec::with_capacity(cap),
            dense_to_slot: Vec::with_capacity(cap),
        }
    }

    /// Number of live elements in dense storage.
    pub fn len(&self) -> usize {
        self.dense.len()
    }

    /// Whether the arena holds zero live elements.
    pub fn is_empty(&self) -> bool {
        self.dense.is_empty()
    }

    /// Allocated dense element capacity.
    pub fn capacity(&self) -> usize {
        self.dense.capacity()
    }

    /// Inserts `value` and returns its generational handle.
    pub fn insert(&mut self, value: T) -> SlotHandle<T> {
        let dense_idx = u32::try_from(self.dense.len()).expect("SlotArena exceeded u32::MAX");
        if let Some(slot_idx) = self.free_slots.pop() {
            let meta = &mut self.slots[slot_idx as usize];
            meta.occupied = true;
            meta.dense_index = dense_idx;
            self.dense.push(value);
            self.dense_to_slot.push(slot_idx);
            SlotHandle {
                index: slot_idx,
                generation: meta.generation,
                _marker: PhantomData,
            }
        } else {
            let slot_idx = u32::try_from(self.slots.len()).expect("SlotArena slots exceeded u32");
            let generation = 1;
            self.slots.push(SlotMeta {
                generation,
                dense_index: dense_idx,
                occupied: true,
            });
            self.dense.push(value);
            self.dense_to_slot.push(slot_idx);
            SlotHandle {
                index: slot_idx,
                generation,
                _marker: PhantomData,
            }
        }
    }

    /// Returns whether `handle` currently resolves to a live slot.
    pub fn contains(&self, handle: SlotHandle<T>) -> bool {
        self.dense_index_of(handle).is_some()
    }

    /// Maps a live [`SlotHandle`] to its current index in [`Self::as_slice`].
    #[inline]
    pub fn dense_index_of(&self, handle: SlotHandle<T>) -> Option<usize> {
        let meta = self.slots.get(handle.index as usize)?;
        if meta.occupied && meta.generation == handle.generation {
            Some(meta.dense_index as usize)
        } else {
            None
        }
    }

    /// Returns the handle owning dense index `dense_idx`.
    pub fn handle_at_dense(&self, dense_idx: usize) -> Option<SlotHandle<T>> {
        let &slot_idx = self.dense_to_slot.get(dense_idx)?;
        let meta = self.slots.get(slot_idx as usize)?;
        meta.occupied.then_some(SlotHandle {
            index: slot_idx,
            generation: meta.generation,
            _marker: PhantomData,
        })
    }

    /// O(1) immutable lookup.
    #[inline]
    pub fn get(&self, handle: SlotHandle<T>) -> Option<&T> {
        let idx = self.dense_index_of(handle)?;
        self.dense.get(idx)
    }

    /// O(1) mutable lookup.
    #[inline]
    pub fn get_mut(&mut self, handle: SlotHandle<T>) -> Option<&mut T> {
        let idx = self.dense_index_of(handle)?;
        self.dense.get_mut(idx)
    }

    /// O(1) swap-remove preserving dense packing; bumps slot generation (wrapping skips 0).
    pub fn remove(&mut self, handle: SlotHandle<T>) -> Option<T> {
        let dense_idx = self.dense_index_of(handle)?;
        let slot_idx = handle.index;
        let removed = self.dense.swap_remove(dense_idx);
        let _ = self.dense_to_slot.swap_remove(dense_idx);
        if dense_idx < self.dense.len() {
            let moved_slot = self.dense_to_slot[dense_idx];
            self.slots[moved_slot as usize].dense_index = dense_idx as u32;
        }
        let meta = &mut self.slots[slot_idx as usize];
        meta.occupied = false;
        meta.generation = next_generation(meta.generation);
        self.free_slots.push(slot_idx);
        Some(removed)
    }

    /// Clears all live elements while retaining allocated capacity and bumping generations.
    pub fn clear(&mut self) {
        self.free_slots.clear();
        for (slot_idx, meta) in self.slots.iter_mut().enumerate() {
            if meta.occupied {
                meta.occupied = false;
                meta.generation = next_generation(meta.generation);
            }
            self.free_slots.push(slot_idx as u32);
        }
        self.dense.clear();
        self.dense_to_slot.clear();
    }

    /// Contiguous packed slice for cache-friendly / SIMD iteration.
    #[inline]
    pub fn as_slice(&self) -> &[T] {
        &self.dense
    }

    /// Contiguous mutable packed slice for cache-friendly / SIMD updates.
    #[inline]
    pub fn as_mut_slice(&mut self) -> &mut [T] {
        &mut self.dense
    }

    /// Iterates `(handle, &value)` in dense memory order.
    pub fn iter(&self) -> impl Iterator<Item = (SlotHandle<T>, &T)> {
        self.dense_to_slot
            .iter()
            .zip(self.dense.iter())
            .map(|(&slot_idx, value)| {
                (
                    SlotHandle {
                        index: slot_idx,
                        generation: self.slots[slot_idx as usize].generation,
                        _marker: PhantomData,
                    },
                    value,
                )
            })
    }
}

fn next_generation(curr: u32) -> u32 {
    let next = curr.wrapping_add(1);
    if next == 0 { 1 } else { next }
}

/// Reusable linear byte bump arena (`O(1)` reset retaining backing capacity).
/// Designed for staging per-frame vertex/instance/contact byte slices with zero
/// steady-state system allocator traffic.
#[derive(Debug, Clone)]
pub struct ByteArena {
    storage: Vec<u8>,
    cursor: usize,
    high_water: usize,
}

impl Default for ByteArena {
    fn default() -> Self {
        Self::with_capacity(64 * 1024)
    }
}

impl ByteArena {
    /// Creates an arena pre-allocated to `capacity_bytes`.
    pub fn with_capacity(capacity_bytes: usize) -> Self {
        Self {
            storage: vec![0u8; capacity_bytes],
            cursor: 0,
            high_water: 0,
        }
    }

    /// Resets the bump cursor to `0` in O(1) while preserving allocated backing memory.
    #[inline]
    pub fn reset(&mut self) {
        self.cursor = 0;
    }

    /// Currently committed bytes since last [`Self::reset`].
    #[inline]
    pub fn used_bytes(&self) -> usize {
        self.cursor
    }

    /// Backing buffer byte capacity.
    #[inline]
    pub fn capacity_bytes(&self) -> usize {
        self.storage.len()
    }

    /// Peak committed byte count observed across frames.
    #[inline]
    pub fn high_water_bytes(&self) -> usize {
        self.high_water
    }

    /// Reserves `size` zeroed bytes aligned to `align` (rounded up to power of two >= 1)
    /// and returns the sub-range within [`Self::used_slice`].
    pub fn alloc_aligned(&mut self, size: usize, align: usize) -> Range<usize> {
        let align = align.max(1).next_power_of_two();
        let mask = align - 1;
        let start = (self.cursor + mask) & !mask;
        let end = start.checked_add(size).expect("ByteArena size overflow");
        if end > self.storage.len() {
            let grown = end.next_power_of_two().max(self.storage.len() * 2);
            self.storage.resize(grown, 0);
        } else {
            self.storage[start..end].fill(0);
        }
        self.cursor = end;
        self.high_water = self.high_water.max(end);
        start..end
    }

    /// Appends `data` aligned to `align` without heap allocation when within capacity.
    pub fn push_bytes(&mut self, data: &[u8], align: usize) -> Range<usize> {
        let align = align.max(1).next_power_of_two();
        let mask = align - 1;
        let start = (self.cursor + mask) & !mask;
        let end = start
            .checked_add(data.len())
            .expect("ByteArena size overflow");
        if end > self.storage.len() {
            let grown = end.next_power_of_two().max(self.storage.len() * 2);
            self.storage.resize(grown, 0);
        }
        self.storage[start..end].copy_from_slice(data);
        self.cursor = end;
        self.high_water = self.high_water.max(end);
        start..end
    }

    /// Immutable slice over a previously allocated range.
    #[inline]
    pub fn slice(&self, range: Range<usize>) -> &[u8] {
        &self.storage[range]
    }

    /// Mutable slice over a previously allocated range.
    #[inline]
    pub fn slice_mut(&mut self, range: Range<usize>) -> &mut [u8] {
        &mut self.storage[range]
    }

    /// Entire active byte span `[0..used_bytes()]`.
    #[inline]
    pub fn used_slice(&self) -> &[u8] {
        &self.storage[..self.cursor]
    }
}

/// Thread-safe reusable pool of `Vec<T>` scratch buffers that retain capacity
/// across frames so parallel stages avoid repeated heap allocations.
#[derive(Debug)]
pub struct ScratchPool<T> {
    free: Mutex<Vec<Vec<T>>>,
    default_capacity: usize,
}

impl<T> Default for ScratchPool<T> {
    fn default() -> Self {
        Self::new(64)
    }
}

impl<T> ScratchPool<T> {
    /// Creates an empty scratch pool seeding newly created buffers with `default_capacity`.
    pub fn new(default_capacity: usize) -> Self {
        Self {
            free: Mutex::new(Vec::new()),
            default_capacity,
        }
    }

    /// Checks out a cleared `Vec<T>` keeping its previously grown heap allocation.
    pub fn checkout(&self) -> ScratchGuard<'_, T> {
        let mut buf = self
            .free
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .pop()
            .unwrap_or_else(|| Vec::with_capacity(self.default_capacity));
        buf.clear();
        ScratchGuard {
            pool: self,
            buf: Some(buf),
        }
    }

    /// Number of currently idle cached buffers waiting in the pool.
    pub fn pooled_count(&self) -> usize {
        self.free.lock().unwrap_or_else(|p| p.into_inner()).len()
    }
}

/// RAII guard returning a [`Vec<T>`] scratch buffer to its [`ScratchPool`] on drop.
pub struct ScratchGuard<'a, T> {
    pool: &'a ScratchPool<T>,
    buf: Option<Vec<T>>,
}

impl<T> Deref for ScratchGuard<'_, T> {
    type Target = Vec<T>;

    fn deref(&self) -> &Self::Target {
        self.buf.as_ref().expect("scratch buffer live")
    }
}

impl<T> DerefMut for ScratchGuard<'_, T> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        self.buf.as_mut().expect("scratch buffer live")
    }
}

impl<T> Drop for ScratchGuard<'_, T> {
    fn drop(&mut self) {
        if let Some(mut buf) = self.buf.take() {
            buf.clear();
            let mut free = self.pool.free.lock().unwrap_or_else(|p| p.into_inner());
            if free.len() < 128 {
                free.push(buf);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slot_arena_dense_packing_and_aba_generation_safety() {
        let mut arena = SlotArena::with_capacity(8);
        let h1 = arena.insert(10u32);
        let h2 = arena.insert(20u32);
        let h3 = arena.insert(30u32);
        assert_eq!(arena.as_slice(), &[10, 20, 30]);
        assert_eq!(arena.remove(h2), Some(20));
        // h2 is stale; dense array stayed tightly packed via swap-remove of h3.
        assert_eq!(arena.get(h2), None);
        assert_eq!(arena.get(h3), Some(&30));
        assert_eq!(arena.as_slice(), &[10, 30]);

        let h4 = arena.insert(40u32);
        assert_ne!(h2, h4);
        assert_eq!(arena.get(h2), None);
        assert_eq!(arena.get(h4), Some(&40));
        assert_eq!(arena.get(h1), Some(&10));
        arena.clear();
        assert!(arena.is_empty());
        assert_eq!(arena.get(h1), None);
        assert_eq!(arena.get(h4), None);
    }

    #[test]
    fn byte_arena_reuses_capacity_across_resets() {
        let mut arena = ByteArena::with_capacity(256);
        let cap0 = arena.capacity_bytes();
        let r1 = arena.push_bytes(&[1, 2, 3], 16);
        assert_eq!(r1, 0..3);
        let r2 = arena.alloc_aligned(8, 16);
        assert_eq!(r2, 16..24);
        assert_eq!(arena.used_bytes(), 24);
        assert_eq!(arena.capacity_bytes(), cap0);

        arena.reset();
        assert_eq!(arena.used_bytes(), 0);
        assert_eq!(arena.high_water_bytes(), 24);
        let r3 = arena.push_bytes(&[9, 8, 7, 6], 4);
        assert_eq!(r3, 0..4);
        assert_eq!(arena.capacity_bytes(), cap0);
    }

    #[test]
    fn scratch_pool_reuses_heap_capacity_without_reallocating() {
        let pool: ScratchPool<u64> = ScratchPool::new(32);
        let ptr_first;
        {
            let mut buf = pool.checkout();
            buf.extend(0..200);
            ptr_first = buf.as_ptr();
        }
        assert_eq!(pool.pooled_count(), 1);
        {
            let mut buf2 = pool.checkout();
            assert!(buf2.is_empty());
            assert!(buf2.capacity() >= 200);
            buf2.push(42);
            assert_eq!(buf2.as_ptr(), ptr_first);
        }
    }
}
