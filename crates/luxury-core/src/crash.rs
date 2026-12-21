//! Crash diagnostic report & PII-redacted mini-dump writer (`std`-only).
//! Strips OS usernames/home paths, auth/RCON tokens, and email addresses before disk output.

use std::collections::VecDeque;
use std::fmt::Write as _;
use std::fs;
use std::io;
use std::path::{Path, PathBuf};

pub const MAX_CRASH_EVENTS: usize = 64;

#[derive(Debug, Default)]
pub struct CrashEventRing {
    events: VecDeque<String>,
}

impl CrashEventRing {
    pub fn push(&mut self, event: impl Into<String>) {
        if self.events.len() >= MAX_CRASH_EVENTS {
            self.events.pop_front();
        }
        self.events.push_back(event.into());
    }

    pub fn snapshot(&self) -> Vec<String> {
        self.events.iter().cloned().collect()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CrashContext {
    pub engine_version: String,
    pub gpu_adapter: String,
    pub gpu_backend: String,
    pub location: String,
    pub message: String,
    pub recent_events: Vec<String>,
}

/// Redacts OS user home directories, secret/token fields, and email addresses.
pub fn redact_pii(input: &str) -> String {
    let mut s = redact_user_segment(input, "C:\\Users\\", '\\');
    s = redact_user_segment(&s, "C:/Users/", '/');
    s = redact_user_segment(&s, "/home/", '/');
    s = redact_secrets(&s);
    redact_emails(&s)
}

fn redact_user_segment(input: &str, prefix: &str, sep: char) -> String {
    let lower = input.to_ascii_lowercase();
    let p_lower = prefix.to_ascii_lowercase();
    let mut out = String::with_capacity(input.len());
    let mut idx = 0usize;
    while let Some(rel) = lower[idx..].find(&p_lower) {
        let start = idx + rel;
        out.push_str(&input[idx..start]);
        out.push_str(&input[start..start + prefix.len()]);
        out.push_str("<redacted>");
        let after = start + prefix.len();
        if let Some(next_sep) = input[after..].find(sep) {
            idx = after + next_sep;
        } else {
            idx = input.len();
            break;
        }
    }
    out.push_str(&input[idx..]);
    out
}

fn redact_secrets(input: &str) -> String {
    let mut words = Vec::new();
    for tok in input.split_whitespace() {
        let lower = tok.to_ascii_lowercase();
        if lower.starts_with("token=")
            || lower.starts_with("secret=")
            || lower.starts_with("password=")
            || lower.starts_with("bearer=")
        {
            let eq = tok.find('=').unwrap_or(tok.len());
            words.push(format!("{}=<redacted>", &tok[..eq]));
        } else {
            words.push(tok.to_owned());
        }
    }
    words.join(" ")
}

fn redact_emails(input: &str) -> String {
    let mut words = Vec::new();
    for tok in input.split(' ') {
        if let Some(at) = tok.find('@')
            && at > 0
            && tok[at + 1..].contains('.')
        {
            words.push("<redacted-email>".to_owned());
        } else {
            words.push(tok.to_owned());
        }
    }
    words.join(" ")
}

pub fn format_crash_report(ctx: &CrashContext) -> String {
    let mut out = String::new();
    let _ = writeln!(out, "=== LuxuryEngine Crash Report ===");
    let _ = writeln!(out, "engine_version: {}", redact_pii(&ctx.engine_version));
    let _ = writeln!(out, "gpu_backend:    {}", redact_pii(&ctx.gpu_backend));
    let _ = writeln!(out, "gpu_adapter:    {}", redact_pii(&ctx.gpu_adapter));
    let _ = writeln!(out, "location:       {}", redact_pii(&ctx.location));
    let _ = writeln!(out, "message:        {}", redact_pii(&ctx.message));
    let _ = writeln!(out, "recent_events ({}):", ctx.recent_events.len());
    for (i, ev) in ctx.recent_events.iter().enumerate() {
        let _ = writeln!(out, "  [{i}] {}", redact_pii(ev));
    }
    out
}

pub fn write_crash_minidump(dir: &Path, ctx: &CrashContext) -> io::Result<PathBuf> {
    fs::create_dir_all(dir)?;
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let path = dir.join(format!("luxury-crash-{}-{nanos}.txt", std::process::id()));
    let body = format_crash_report(ctx);
    fs::write(&path, body)?;
    Ok(path)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn crash_report_redacts_pii_paths_tokens_emails_and_writes_dump() {
        let mut ring = CrashEventRing::default();
        ring.push("Loaded C:\\Users\\Bob\\secret_scene.json token=supersecret123");
        ring.push("Contact admin@example.com for license");

        let ctx = CrashContext {
            engine_version: "0.1.0".into(),
            gpu_adapter: "NVIDIA RTX 3060".into(),
            gpu_backend: "Vulkan".into(),
            location: "C:/Users/Alice/workspace/main.rs:42".into(),
            message: "panic with password=hunter2".into(),
            recent_events: ring.snapshot(),
        };
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("luxury_crash_{nanos}"));
        let dump_path = write_crash_minidump(&dir, &ctx).unwrap();
        let text = fs::read_to_string(&dump_path).unwrap();

        assert!(!text.contains("Bob"));
        assert!(!text.contains("Alice"));
        assert!(!text.contains("supersecret123"));
        assert!(!text.contains("hunter2"));
        assert!(!text.contains("admin@example.com"));
        assert!(text.contains("<redacted>"));
        assert!(text.contains("<redacted-email>"));
        assert!(text.contains("NVIDIA RTX 3060"));

        let _ = fs::remove_dir_all(&dir);
    }
}
