//! Live CPU/GPU/Physics/Network flamegraph timeline and Chrome Tracing / Perfetto JSON exporter.

use std::collections::{BTreeMap, VecDeque};
use std::fmt::Write as _;
use std::sync::Mutex;

pub const MAX_PROFILE_SPANS: usize = 8192;
pub const MAX_MEMORY_SNAPSHOTS: usize = 512;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum ProfileCategory {
    CpuTask,
    GpuPass,
    Physics,
    Network,
    Memory,
}

impl ProfileCategory {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::CpuTask => "cpu",
            Self::GpuPass => "gpu",
            Self::Physics => "physics",
            Self::Network => "network",
            Self::Memory => "memory",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProfileSpan {
    pub name: String,
    pub category: ProfileCategory,
    pub thread_id: u32,
    pub start_us: u64,
    pub duration_us: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct MemorySnapshot {
    pub frame: u64,
    pub timestamp_us: u64,
    pub vram_bytes: u64,
    pub ram_arena_bytes: u64,
    pub net_tx_bps: u32,
    pub net_rx_bps: u32,
}

struct TimelineInner {
    spans: VecDeque<ProfileSpan>,
    snapshots: VecDeque<MemorySnapshot>,
}

/// Thread-safe ring-buffered profiler timeline exporting Chrome Tracing / Perfetto JSON.
pub struct ProfilerTimeline {
    inner: Mutex<TimelineInner>,
}

impl Default for ProfilerTimeline {
    fn default() -> Self {
        Self {
            inner: Mutex::new(TimelineInner {
                spans: VecDeque::with_capacity(256),
                snapshots: VecDeque::with_capacity(64),
            }),
        }
    }
}

impl ProfilerTimeline {
    pub fn record_span(&self, span: ProfileSpan) {
        let Ok(mut g) = self.inner.lock() else {
            return;
        };
        if g.spans.len() >= MAX_PROFILE_SPANS {
            g.spans.pop_front();
        }
        g.spans.push_back(span);
    }

    pub fn record_snapshot(&self, snap: MemorySnapshot) {
        let Ok(mut g) = self.inner.lock() else {
            return;
        };
        if g.snapshots.len() >= MAX_MEMORY_SNAPSHOTS {
            g.snapshots.pop_front();
        }
        g.snapshots.push_back(snap);
    }

    pub fn span_count(&self) -> usize {
        self.inner.lock().map_or(0, |g| g.spans.len())
    }

    pub fn category_totals_us(&self) -> BTreeMap<ProfileCategory, u64> {
        let mut out = BTreeMap::new();
        let Ok(g) = self.inner.lock() else {
            return out;
        };
        for sp in &g.spans {
            *out.entry(sp.category).or_insert(0) += sp.duration_us;
        }
        out
    }

    /// Exports spans and memory/network counters in Chrome Tracing / Perfetto JSON format.
    pub fn export_chrome_trace_json(&self) -> String {
        let Ok(g) = self.inner.lock() else {
            return r#"{"traceEvents":[]}"#.to_owned();
        };
        let mut out = String::with_capacity(64 + g.spans.len() * 110 + g.snapshots.len() * 120);
        out.push_str(r#"{"traceEvents":["#);
        let mut first = true;
        for sp in &g.spans {
            if !first {
                out.push(',');
            }
            first = false;
            let safe_name = sanitize_json_field(&sp.name);
            let _ = write!(
                out,
                r#"{{"name":"{}","cat":"{}","ph":"X","ts":{},"dur":{},"pid":1,"tid":{}}}"#,
                safe_name,
                sp.category.as_str(),
                sp.start_us,
                sp.duration_us,
                sp.thread_id
            );
        }
        for snap in &g.snapshots {
            if !first {
                out.push(',');
            }
            first = false;
            let _ = write!(
                out,
                r#"{{"name":"MemoryAndNet","cat":"memory","ph":"C","ts":{},"pid":1,"args":{{"vram_bytes":{},"ram_arena_bytes":{},"net_tx_bps":{},"net_rx_bps":{}}}}}"#,
                snap.timestamp_us,
                snap.vram_bytes,
                snap.ram_arena_bytes,
                snap.net_tx_bps,
                snap.net_rx_bps
            );
        }
        out.push_str("]}");
        out
    }
}

fn sanitize_json_field(raw: &str) -> String {
    let mut out = String::with_capacity(raw.len());
    for ch in raw.chars() {
        match ch {
            '"' => out.push('\''),
            '\\' => out.push('/'),
            c if c.is_control() => out.push(' '),
            c => out.push(c),
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn profiler_records_bounded_spans_and_exports_perfetto_json() {
        let prof = ProfilerTimeline::default();
        for i in 0..(MAX_PROFILE_SPANS + 25) {
            prof.record_span(ProfileSpan {
                name: format!("Task_{i}"),
                category: if i % 2 == 0 {
                    ProfileCategory::CpuTask
                } else {
                    ProfileCategory::GpuPass
                },
                thread_id: (i % 4) as u32,
                start_us: (i as u64) * 100,
                duration_us: 85,
            });
        }
        assert_eq!(prof.span_count(), MAX_PROFILE_SPANS);
        prof.record_snapshot(MemorySnapshot {
            frame: 12,
            timestamp_us: 1200,
            vram_bytes: 64 * 1024 * 1024,
            ram_arena_bytes: 8 * 1024 * 1024,
            net_tx_bps: 18_400,
            net_rx_bps: 9_100,
        });
        let totals = prof.category_totals_us();
        assert!(totals[&ProfileCategory::CpuTask] > 0);
        let json = prof.export_chrome_trace_json();
        assert!(json.starts_with(r#"{"traceEvents":["#));
        assert!(json.ends_with("]}"));
        assert!(json.contains(r#""ph":"X""#));
        assert!(json.contains(r#""ph":"C""#));
        assert!(json.contains("vram_bytes"));
    }
}
