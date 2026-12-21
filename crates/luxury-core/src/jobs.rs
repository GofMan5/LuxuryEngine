//! Multi-core CPU worker pool (`std` only, `unsafe_code = "forbid"`).
//!
//! Uses all hardware threads exposed by [`std::thread::available_parallelism`]
//! with atomic dynamic chunk stealing (`AtomicUsize`) so faster cores pick up
//! remaining work without static load skew. Calling threads participate as
//! worker 0 instead of blocking idly, and nested calls inside a pool thread
//! execute sequentially to guarantee zero deadlocks.
use std::{
    any::Any,
    cell::Cell,
    collections::VecDeque,
    num::NonZeroUsize,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::{
        Arc, Condvar, Mutex, OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
    thread::{self, JoinHandle},
};

type TaskFn = Box<dyn FnOnce() + Send + 'static>;

/// Isolates shared atomic work cursors to dedicated 128-byte cache lines to
/// avoid false sharing across multi-CCD/many-core CPUs.
#[repr(align(128))]
struct CachePaddedAtomicUsize(AtomicUsize);

impl CachePaddedAtomicUsize {
    const fn new(v: usize) -> Self {
        Self(AtomicUsize::new(v))
    }

    fn fetch_add(&self, val: usize, order: Ordering) -> usize {
        self.0.fetch_add(val, order)
    }
}

thread_local! {
    static IN_POOL_WORKER: Cell<bool> = const { Cell::new(false) };
}

struct PoolQueue {
    tasks: VecDeque<TaskFn>,
    shutdown: bool,
}

struct PoolShared {
    lock: Mutex<PoolQueue>,
    cv: Condvar,
}

struct Completion {
    lock: Mutex<CompletionState>,
    cv: Condvar,
}

struct CompletionState {
    remaining: usize,
    panic: Option<Box<dyn Any + Send + 'static>>,
}

impl Completion {
    fn new(remaining: usize) -> Arc<Self> {
        Arc::new(Self {
            lock: Mutex::new(CompletionState {
                remaining,
                panic: None,
            }),
            cv: Condvar::new(),
        })
    }

    fn finish_one(&self, panic_payload: Option<Box<dyn Any + Send + 'static>>) {
        let mut guard = self
            .lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        if panic_payload.is_some() && guard.panic.is_none() {
            guard.panic = panic_payload;
        }
        guard.remaining = guard.remaining.saturating_sub(1);
        if guard.remaining == 0 {
            self.cv.notify_all();
        }
    }

    fn wait(&self) {
        let mut guard = self
            .lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while guard.remaining > 0 {
            guard = self
                .cv
                .wait(guard)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        if let Some(payload) = guard.panic.take() {
            resume_unwind(payload);
        }
    }
}

/// Persistent multi-threaded worker pool scaled to available CPU cores.
pub struct JobPool {
    worker_count: usize,
    shared: Arc<PoolShared>,
    handles: Vec<JoinHandle<()>>,
}

struct TaskSlot<T> {
    ready: Mutex<Option<Result<T, Box<dyn Any + Send + 'static>>>>,
    cv: Condvar,
}

/// Handle to an asynchronous background job submitted via [`JobPool::spawn`].
pub struct TaskHandle<T> {
    slot: Arc<TaskSlot<T>>,
}

impl<T> TaskHandle<T> {
    /// Non-blocking readiness check.
    pub fn is_ready(&self) -> bool {
        self.slot
            .ready
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
            .is_some()
    }

    /// Non-blocking poll on frame boundaries: returns `Some(value)` once finished.
    pub fn try_take(&self) -> Option<T> {
        let mut guard = self
            .slot
            .ready
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        match guard.take()? {
            Ok(value) => Some(value),
            Err(payload) => resume_unwind(payload),
        }
    }

    /// Waits for the background task to complete and returns its result.
    pub fn join(self) -> T {
        let mut guard = self
            .slot
            .ready
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        while guard.is_none() {
            guard = self
                .slot
                .cv
                .wait(guard)
                .unwrap_or_else(|poisoned| poisoned.into_inner());
        }
        match guard.take().expect("task completed") {
            Ok(value) => value,
            Err(payload) => resume_unwind(payload),
        }
    }
}

impl JobPool {
    /// Returns the process-wide pool initialized once for all CPU cores.
    pub fn global() -> &'static Self {
        static GLOBAL: OnceLock<JobPool> = OnceLock::new();
        GLOBAL.get_or_init(Self::for_host_cores)
    }

    /// Creates a pool sized to `std::thread::available_parallelism()`.
    pub fn for_host_cores() -> Self {
        let cores = thread::available_parallelism().unwrap_or(NonZeroUsize::MIN);
        Self::with_threads(cores)
    }

    /// Creates a pool targeting `total_threads` concurrent execution lanes
    /// (the caller plus `total_threads - 1` persistent background workers).
    pub fn with_threads(total_threads: NonZeroUsize) -> Self {
        let worker_count = total_threads.get().max(1);
        let shared = Arc::new(PoolShared {
            lock: Mutex::new(PoolQueue {
                tasks: VecDeque::new(),
                shutdown: false,
            }),
            cv: Condvar::new(),
        });

        let mut handles = Vec::with_capacity(worker_count.saturating_sub(1));
        for idx in 1..worker_count {
            let shared_ref = Arc::clone(&shared);
            let builder = thread::Builder::new().name(format!("luxury-worker-{idx}"));
            let handle = builder
                .spawn(move || worker_loop(shared_ref))
                .expect("spawn engine worker thread");
            handles.push(handle);
        }

        Self {
            worker_count,
            shared,
            handles,
        }
    }

    /// Total concurrent CPU lanes (caller + background workers).
    pub fn worker_count(&self) -> usize {
        self.worker_count
    }

    pub(crate) fn is_in_worker() -> bool {
        IN_POOL_WORKER.get()
    }

    pub(crate) fn with_worker_flag<R>(f: impl FnOnce() -> R) -> R {
        let prev = IN_POOL_WORKER.get();
        IN_POOL_WORKER.set(true);
        let res = catch_unwind(AssertUnwindSafe(f));
        IN_POOL_WORKER.set(prev);
        match res {
            Ok(val) => val,
            Err(payload) => resume_unwind(payload),
        }
    }

    pub(crate) fn submit_raw(&self, work: TaskFn) {
        if self.handles.is_empty() || IN_POOL_WORKER.get() {
            work();
            return;
        }
        let mut guard = self
            .shared
            .lock
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        guard.tasks.push_back(work);
        self.shared.cv.notify_one();
    }

    /// Executes `count` indexed items across all pool lanes using dynamic
    /// work-stealing chunks when `count > min_grain` and `worker_count > 1`.
    pub fn parallel_for<F>(&self, count: usize, min_grain: usize, work: F)
    where
        F: Fn(usize) + Send + Sync + 'static,
    {
        if count == 0 {
            return;
        }
        let grain = min_grain.max(1);
        if self.worker_count <= 1 || count <= grain || IN_POOL_WORKER.get() {
            for i in 0..count {
                work(i);
            }
            return;
        }

        let work = Arc::new(work);
        let chunk_size = ((count / (self.worker_count * 4)).max(1)).min(grain.max(1));
        let num_chunks = count.div_ceil(chunk_size);
        let helpers = self.handles.len().min(num_chunks.saturating_sub(1));
        let next = Arc::new(CachePaddedAtomicUsize::new(0));
        let done = Completion::new(helpers);

        if helpers > 0 {
            let mut guard = self
                .shared
                .lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            for _ in 0..helpers {
                let w = Arc::clone(&work);
                let n = Arc::clone(&next);
                let d = Arc::clone(&done);
                guard.tasks.push_back(Box::new(move || {
                    let res = catch_unwind(AssertUnwindSafe(|| {
                        drain_chunks(count, chunk_size, &n, &*w);
                    }));
                    d.finish_one(res.err());
                }));
            }
            if helpers >= self.handles.len() {
                self.shared.cv.notify_all();
            } else {
                for _ in 0..helpers {
                    self.shared.cv.notify_one();
                }
            }
        }

        // Caller participates as lane 0 so no thread sits idle.
        let local_res = catch_unwind(AssertUnwindSafe(|| {
            let prev = IN_POOL_WORKER.get();
            IN_POOL_WORKER.set(true);
            drain_chunks(count, chunk_size, &next, &*work);
            IN_POOL_WORKER.set(prev);
        }));
        done.wait();
        if let Err(payload) = local_res {
            resume_unwind(payload);
        }
    }

    /// Maps every element of `items` in parallel while preserving exact index order.
    ///
    /// Uses contiguous per-lane slices with one exact-capacity `Vec<R>` per worker
    /// (zero sorting, zero per-chunk mutex contention).
    pub fn parallel_map<T, R, F>(&self, items: Vec<T>, min_grain: usize, map_fn: F) -> Vec<R>
    where
        T: Send + Sync + 'static,
        R: Send + 'static,
        F: Fn(&T) -> R + Send + Sync + 'static,
    {
        if items.is_empty() {
            return Vec::new();
        }
        let grain = min_grain.max(1);
        if self.worker_count <= 1 || items.len() <= grain || IN_POOL_WORKER.get() {
            return items.iter().map(map_fn).collect();
        }
        self.parallel_map_arc(Arc::from(items), grain, map_fn)
    }

    /// Maps a shared slice in parallel without cloning the input buffer.
    ///
    /// Partitions work into contiguous per-lane ranges so each lane allocates a
    /// single exact-capacity output `Vec<R>` with no sorting or lock contention.
    pub fn parallel_map_arc<T, R, F>(&self, items: Arc<[T]>, min_grain: usize, map_fn: F) -> Vec<R>
    where
        T: Send + Sync + 'static,
        R: Send + 'static,
        F: Fn(&T) -> R + Send + Sync + 'static,
    {
        let count = items.len();
        if count == 0 {
            return Vec::new();
        }
        let grain = min_grain.max(1);
        if self.worker_count <= 1 || count <= grain || IN_POOL_WORKER.get() {
            return items.iter().map(map_fn).collect();
        }

        let max_lanes = count.div_ceil(grain).max(1);
        let lanes = self.worker_count.min(max_lanes);
        if lanes <= 1 {
            return items.iter().map(map_fn).collect();
        }
        let helpers = lanes - 1;
        let lane_len = count.div_ceil(lanes);
        let map_fn = Arc::new(map_fn);
        let slots: Arc<Mutex<Vec<Option<Vec<R>>>>> =
            Arc::new(Mutex::new((0..helpers).map(|_| None).collect()));
        let done = Completion::new(helpers);

        {
            let mut guard = self
                .shared
                .lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            for lane_idx in 0..helpers {
                let start = (lane_idx + 1) * lane_len;
                let end = (start + lane_len).min(count);
                let items_ref = Arc::clone(&items);
                let map_ref = Arc::clone(&map_fn);
                let slots_ref = Arc::clone(&slots);
                let d = Arc::clone(&done);
                guard.tasks.push_back(Box::new(move || {
                    let res = catch_unwind(AssertUnwindSafe(|| {
                        if start < end {
                            let mut chunk = Vec::with_capacity(end - start);
                            for item in &items_ref[start..end] {
                                chunk.push(map_ref(item));
                            }
                            let mut guard = slots_ref.lock().unwrap_or_else(|p| p.into_inner());
                            guard[lane_idx] = Some(chunk);
                        }
                    }));
                    d.finish_one(res.err());
                }));
            }
            if helpers >= self.handles.len() {
                self.shared.cv.notify_all();
            } else {
                for _ in 0..helpers {
                    self.shared.cv.notify_one();
                }
            }
        }

        // Caller computes lane 0 directly into the final output buffer.
        let mut out = Vec::with_capacity(count);
        let lane0_end = lane_len.min(count);
        let local_res = catch_unwind(AssertUnwindSafe(|| {
            let prev = IN_POOL_WORKER.get();
            IN_POOL_WORKER.set(true);
            for item in &items[..lane0_end] {
                out.push(map_fn(item));
            }
            IN_POOL_WORKER.set(prev);
        }));
        done.wait();
        if let Err(payload) = local_res {
            resume_unwind(payload);
        }

        let mut chunks = slots.lock().unwrap_or_else(|p| p.into_inner());
        for chunk in chunks.iter_mut().flatten() {
            out.append(chunk);
        }
        out
    }

    /// Maps `items` directly into a caller-owned preallocated `out` slice using
    /// 100% safe disjoint `chunks_mut` slices (zero heap allocations, zero mutexes).
    pub fn parallel_map_into<T, R, F>(
        &self,
        items: &[T],
        out: &mut [R],
        min_grain: usize,
        map_fn: F,
    ) where
        T: Sync,
        R: Send,
        F: Fn(&T) -> R + Sync,
    {
        let count = items.len().min(out.len());
        if count == 0 {
            return;
        }
        // `std::thread::scope` spawns fresh OS threads on every call (~350-450 us on Windows);
        // gate spawning behind a large-grain floor so small slices stay zero-overhead sequential.
        let effective_grain = min_grain.max(32_768);
        let max_lanes = count.div_ceil(effective_grain).max(1);
        let lanes = self.worker_count.min(max_lanes);
        if lanes <= 1 || IN_POOL_WORKER.get() {
            for (dst, src) in out[..count].iter_mut().zip(&items[..count]) {
                *dst = map_fn(src);
            }
            return;
        }

        let chunk_size = count.div_ceil(lanes);
        let map_ref = &map_fn;
        thread::scope(|scope| {
            let mut rest_in = &items[..count];
            let mut rest_out = &mut out[..count];
            // Spawn lanes 1..lanes on disjoint slices; caller runs lane 0.
            let first_len = chunk_size.min(rest_in.len());
            let (in0, in_tail) = rest_in.split_at(first_len);
            let (out0, out_tail) = rest_out.split_at_mut(first_len);
            rest_in = in_tail;
            rest_out = out_tail;
            while !rest_in.is_empty() {
                let take = chunk_size.min(rest_in.len());
                let (in_chunk, in_next) = rest_in.split_at(take);
                let (out_chunk, out_next) = rest_out.split_at_mut(take);
                rest_in = in_next;
                rest_out = out_next;
                scope.spawn(move || {
                    IN_POOL_WORKER.set(true);
                    for (dst, src) in out_chunk.iter_mut().zip(in_chunk) {
                        *dst = map_ref(src);
                    }
                    IN_POOL_WORKER.set(false);
                });
            }
            let prev = IN_POOL_WORKER.get();
            IN_POOL_WORKER.set(true);
            for (dst, src) in out0.iter_mut().zip(in0) {
                *dst = map_ref(src);
            }
            IN_POOL_WORKER.set(prev);
        });
    }

    /// Submits a background task to run asynchronously on the pool's persistent
    /// worker threads without blocking the calling thread.
    pub fn spawn<T, F>(&self, work: F) -> TaskHandle<T>
    where
        T: Send + 'static,
        F: FnOnce() -> T + Send + 'static,
    {
        let slot = Arc::new(TaskSlot {
            ready: Mutex::new(None),
            cv: Condvar::new(),
        });
        if self.handles.is_empty() || IN_POOL_WORKER.get() {
            let res = catch_unwind(AssertUnwindSafe(work));
            *slot
                .ready
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner()) = Some(res);
            return TaskHandle { slot };
        }
        let slot_ref = Arc::clone(&slot);
        {
            let mut guard = self
                .shared
                .lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.tasks.push_back(Box::new(move || {
                let res = catch_unwind(AssertUnwindSafe(work));
                let mut ready = slot_ref
                    .ready
                    .lock()
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
                *ready = Some(res);
                slot_ref.cv.notify_all();
            }));
            self.shared.cv.notify_one();
        }
        TaskHandle { slot }
    }
}

impl Drop for JobPool {
    fn drop(&mut self) {
        {
            let mut guard = self
                .shared
                .lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            guard.shutdown = true;
            self.shared.cv.notify_all();
        }
        for handle in self.handles.drain(..) {
            let _ = handle.join();
        }
    }
}

/// Scoped work-stealing parallel map for non-`'static` borrowed slices
/// (such as `&[ModelAsset]` per-frame mesh building), using up to
/// [`JobPool::worker_count`] lanes without cloning large input buffers.
pub fn parallel_scope_map<T, R, F>(items: &[T], min_grain: usize, map_fn: F) -> Vec<R>
where
    T: Sync,
    R: Send,
    F: Fn(usize, &T) -> R + Sync,
{
    let count = items.len();
    if count == 0 {
        return Vec::new();
    }
    let lanes = JobPool::global().worker_count().min(count);
    let grain = min_grain.max(1);
    if lanes <= 1 || count <= grain || IN_POOL_WORKER.get() {
        return items
            .iter()
            .enumerate()
            .map(|(i, x)| map_fn(i, x))
            .collect();
    }

    let next = CachePaddedAtomicUsize::new(0);
    let chunk_size = (count / (lanes * 2)).clamp(1, grain.max(1));
    let collected: Mutex<Vec<(usize, Vec<R>)>> =
        Mutex::new(Vec::with_capacity(count.div_ceil(chunk_size)));

    thread::scope(|scope| {
        for _ in 1..lanes {
            scope.spawn(|| {
                IN_POOL_WORKER.set(true);
                drain_map_chunks(items, chunk_size, &next, &collected, &map_fn);
                IN_POOL_WORKER.set(false);
            });
        }
        let prev = IN_POOL_WORKER.get();
        IN_POOL_WORKER.set(true);
        drain_map_chunks(items, chunk_size, &next, &collected, &map_fn);
        IN_POOL_WORKER.set(prev);
    });

    let mut chunks = collected.into_inner().unwrap_or_else(|p| p.into_inner());
    chunks.sort_unstable_by_key(|(start, _)| *start);
    let mut out = Vec::with_capacity(count);
    for (_, chunk) in chunks {
        out.extend(chunk);
    }
    out
}

fn drain_map_chunks<T, R, F>(
    items: &[T],
    chunk_size: usize,
    next: &CachePaddedAtomicUsize,
    collected: &Mutex<Vec<(usize, Vec<R>)>>,
    map_fn: &F,
) where
    F: Fn(usize, &T) -> R,
{
    let total = items.len();
    let mut local = Vec::new();
    loop {
        let start = next.fetch_add(chunk_size, Ordering::Relaxed);
        if start >= total {
            break;
        }
        let end = (start + chunk_size).min(total);
        let mut chunk = Vec::with_capacity(end - start);
        for (offset, item) in items[start..end].iter().enumerate() {
            chunk.push(map_fn(start + offset, item));
        }
        local.push((start, chunk));
    }
    if !local.is_empty() {
        collected
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .extend(local);
    }
}

fn drain_chunks<F>(count: usize, chunk_size: usize, next: &CachePaddedAtomicUsize, work: &F)
where
    F: Fn(usize),
{
    loop {
        let start = next.fetch_add(chunk_size, Ordering::Relaxed);
        if start >= count {
            break;
        }
        let end = (start + chunk_size).min(count);
        for idx in start..end {
            work(idx);
        }
    }
}

fn worker_loop(shared: Arc<PoolShared>) {
    IN_POOL_WORKER.set(true);
    loop {
        let task = {
            let mut guard = shared
                .lock
                .lock()
                .unwrap_or_else(|poisoned| poisoned.into_inner());
            while guard.tasks.is_empty() && !guard.shutdown {
                guard = shared
                    .cv
                    .wait(guard)
                    .unwrap_or_else(|poisoned| poisoned.into_inner());
            }
            if guard.shutdown && guard.tasks.is_empty() {
                break;
            }
            guard.tasks.pop_front()
        };
        if let Some(task) = task {
            task();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::time::Duration;

    #[test]
    fn pool_executes_across_multiple_os_threads_and_handles_nested_calls() {
        let threads = NonZeroUsize::new(4).unwrap();
        let pool = Arc::new(JobPool::with_threads(threads));
        assert_eq!(pool.worker_count(), 4);

        let seen = Arc::new(Mutex::new(HashSet::new()));
        let sum = Arc::new(AtomicUsize::new(0));
        let seen_ref = Arc::clone(&seen);
        let sum_ref = Arc::clone(&sum);
        let pool_ref = Arc::clone(&pool);

        pool.parallel_for(200, 1, move |i| {
            if i < 4 {
                // Verify threads share work cleanly even when early tasks do heavier work.
                thread::sleep(Duration::from_millis(5));
            }
            // Verify nested call inside worker lane does not deadlock.
            pool_ref.parallel_for(3, 1, |_| {});
            seen_ref.lock().unwrap().insert(thread::current().id());
            sum_ref.fetch_add(i + 1, Ordering::Relaxed);
        });

        assert_eq!(sum.load(Ordering::Relaxed), 200 * 201 / 2);
        assert!(
            seen.lock().unwrap().len() >= 2,
            "expected multi-thread execution, got {} thread(s)",
            seen.lock().unwrap().len()
        );
    }

    #[test]
    fn parallel_map_and_scope_map_preserve_exact_order() {
        let pool = JobPool::with_threads(NonZeroUsize::new(4).unwrap());
        let input: Vec<usize> = (0..128).collect();
        let out = pool.parallel_map(input.clone(), 4, |v| v * 3 + 7);
        let expected: Vec<usize> = input.iter().map(|v| v * 3 + 7).collect();
        assert_eq!(out, expected);

        let arc_in: Arc<[usize]> = Arc::from(input.clone());
        let arc_out = pool.parallel_map_arc(arc_in, 4, |v| v * 3 + 7);
        assert_eq!(arc_out, expected);

        let mut into_out = vec![0usize; input.len()];
        pool.parallel_map_into(&input, &mut into_out, 4, |v| v * 3 + 7);
        assert_eq!(into_out, expected);

        let scoped = parallel_scope_map(&input, 4, |idx, v| idx + v * 2);
        let expected_scoped: Vec<usize> =
            input.iter().enumerate().map(|(i, v)| i + v * 2).collect();
        assert_eq!(scoped, expected_scoped);
    }

    #[test]
    fn global_pool_uses_all_available_host_cores() {
        let expected = thread::available_parallelism()
            .map(NonZeroUsize::get)
            .unwrap_or(1);
        assert_eq!(JobPool::global().worker_count(), expected);
    }

    #[test]
    fn spawn_runs_async_and_delivers_result() {
        let pool = JobPool::with_threads(NonZeroUsize::new(2).unwrap());
        let caller = thread::current().id();
        let handle = pool.spawn(move || (10usize + 32, thread::current().id()));
        let (value, worker) = handle.join();
        assert_eq!(value, 42);
        assert_ne!(worker, caller);
    }
}
