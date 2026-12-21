//! Wire envelope and allowlisted entity projection for the read-only MCP host.
//! The envelope is closed; `data` is null on failure and `error` is null on success.
use luxury_scene::{Entity, EntityView, Uuid};
use rmcp::model::{CallToolResult, JsonObject};
use serde::Serialize;
use serde_json::{Value, json};
use std::fmt;

pub(crate) const CONTRACT_VERSION: &str = "0";
/// The serialized `CallToolResult` (content mirror + structuredContent) must
/// leave this much room below the 1 MiB response budget for the JSON-RPC
/// wrapper (`jsonrpc`, `id`). The host measures the real serialized result
/// instead of estimating.
const RESPONSE_RESULT_BYTES: usize = 1_048_576 - 4_096;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ErrorCode {
    Validation,
    NotFound,
    WrongSession,
    CursorExpired,
    ResourceLimit,
    QueueFull,
    NoChange,
    RevisionConflict,
    RevisionExhausted,
    PlayActive,
    PermissionDenied,
    UndoNotAllowed,
    UndoExpired,
    IdempotencyConflict,
    IdempotencyCapacity,
    RequestInprogress,
    Cancelled,
    FileConflict,
    SaveDurabilityUnconfirmed,
    Unsupported,
    Internal,
}
impl ErrorCode {
    fn as_str(self) -> &'static str {
        match self {
            Self::Validation => "VALIDATION_ERROR",
            Self::NotFound => "NOT_FOUND",
            Self::WrongSession => "WRONG_SESSION",
            Self::CursorExpired => "CURSOR_EXPIRED",
            Self::ResourceLimit => "RESOURCE_LIMIT",
            Self::QueueFull => "QUEUE_FULL",
            Self::NoChange => "NO_CHANGE",
            Self::RevisionConflict => "REVISION_CONFLICT",
            Self::RevisionExhausted => "REVISION_EXHAUSTED",
            Self::PlayActive => "PLAY_ACTIVE",
            Self::PermissionDenied => "PERMISSION_DENIED",
            Self::UndoNotAllowed => "UNDO_NOT_ALLOWED",
            Self::UndoExpired => "UNDO_EXPIRED",
            Self::IdempotencyConflict => "IDEMPOTENCY_CONFLICT",
            Self::IdempotencyCapacity => "IDEMPOTENCY_CAPACITY",
            Self::RequestInprogress => "REQUEST_IN_PROGRESS",
            Self::Cancelled => "CANCELLED",
            Self::FileConflict => "FILE_CONFLICT",
            Self::SaveDurabilityUnconfirmed => "SAVE_DURABILITY_UNCONFIRMED",
            Self::Unsupported => "UNSUPPORTED",
            Self::Internal => "INTERNAL_ERROR",
        }
    }
}

#[derive(Debug)]
pub(crate) struct ToolError {
    code: ErrorCode,
    message: String,
    retryable: bool,
    current_revision: Option<u64>,
}
impl ToolError {
    pub(crate) fn new(code: ErrorCode, message: impl Into<String>) -> Self {
        let mut message = message.into();
        // Bounded, path-free diagnostics: messages are static or name a field.
        if message.chars().count() > 512 {
            message = message.chars().take(512).collect();
        }
        Self {
            code,
            message,
            retryable: matches!(
                code,
                ErrorCode::CursorExpired | ErrorCode::ResourceLimit | ErrorCode::QueueFull
            ),
            current_revision: None,
        }
    }
    pub(crate) fn with_revision(mut self, revision: u64) -> Self {
        self.current_revision = Some(revision);
        self
    }
    pub(crate) fn validation(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::Validation, message)
    }
    pub(crate) fn not_found(message: impl Into<String>) -> Self {
        Self::new(ErrorCode::NotFound, message)
    }
    pub(crate) fn wrong_session() -> Self {
        Self::new(
            ErrorCode::WrongSession,
            "session_id does not identify this host",
        )
    }
    pub(crate) fn cursor_expired() -> Self {
        Self::new(ErrorCode::CursorExpired, "cursor is unknown or expired")
    }
    pub(crate) fn internal() -> Self {
        Self::new(ErrorCode::Internal, "internal host error")
    }
    pub(crate) fn permission() -> Self {
        Self::new(
            ErrorCode::PermissionDenied,
            "host policy does not grant this effect",
        )
    }
    /// Maps a gateway rejection into the closed wire error set. The gateway
    /// only emits codes named in SPEC §4/§5; anything else is internal.
    pub(crate) fn gateway(error: luxury_scene::GatewayError, revision: u64) -> Self {
        use luxury_scene::GatewayError as G;
        let code = match error {
            G::Validation => ErrorCode::Validation,
            G::NotFound => ErrorCode::NotFound,
            G::NoChange => ErrorCode::NoChange,
            G::RevisionConflict => ErrorCode::RevisionConflict,
            G::RevisionExhausted => ErrorCode::RevisionExhausted,
            G::PlayActive => ErrorCode::PlayActive,
            G::Cancelled => ErrorCode::Cancelled,
            G::PermissionDenied => ErrorCode::PermissionDenied,
            G::UndoNotAllowed => ErrorCode::UndoNotAllowed,
            G::UndoExpired => ErrorCode::UndoExpired,
            G::IdempotencyConflict => ErrorCode::IdempotencyConflict,
            G::IdempotencyCapacity => ErrorCode::IdempotencyCapacity,
            G::RequestInprogress => ErrorCode::RequestInprogress,
            G::ResourceLimit => ErrorCode::ResourceLimit,
            G::FileConflict => ErrorCode::FileConflict,
            G::SaveDurabilityUnconfirmed => {
                return Self::new(
                    ErrorCode::SaveDurabilityUnconfirmed,
                    "scene is installed; directory flush failed; verify the live scene before a new save",
                );
            }
            G::Unsupported => ErrorCode::Unsupported,
            G::Io => ErrorCode::Internal,
        };
        let mapped = Self::new(code, format!("command rejected: {}", error.code()));
        // A conflict or a cancellation is where the current revision helps the
        // caller retry; all other fields stay path-free and bounded.
        if matches!(
            code,
            ErrorCode::RevisionConflict | ErrorCode::RevisionExhausted | ErrorCode::Cancelled
        ) {
            mapped.with_revision(revision)
        } else {
            mapped
        }
    }
}
impl fmt::Display for ToolError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}: {}", self.code.as_str(), self.message)
    }
}

#[derive(Serialize)]
struct ErrorBody<'a> {
    code: &'static str,
    message: &'a str,
    current_revision: Option<&'a str>,
    retryable: bool,
}

fn envelope(session_id: Uuid, ok: bool, data: Value, error: Option<ErrorBody<'_>>) -> Value {
    json!({
        "contract_version": CONTRACT_VERSION,
        "session_id": session_id,
        "ok": ok,
        "data": data,
        "error": error,
    })
}

fn result_bytes(result: &CallToolResult) -> Option<usize> {
    serde_json::to_vec(result).ok().map(|bytes| bytes.len())
}

/// Successful envelope with the content mirror. Oversized results become a
/// `RESOURCE_LIMIT` tool error instead of a silently truncated page.
pub(crate) fn success<T: Serialize>(session_id: Uuid, data: &T) -> CallToolResult {
    let data = match serde_json::to_value(data) {
        Ok(data) => data,
        Err(_) => return failure(session_id, &ToolError::internal()),
    };
    let value = envelope(session_id, true, data, None);
    let result = CallToolResult::structured(value);
    if result_bytes(&result).is_none_or(|bytes| bytes > RESPONSE_RESULT_BYTES) {
        return failure(
            session_id,
            &ToolError::new(ErrorCode::ResourceLimit, "response exceeds the host budget"),
        );
    }
    result
}

pub(crate) fn failure(session_id: Uuid, error: &ToolError) -> CallToolResult {
    let current = error.current_revision.map(|revision| revision.to_string());
    let body = ErrorBody {
        code: error.code.as_str(),
        message: &error.message,
        current_revision: current.as_deref(),
        retryable: error.retryable,
    };
    let value = envelope(session_id, false, Value::Null, Some(body));
    let result = CallToolResult::structured_error(value);
    if result_bytes(&result).is_none_or(|bytes| bytes > RESPONSE_RESULT_BYTES) {
        // Only possible if the static message itself is unexpectedly huge.
        return CallToolResult::structured_error(json!({
            "contract_version": CONTRACT_VERSION,
            "session_id": session_id,
            "ok": false,
            "data": null,
            "error": {
                "code": "INTERNAL_ERROR",
                "message": "internal host error",
                "current_revision": null,
                "retryable": false,
            },
        }));
    }
    result
}

/// Allowlisted authoring entity projection. Persistent IDs stay UUIDs; the
/// document `rotation` name is renamed to the wire `rotation_xyzw` field.
#[derive(Serialize)]
pub(crate) struct WireEntity {
    entity_id: Uuid,
    parent_id: Option<Uuid>,
    name: String,
    local_transform: WireTransform,
}
#[derive(Serialize)]
struct WireTransform {
    translation: [f32; 3],
    rotation_xyzw: [f32; 4],
    scale: [f32; 3],
}
impl From<EntityView<'_>> for WireEntity {
    fn from(view: EntityView<'_>) -> Self {
        Self {
            entity_id: view.entity_id,
            parent_id: view.parent_id,
            name: view.name.to_owned(),
            local_transform: WireTransform {
                translation: view.local_transform.translation,
                rotation_xyzw: view.local_transform.rotation,
                scale: view.local_transform.scale,
            },
        }
    }
}
impl From<&Entity> for WireEntity {
    fn from(entity: &Entity) -> Self {
        Self {
            entity_id: entity.id,
            parent_id: entity.parent,
            name: entity.name.clone(),
            local_transform: WireTransform {
                translation: entity.transform.translation,
                rotation_xyzw: entity.transform.rotation,
                scale: entity.transform.scale,
            },
        }
    }
}

pub(crate) fn parse_id(value: &str, field: &str) -> Result<Uuid, ToolError> {
    let bytes = value.as_bytes();
    let canonical = bytes.len() == 36
        && bytes.iter().enumerate().all(|(index, byte)| match index {
            8 | 13 | 18 | 23 => *byte == b'-',
            _ => byte.is_ascii_digit() || (b'a'..=b'f').contains(byte),
        });
    if !canonical {
        return Err(ToolError::validation(format!(
            "{field} must be a canonical lowercase UUID"
        )));
    }
    let id = Uuid::parse_str(value)
        .map_err(|_| ToolError::validation(format!("{field} must be a canonical UUID")))?;
    if id.is_nil() {
        return Err(ToolError::validation(format!("{field} must not be nil")));
    }
    Ok(id)
}

pub(crate) fn decode<T: serde::de::DeserializeOwned>(
    arguments: Option<JsonObject>,
) -> Result<T, ToolError> {
    let value = Value::Object(arguments.unwrap_or_default());
    serde_json::from_value(value).map_err(|_| {
        ToolError::validation("arguments must be a closed object with valid field types")
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn uuid_lexical_form_is_canonical_lowercase_and_not_nil() {
        assert!(parse_id("21f8b376-5494-4b7d-8721-03d193b4d59a", "id").is_ok());
        for bad in [
            "21F8B376-5494-4B7D-8721-03D193B4D59A",
            "21f8b37654944b7d872103d193b4d59a",
            "00000000-0000-0000-0000-000000000000",
            "",
            "urn:uuid:21f8b376-5494-4b7d-8721-03d193b4d59a",
        ] {
            assert!(parse_id(bad, "id").is_err(), "{bad}");
        }
    }

    #[test]
    fn oversized_result_becomes_bounded_resource_limit() {
        let id = Uuid::parse_str("21f8b376-5494-4b7d-8721-03d193b4d59a").unwrap();
        let small = success(id, &json!({"blob": "x".repeat(100_000)}));
        assert!(!small.is_error.unwrap_or(false));
        let big = success(id, &json!({"blob": "x".repeat(600_000)}));
        assert!(big.is_error.unwrap_or(false));
        let value = big.structured_content.unwrap();
        assert_eq!(value["error"]["code"], "RESOURCE_LIMIT");
    }

    #[test]
    fn envelope_marks_success_and_failure() {
        let id = Uuid::parse_str("21f8b376-5494-4b7d-8721-03d193b4d59a").unwrap();
        let ok = success(id, &json!({"revision": "0"}));
        assert!(!ok.is_error.unwrap_or(false));
        let value = ok.structured_content.unwrap();
        assert_eq!(value["ok"], true);
        assert_eq!(value["error"], Value::Null);
        assert_eq!(value["contract_version"], "0");

        let failed = failure(id, &ToolError::validation("bad input"));
        assert!(failed.is_error.unwrap_or(false));
        let value = failed.structured_content.unwrap();
        assert_eq!(value["ok"], false);
        assert_eq!(value["data"], Value::Null);
        assert_eq!(value["error"]["code"], "VALIDATION_ERROR");
    }
}
