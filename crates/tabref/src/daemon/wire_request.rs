use serde::{Deserialize, Serialize};

use super::caller_state::{CallerId, limit_caller};

/// One request line from the client to the daemon. `op` is `run`, `status`
/// or `stop`. A `run` carries the command line as typed (without the
/// program name), the client's working directory for relative paths, and
/// the endpoint the client resolved from `--cdp` or `TABREF_CDP`, the
/// command's path arguments as the client resolved them (see
/// `request_paths`), and the command's standard input for a command that
/// reads one. `build` names the client binary, so a daemon of another build
/// steps aside.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct WireRequest {
    pub(crate) op: String,
    pub(crate) build: String,
    #[serde(default)]
    pub(crate) argv: Vec<String>,
    #[serde(default)]
    pub(crate) cwd: String,
    #[serde(default)]
    pub(crate) cdp: Option<String>,
    #[serde(default)]
    pub(crate) paths: Option<Vec<String>>,
    #[serde(default)]
    pub(crate) stdin: Option<String>,
    #[serde(default)]
    pub(crate) caller: Option<String>,
}

impl WireRequest {
    pub(crate) fn caller_id(&self) -> Option<CallerId> {
        self.caller.clone().map(limit_caller).map(CallerId)
    }

    pub(crate) fn control(op: &str, build: String) -> Self {
        Self {
            op: op.to_owned(),
            build,
            argv: Vec::new(),
            cwd: String::new(),
            cdp: None,
            paths: None,
            stdin: None,
            caller: None,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::WireRequest;

    #[test]
    fn requests_from_old_clients_have_no_caller() -> Result<(), serde_json::Error> {
        let request: WireRequest =
            serde_json::from_str(r#"{"op":"run","build":"old","argv":["see"]}"#)?;
        assert_eq!(request.caller, None);
        Ok(())
    }

    #[test]
    fn daemon_bounds_raw_wire_caller_with_stable_fnv1a() -> Result<(), serde_json::Error> {
        let json = serde_json::json!({"op": "run", "build": "old", "caller": "é".repeat(65)});
        let request: WireRequest = serde_json::from_value(json)?;
        assert_eq!(
            request.caller_id().map(|id| id.0).as_deref(),
            Some("hash=889a44f6a4c80b01")
        );
        Ok(())
    }
}
