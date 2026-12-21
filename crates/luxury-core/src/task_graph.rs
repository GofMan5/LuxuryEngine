//! Dependency-aware Task-Graph (DAG) scheduler executed across [`JobPool`].
//!
//! Tasks declare explicit [`TaskNodeId`] predecessors and [`ResourceAccess`]
//! descriptors (`Read`/`Write`). Concurrent readers run in parallel across CPU
//! lanes while writers automatically serialize after prior readers/writers
//! touching the same resource ID, capturing per-node timing telemetry.
use crate::jobs::JobPool;
use std::{
    any::Any,
    collections::{HashMap, HashSet},
    fmt,
    panic::{AssertUnwindSafe, catch_unwind, resume_unwind},
    sync::{
        Arc, Condvar, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    time::Instant,
};

type NodeFn = Box<dyn FnOnce() + Send + 'static>;

/// Index of a scheduled node inside a [`TaskGraph`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct TaskNodeId(pub usize);

/// Logical resource tag used to synthesize read/write hazard barriers automatically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct ResourceId(pub u64);

/// Read or exclusive-write declaration on a [`ResourceId`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct ResourceAccess {
    pub resource: ResourceId,
    pub write: bool,
}

impl ResourceAccess {
    /// Shared concurrent read declaration.
    pub const fn read(resource: ResourceId) -> Self {
        Self {
            resource,
            write: false,
        }
    }

    /// Exclusive write declaration.
    pub const fn write(resource: ResourceId) -> Self {
        Self {
            resource,
            write: true,
        }
    }
}

/// Errors returned when validating a [`TaskGraph`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TaskGraphError {
    UnknownDependency { node: usize, dependency: usize },
    SelfDependency(usize),
    CycleDetected,
}

impl fmt::Display for TaskGraphError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownDependency { node, dependency } => {
                write!(f, "task {node} depends on unknown task {dependency}")
            }
            Self::SelfDependency(node) => write!(f, "task {node} depends on itself"),
            Self::CycleDetected => f.write_str("task graph contains a dependency cycle"),
        }
    }
}

impl std::error::Error for TaskGraphError {}

/// Measured timing sample recorded during a [`CompiledTaskGraph::execute`] run.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskProfileSample {
    pub name: &'static str,
    pub node: TaskNodeId,
    pub start_ns: u64,
    pub end_ns: u64,
}

/// Execution telemetry from one DAG run.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TaskGraphReport {
    pub total_ns: u64,
    pub samples: Vec<TaskProfileSample>,
}

struct TaskEntry {
    name: &'static str,
    explicit_deps: Vec<TaskNodeId>,
    accesses: Vec<ResourceAccess>,
    func: Option<NodeFn>,
}

/// Mutable builder for constructing a frame or subsystem task DAG.
#[derive(Default)]
pub struct TaskGraph {
    nodes: Vec<TaskEntry>,
}

impl TaskGraph {
    /// Creates an empty task graph.
    pub fn new() -> Self {
        Self { nodes: Vec::new() }
    }

    /// Registers a task node with optional resource declarations and explicit predecessor IDs.
    pub fn add_task<F>(
        &mut self,
        name: &'static str,
        accesses: &[ResourceAccess],
        after: &[TaskNodeId],
        work: F,
    ) -> TaskNodeId
    where
        F: FnOnce() + Send + 'static,
    {
        let id = TaskNodeId(self.nodes.len());
        self.nodes.push(TaskEntry {
            name,
            explicit_deps: after.to_vec(),
            accesses: accesses.to_vec(),
            func: Some(Box::new(work)),
        });
        id
    }

    /// Number of registered tasks.
    pub fn len(&self) -> usize {
        self.nodes.len()
    }

    /// Whether no tasks are registered.
    pub fn is_empty(&self) -> bool {
        self.nodes.is_empty()
    }

    /// Resolves explicit edges and automatic Read/Write resource hazard edges,
    /// verifying acyclicity before returning an executable [`CompiledTaskGraph`].
    pub fn compile(self) -> Result<CompiledTaskGraph, TaskGraphError> {
        let count = self.nodes.len();
        let mut dependents: Vec<HashSet<usize>> = vec![HashSet::new(); count];

        for (node_idx, entry) in self.nodes.iter().enumerate() {
            for dep in &entry.explicit_deps {
                if dep.0 >= count {
                    return Err(TaskGraphError::UnknownDependency {
                        node: node_idx,
                        dependency: dep.0,
                    });
                }
                if dep.0 == node_idx {
                    return Err(TaskGraphError::SelfDependency(node_idx));
                }
                dependents[dep.0].insert(node_idx);
            }
        }

        // Synthesize Read/Write hazard edges per ResourceId in submission order:
        // - Readers depend on the most recent writer.
        // - A writer depends on all readers since the last writer (or on the last writer).
        let mut last_writer: HashMap<ResourceId, usize> = HashMap::new();
        let mut active_readers: HashMap<ResourceId, Vec<usize>> = HashMap::new();

        for (node_idx, entry) in self.nodes.iter().enumerate() {
            for access in &entry.accesses {
                if access.write {
                    if let Some(readers) = active_readers.get_mut(&access.resource) {
                        for &r in readers.iter() {
                            if r != node_idx {
                                dependents[r].insert(node_idx);
                            }
                        }
                        readers.clear();
                    }
                    if let Some(&prev_writer) = last_writer.get(&access.resource)
                        && prev_writer != node_idx
                    {
                        dependents[prev_writer].insert(node_idx);
                    }
                    last_writer.insert(access.resource, node_idx);
                } else {
                    if let Some(&prev_writer) = last_writer.get(&access.resource)
                        && prev_writer != node_idx
                    {
                        dependents[prev_writer].insert(node_idx);
                    }
                    active_readers
                        .entry(access.resource)
                        .or_default()
                        .push(node_idx);
                }
            }
        }

        let mut in_degree = vec![0usize; count];
        let mut adj = vec![Vec::new(); count];
        for (u, children) in dependents.into_iter().enumerate() {
            let mut sorted: Vec<usize> = children.into_iter().collect();
            sorted.sort_unstable();
            for &v in &sorted {
                in_degree[v] += 1;
            }
            adj[u] = sorted;
        }

        // Kahn's topological check for cycles.
        let mut check_in = in_degree.clone();
        let mut ready: Vec<usize> = (0..count).filter(|&i| check_in[i] == 0).collect();
        let mut visited = 0usize;
        while let Some(u) = ready.pop() {
            visited += 1;
            for &v in &adj[u] {
                check_in[v] -= 1;
                if check_in[v] == 0 {
                    ready.push(v);
                }
            }
        }
        if visited != count {
            return Err(TaskGraphError::CycleDetected);
        }

        let nodes = self
            .nodes
            .into_iter()
            .enumerate()
            .map(|(idx, entry)| CompiledNode {
                name: entry.name,
                dependents: adj[idx].clone(),
                in_degree: in_degree[idx],
                func: entry.func,
            })
            .collect();

        Ok(CompiledTaskGraph { nodes })
    }
}

struct CompiledNode {
    name: &'static str,
    dependents: Vec<usize>,
    in_degree: usize,
    func: Option<NodeFn>,
}

/// Validated executable DAG ready for one parallel dispatch on [`JobPool`].
pub struct CompiledTaskGraph {
    nodes: Vec<CompiledNode>,
}

impl CompiledTaskGraph {
    /// Number of nodes in this compiled graph.
    pub fn node_count(&self) -> usize {
        self.nodes.len()
    }

    /// Topological outgoing edge list for inspection and unit verification.
    pub fn dependents_of(&self, node: TaskNodeId) -> Option<&[usize]> {
        self.nodes.get(node.0).map(|n| n.dependents.as_slice())
    }

    /// Executes every task once dependencies are satisfied across [`JobPool`],
    /// returning per-node timings. Consumes the compiled graph.
    pub fn execute(mut self, pool: &JobPool) -> TaskGraphReport {
        let count = self.nodes.len();
        if count == 0 {
            return TaskGraphReport::default();
        }
        let t0 = Instant::now();

        if pool.worker_count() <= 1 || JobPool::is_in_worker() || count == 1 {
            return self.execute_serial(t0);
        }

        let initial_ready: Vec<usize> = self
            .nodes
            .iter()
            .enumerate()
            .filter_map(|(i, n)| (n.in_degree == 0).then_some(i))
            .collect();
        let active_workers = pool.worker_count().min(count).max(1);
        let shared_pull = Arc::new(PullDagState {
            pending_deps: self
                .nodes
                .iter()
                .map(|n| AtomicUsize::new(n.in_degree))
                .collect(),
            funcs: self
                .nodes
                .iter_mut()
                .map(|n| Mutex::new(n.func.take()))
                .collect(),
            names: self.nodes.iter().map(|n| n.name).collect(),
            dependents: self
                .nodes
                .iter_mut()
                .map(|n| std::mem::take(&mut n.dependents))
                .collect(),
            remaining: AtomicUsize::new(count),
            ready_queue: Arc::new((Mutex::new(initial_ready), Condvar::new())),
            samples: Mutex::new(Vec::with_capacity(count)),
            panic_payload: Mutex::new(None),
            t0,
        });

        for _ in 1..active_workers {
            let st = Arc::clone(&shared_pull);
            pool.submit_raw(Box::new(move || drain_dag_queue(&st)));
        }
        // Caller participates as worker lane 0 until all DAG nodes finish!
        JobPool::with_worker_flag(|| drain_dag_queue(&shared_pull));

        if let Some(payload) = shared_pull
            .panic_payload
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take()
        {
            resume_unwind(payload);
        }

        let mut samples = std::mem::take(
            &mut *shared_pull
                .samples
                .lock()
                .unwrap_or_else(|p| p.into_inner()),
        );
        samples.sort_unstable_by_key(|s| (s.start_ns, s.node.0));
        TaskGraphReport {
            total_ns: t0.elapsed().as_nanos() as u64,
            samples,
        }
    }

    fn execute_serial(&mut self, t0: Instant) -> TaskGraphReport {
        let count = self.nodes.len();
        let mut in_deg: Vec<usize> = self.nodes.iter().map(|n| n.in_degree).collect();
        let mut ready: Vec<usize> = (0..count).filter(|&i| in_deg[i] == 0).collect();
        ready.reverse();
        let mut samples = Vec::with_capacity(count);
        while let Some(idx) = ready.pop() {
            let start_ns = t0.elapsed().as_nanos() as u64;
            if let Some(func) = self.nodes[idx].func.take() {
                func();
            }
            let end_ns = t0.elapsed().as_nanos() as u64;
            samples.push(TaskProfileSample {
                name: self.nodes[idx].name,
                node: TaskNodeId(idx),
                start_ns,
                end_ns,
            });
            let deps = std::mem::take(&mut self.nodes[idx].dependents);
            for d in deps {
                in_deg[d] -= 1;
                if in_deg[d] == 0 {
                    ready.push(d);
                }
            }
        }
        TaskGraphReport {
            total_ns: t0.elapsed().as_nanos() as u64,
            samples,
        }
    }
}

struct PullDagState {
    pending_deps: Vec<AtomicUsize>,
    funcs: Vec<Mutex<Option<NodeFn>>>,
    names: Vec<&'static str>,
    dependents: Vec<Vec<usize>>,
    remaining: AtomicUsize,
    ready_queue: Arc<(Mutex<Vec<usize>>, Condvar)>,
    samples: Mutex<Vec<TaskProfileSample>>,
    panic_payload: Mutex<Option<Box<dyn Any + Send + 'static>>>,
    t0: Instant,
}

fn drain_dag_queue(state: &PullDagState) {
    let (lock, cv) = &*state.ready_queue;
    loop {
        let idx = {
            let mut queue = lock.lock().unwrap_or_else(|p| p.into_inner());
            loop {
                if let Some(next_idx) = queue.pop() {
                    break Some(next_idx);
                }
                if state.remaining.load(Ordering::Acquire) == 0 {
                    break None;
                }
                queue = cv.wait(queue).unwrap_or_else(|p| p.into_inner());
            }
        };
        let Some(idx) = idx else {
            break;
        };

        let work = state.funcs[idx]
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .take();
        if let Some(work) = work {
            let start_ns = state.t0.elapsed().as_nanos() as u64;
            let res = catch_unwind(AssertUnwindSafe(work));
            let end_ns = state.t0.elapsed().as_nanos() as u64;
            match res {
                Ok(()) => {
                    state
                        .samples
                        .lock()
                        .unwrap_or_else(|p| p.into_inner())
                        .push(TaskProfileSample {
                            name: state.names[idx],
                            node: TaskNodeId(idx),
                            start_ns,
                            end_ns,
                        });
                }
                Err(err) => {
                    let mut p = state
                        .panic_payload
                        .lock()
                        .unwrap_or_else(|x| x.into_inner());
                    if p.is_none() {
                        *p = Some(err);
                    }
                }
            }
        }

        let mut unlocked = Vec::new();
        for &dep_idx in &state.dependents[idx] {
            if state.pending_deps[dep_idx].fetch_sub(1, Ordering::AcqRel) == 1 {
                unlocked.push(dep_idx);
            }
        }
        let done_all = state.remaining.fetch_sub(1, Ordering::AcqRel) == 1;
        if !unlocked.is_empty() || done_all {
            let mut queue = lock.lock().unwrap_or_else(|p| p.into_inner());
            queue.extend(unlocked);
            cv.notify_all();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;
    use std::num::NonZeroUsize;
    use std::thread;
    use std::time::Duration;

    #[test]
    fn dag_runs_concurrent_readers_in_parallel_and_serializes_writer() {
        let pool = JobPool::with_threads(NonZeroUsize::new(4).unwrap());
        let res_world = ResourceId(1);
        let res_audio = ResourceId(2);
        let trace = Arc::new(Mutex::new(Vec::new()));
        let threads = Arc::new(Mutex::new(HashSet::new()));
        let rendezvous = Arc::new((Mutex::new(0usize), std::sync::Condvar::new()));
        let wait_both = |rv: &(Mutex<usize>, std::sync::Condvar)| {
            let (lock, cv) = rv;
            let mut arrived = lock.lock().unwrap();
            *arrived += 1;
            if *arrived >= 2 {
                cv.notify_all();
                return;
            }
            let (guard, timeout) = cv
                .wait_timeout_while(arrived, Duration::from_secs(5), |count| *count < 2)
                .unwrap();
            assert!(
                !timeout.timed_out() && *guard >= 2,
                "concurrent readers did not overlap in parallel"
            );
        };

        let mut graph = TaskGraph::new();
        let t1 = Arc::clone(&trace);
        let th1 = Arc::clone(&threads);
        let rv1 = Arc::clone(&rendezvous);
        let r1 = graph.add_task(
            "read_a",
            &[ResourceAccess::read(res_world)],
            &[],
            move || {
                wait_both(&rv1);
                th1.lock().unwrap().insert(thread::current().id());
                t1.lock().unwrap().push("read_a");
            },
        );
        let t2 = Arc::clone(&trace);
        let th2 = Arc::clone(&threads);
        let rv2 = Arc::clone(&rendezvous);
        let r2 = graph.add_task(
            "read_b",
            &[ResourceAccess::read(res_world)],
            &[],
            move || {
                wait_both(&rv2);
                th2.lock().unwrap().insert(thread::current().id());
                t2.lock().unwrap().push("read_b");
            },
        );
        let t3 = Arc::clone(&trace);
        let _indep = graph.add_task(
            "audio",
            &[ResourceAccess::write(res_audio)],
            &[],
            move || {
                t3.lock().unwrap().push("audio");
            },
        );
        let t4 = Arc::clone(&trace);
        let w = graph.add_task(
            "write_world",
            &[ResourceAccess::write(res_world)],
            &[],
            move || {
                t4.lock().unwrap().push("write_world");
            },
        );
        let t5 = Arc::clone(&trace);
        let after_write = graph.add_task(
            "post_read",
            &[ResourceAccess::read(res_world)],
            &[],
            move || {
                t5.lock().unwrap().push("post_read");
            },
        );

        let compiled = graph.compile().expect("acyclic graph");
        assert!(compiled.dependents_of(r1).unwrap().contains(&w.0));
        assert!(compiled.dependents_of(r2).unwrap().contains(&w.0));
        assert!(compiled.dependents_of(w).unwrap().contains(&after_write.0));

        let report = compiled.execute(&pool);
        assert_eq!(report.samples.len(), 5);
        assert!(threads.lock().unwrap().len() >= 2);
        let log = trace.lock().unwrap();
        let pos_r1 = log.iter().position(|&s| s == "read_a").unwrap();
        let pos_r2 = log.iter().position(|&s| s == "read_b").unwrap();
        let pos_w = log.iter().position(|&s| s == "write_world").unwrap();
        let pos_post = log.iter().position(|&s| s == "post_read").unwrap();
        assert!(pos_r1 < pos_w && pos_r2 < pos_w && pos_w < pos_post);
    }

    #[test]
    fn dag_rejects_bad_dependencies() {
        let mut bad_dep = TaskGraph::new();
        bad_dep.add_task("a", &[], &[TaskNodeId(99)], || {});
        assert!(matches!(
            bad_dep.compile(),
            Err(TaskGraphError::UnknownDependency { .. })
        ));

        let mut self_dep = TaskGraph::new();
        self_dep.add_task("self", &[], &[TaskNodeId(0)], || {});
        assert!(matches!(
            self_dep.compile(),
            Err(TaskGraphError::SelfDependency(0))
        ));
    }
}
