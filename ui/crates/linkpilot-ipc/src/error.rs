//! Error types for the LinkPilot JSONL IPC protocol.

use std::fmt;
use std::time::Duration;

/// Structured error object returned by the Go backend.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct RpcError {
    pub code: i32,
    #[serde(default)]
    pub message: String,
    #[serde(default)]
    pub data: Option<serde_json::Value>,
}

impl RpcError {
    /// The `data.kind` discriminator the backend includes in every error.
    pub fn kind(&self) -> &str {
        self.data
            .as_ref()
            .and_then(|data| data.get("kind"))
            .and_then(|kind| kind.as_str())
            .unwrap_or("")
    }
}

impl fmt::Display for RpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let kind = self.kind();
        if kind.is_empty() {
            write!(f, "RPC error {}: {}", self.code, self.message)
        } else {
            write!(f, "RPC error {} ({}): {}", self.code, kind, self.message)
        }
    }
}

/// Everything that can go wrong while talking to the headless backend.
#[derive(Debug, Clone)]
pub enum IpcError {
    /// The backend executable could not be located or spawned.
    BackendNotFound { searched: Vec<String> },
    /// Process / pipe I/O failed.
    Io(String),
    /// A reply could not be decoded or violated the protocol.
    Protocol(String),
    /// The backend answered with a JSON-RPC error object.
    Rpc(RpcError),
    /// The request exceeded its deadline. `$/cancel` was sent.
    Timeout { method: String, timeout_ms: u64 },
    /// The backend process exited (or the connection was closed) before replying.
    BackendExited {
        code: Option<i32>,
        stderr_tail: String,
    },
    /// The client was shut down.
    Closed,
    /// The request was rejected by client-side input validation.
    Validation(String),
}

impl IpcError {
    /// The RPC error code, if the backend answered with one.
    pub fn code(&self) -> Option<i32> {
        match self {
            IpcError::Rpc(error) => Some(error.code),
            _ => None,
        }
    }

    /// The backend `data.kind`, if any.
    pub fn kind(&self) -> Option<&str> {
        match self {
            IpcError::Rpc(error) if !error.kind().is_empty() => Some(error.kind()),
            _ => None,
        }
    }

    /// True when the backend reported that the LinkPilotCore service is unavailable.
    pub fn is_engine_unavailable(&self) -> bool {
        matches!(self, IpcError::Rpc(error) if error.code == -32010)
    }

    /// True when the backend could not be contacted at all.
    pub fn is_connection_lost(&self) -> bool {
        matches!(
            self,
            IpcError::BackendExited { .. } | IpcError::Closed | IpcError::Io(_)
        )
    }

    pub fn is_timeout(&self) -> bool {
        matches!(self, IpcError::Timeout { .. })
    }

    /// A short localized kind label for UI badges (English keys, translated by UI).
    pub fn kind_label(&self) -> String {
        match self {
            IpcError::BackendNotFound { .. } => "backend_not_found".into(),
            IpcError::Io(_) => "io_error".into(),
            IpcError::Protocol(_) => "protocol_error".into(),
            IpcError::Rpc(error) => {
                let kind = error.kind();
                if kind.is_empty() {
                    format!("rpc_{}", error.code)
                } else {
                    kind.to_string()
                }
            }
            IpcError::Timeout { .. } => "timeout".into(),
            IpcError::BackendExited { .. } => "backend_exited".into(),
            IpcError::Closed => "closed".into(),
            IpcError::Validation(_) => "validation_error".into(),
        }
    }
}

impl fmt::Display for IpcError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            IpcError::BackendNotFound { searched } => write!(
                f,
                "linkpilot-backend executable not found (searched: {})",
                searched.join(", ")
            ),
            IpcError::Io(message) => write!(f, "backend I/O error: {message}"),
            IpcError::Protocol(message) => write!(f, "protocol error: {message}"),
            IpcError::Rpc(error) => write!(f, "{error}"),
            IpcError::Timeout { method, timeout_ms } => {
                write!(f, "`{method}` timed out after {timeout_ms} ms")
            }
            IpcError::BackendExited { code, stderr_tail } => {
                write!(f, "backend exited (code {code:?})")?;
                if !stderr_tail.is_empty() {
                    write!(f, ": {stderr_tail}")?;
                }
                Ok(())
            }
            IpcError::Closed => write!(f, "backend client is closed"),
            IpcError::Validation(message) => write!(f, "invalid input: {message}"),
        }
    }
}

impl std::error::Error for IpcError {}

/// Builds a timeout error while keeping milliseconds in the message.
pub(crate) fn timeout_error(method: &str, timeout: Duration) -> IpcError {
    IpcError::Timeout {
        method: method.to_string(),
        timeout_ms: timeout.as_millis() as u64,
    }
}
