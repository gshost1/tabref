use std::collections::{HashMap, hash_map::RandomState};
use std::hash::BuildHasher;

use serde_json::{Value, json};
use tabref_cdp::{CdpConnection, PageSession, is_protocol_error, list_frames};
use tabref_core::contract::HIDDEN_VALUE;
use tabref_core::{AppError, Deadline};

use super::OBSERVER_SOURCE;

pub(crate) const OBSERVER: &str = "globalThis[Symbol.for('tabref.mirror.v1')]";
pub(super) const AUTO_ATTACH: &str = "Target.setAutoAttach";

pub(super) struct Injection {
    pub(super) binding: String,
    pub(super) world: String,
    source: String,
    invalidation: String,
    pub(super) scripts: HashMap<String, Vec<String>>,
}

impl Injection {
    pub(super) fn new() -> Self {
        let token = format!(
            "{:016x}{:016x}",
            RandomState::new().hash_one(0),
            RandomState::new().hash_one(1)
        );
        let binding = format!("__tabref_{token}");
        let invalidation = json!(format!("{binding}:changed")).to_string();
        Self {
            source: crate::secret_value::with_secret_observer(
                &OBSERVER_SOURCE
                    .replace(
                        "__TABREF_OBSERVER_SNAPSHOT__",
                        include_str!("observer_snapshot.js"),
                    )
                    .replace("__TABREF_INVALIDATION__", &invalidation)
                    .replace("__TABREF_BINDING_NAME__", &json!(binding).to_string())
                    .replace("__TABREF_HIDDEN_VALUE__", &json!(HIDDEN_VALUE).to_string()),
            ),
            invalidation: include_str!("observer_invalidation.js")
                .replace("__TABREF_INVALIDATION__", &invalidation),
            world: format!("tabref-mirror-{token}"),
            binding,
            scripts: HashMap::new(),
        }
    }

    pub(super) fn configure(
        &mut self,
        conn: &mut CdpConnection,
        session: &str,
        deadline: Deadline,
    ) -> Result<(), AppError> {
        conn.call_all(
            &[
                ("Page.enable", json!({})),
                ("Runtime.enable", json!({})),
                (
                    "Runtime.addBinding",
                    json!({ "name": self.binding, "executionContextName": self.world }),
                ),
            ],
            Some(session),
            deadline,
        )?;
        let script = conn.call(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": self.source, "worldName": self.world, "runImmediately": true }),
            Some(session),
            deadline,
        )?;
        let identifier = script["identifier"]
            .as_str()
            .ok_or_else(|| AppError::internal("Mirror document script has no identifier"))?;
        self.scripts
            .insert(session.to_owned(), vec![identifier.to_owned()]);
        let script = conn.call(
            "Page.addScriptToEvaluateOnNewDocument",
            json!({ "source": self.invalidation, "runImmediately": true }),
            Some(session),
            deadline,
        )?;
        let identifier = script["identifier"]
            .as_str()
            .ok_or_else(|| AppError::internal("Mirror invalidation script has no identifier"))?;
        self.scripts
            .entry(session.to_owned())
            .or_default()
            .push(identifier.to_owned());
        conn.call(
            AUTO_ATTACH,
            json!({
                "autoAttach": true, "waitForDebuggerOnStart": true, "flatten": true,
                "filter": [{ "type": "iframe", "exclude": false }, { "exclude": true }]
            }),
            Some(session),
            deadline,
        )?;
        Ok(())
    }

    pub(super) fn ensure_existing(
        &self,
        conn: &mut CdpConnection,
        session: &PageSession,
        deadline: Deadline,
    ) -> Result<(), AppError> {
        let frames = list_frames(conn, session, deadline)?;
        for (index, frame) in frames.into_iter().enumerate() {
            let session = Some(session.session_id.as_str());
            let world = match conn.call(
                "Page.createIsolatedWorld",
                json!({ "frameId": frame.frame_id, "worldName": self.world }),
                session,
                deadline,
            ) {
                Ok(world) => world,
                Err(error) if index != 0 && is_protocol_error(&error) => continue,
                Err(error) => return Err(error),
            };
            let context = world["executionContextId"]
                .as_u64()
                .ok_or_else(|| AppError::internal("Mirror world has no context ID"))?;
            let expression = format!("{OBSERVER} || {}", self.source);
            let result = conn.call(
                "Runtime.evaluate",
                json!({ "expression": expression, "contextId": context }),
                session,
                deadline,
            );
            match result {
                Ok(reply) => check_evaluation(&reply)?,
                Err(error) if index != 0 && is_protocol_error(&error) => {}
                Err(error) => return Err(error),
            }
        }
        Ok(())
    }
}

pub(super) fn check_evaluation(reply: &Value) -> Result<(), AppError> {
    if let Some(exception) = reply.get("exceptionDetails") {
        let detail = exception
            .pointer("/exception/description")
            .and_then(Value::as_str)
            .unwrap_or("JavaScript exception");
        return Err(AppError::internal("Mirror evaluation failed").with_platform_detail(detail));
    }
    Ok(())
}
