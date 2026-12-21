//! MCP newline-delimited stdio server entry points for headless and editor hosts.
use crate::admission::AdmittedReader;
use crate::host::{HostError, HostPolicy, McpHost};
use crate::tools;
use luxury_scene::{CommandGateway, Grant, Uuid};
use rmcp::ServiceExt;
use std::collections::BTreeSet;
use std::path::Path;
use std::sync::{Arc, Mutex};

/// Explicit host-level write capabilities granted at launch (never read from
/// project/scene files or tool arguments).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct McpWriteGrants {
    pub scene_write: bool,
    pub scene_delete: bool,
    pub project_save: bool,
}

impl McpWriteGrants {
    pub(crate) fn into_set(self) -> BTreeSet<Grant> {
        let mut grants = BTreeSet::new();
        if self.scene_write {
            grants.insert(Grant::SceneWrite);
        }
        if self.scene_delete {
            grants.insert(Grant::SceneDelete);
        }
        if self.project_save {
            grants.insert(Grant::ProjectSave);
        }
        grants
    }
}

/// Exposes the admission verdict without touching the protocol stream.
pub(crate) struct InspectingReader<R> {
    pub(crate) inner: AdmittedReader<R>,
    pub(crate) observed: Arc<Mutex<Option<crate::admission::Violation>>>,
}

impl<R: tokio::io::AsyncRead + Unpin> tokio::io::AsyncRead for InspectingReader<R> {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let this = &mut *self;
        let result = std::pin::Pin::new(&mut this.inner).poll_read(cx, buf);
        if let Some(violation) = this.inner.violation {
            *this
                .observed
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner) = Some(violation);
        }
        result
    }
}

/// Serve the read-only MCP catalog over newline-delimited stdio (`luxury-player --mcp-stdio`).
pub fn serve_stdio(root: &Path) -> Result<(), HostError> {
    serve_stdio_with_grants(root, McpWriteGrants::default())
}

/// Serve MCP over newline-delimited stdio on a standalone headless owner with
/// explicit host-issued write grants.
pub fn serve_stdio_with_grants(root: &Path, grants: McpWriteGrants) -> Result<(), HostError> {
    let policy = HostPolicy::from_write_grants(grants);
    let host = McpHost::new(root, policy)?;
    serve_host_stdio(host)
}

/// Serve MCP over newline-delimited stdio sharing an active editor's single
/// [`CommandGateway`] and project owner lock (`owner_mode = "editor"`).
/// Returns when stdin reaches EOF so the caller can exit the editor host.
pub fn serve_stdio_on_gateway(
    gateway: Arc<Mutex<CommandGateway>>,
    session_id: Uuid,
    grants: McpWriteGrants,
    on_commit: Arc<dyn Fn() + Send + Sync>,
) -> Result<(), HostError> {
    let policy = HostPolicy::from_write_grants(grants);
    let host =
        McpHost::from_shared_gateway(gateway, session_id, policy, "editor", Some(on_commit))?;
    serve_host_stdio(host)
}

fn serve_host_stdio(host: McpHost) -> Result<(), HostError> {
    eprintln!(
        "event=mcp_host_ready protocol=2025-11-25 tools={} mode={} transport=stdio",
        tools::catalog_with(host.policy_grants()).len(),
        host.owner_mode(),
    );
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|_| HostError::Runtime)?;
    runtime.block_on(async move {
        let (stdin, stdout) = rmcp::transport::stdio();
        let reader = AdmittedReader::new(stdin);
        let violation = Arc::new(Mutex::new(None));
        let observed = violation.clone();
        let reader = InspectingReader {
            inner: reader,
            observed,
        };
        let transport = rmcp::transport::async_rw::AsyncRwTransport::new_server(reader, stdout);
        match host.serve(transport).await {
            Ok(service) => {
                service.waiting().await.map_err(|_| HostError::Runtime)?;
            }
            Err(_)
                if violation
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .is_some() => {}
            Err(_) => return Err(HostError::Runtime),
        }
        if let Some(violation) = violation
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .take()
        {
            eprintln!("event=mcp_admission_refused reason={}", violation.as_str());
        }
        Ok(())
    })?;
    eprintln!("event=mcp_host_stop");
    Ok(())
}
