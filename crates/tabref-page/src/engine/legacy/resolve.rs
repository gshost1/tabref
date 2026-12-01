use tabref_core::contract::{Deadline, NodeId, TabId, Target};
use tabref_core::{AppError, ErrorCode};

use super::super::shared::refusals::target_kind;
use super::{LegacyEngine, id::element_id};
use crate::{ElementToken, LocateIntent, PageSession, locate, snapshot_page_within_budget};

pub(super) struct Resolved {
    pub(super) token: ElementToken,
    pub(super) page: PageSession,
    pub(super) id: NodeId,
    pub(super) subject: String,
    pub(super) known: Vec<String>,
}

impl LegacyEngine<'_> {
    pub(super) fn resolve(
        &mut self,
        tab: &TabId,
        target: Target,
        intent: LocateIntent,
        deadline: Deadline,
    ) -> Result<Resolved, AppError> {
        let (id, token, subject, known) = match target {
            Target::Id(id) => (
                id,
                self.element(tab, id, intent, deadline)?,
                "{subject}".to_owned(),
                self.known_tokens(tab),
            ),
            Target::Locate(locator) => {
                let page = self.attach(tab, deadline)?;
                let snapshot = snapshot_page_within_budget(self.connection, &page, deadline)?;
                let found = locate(&snapshot.tree, &locator, intent)?;
                let mut subject = found.name.map_or_else(
                    || found.role.clone(),
                    |name| format!("{} {}", found.role, quote_text(&name)),
                );
                if let Some(scope) = &locator.scope {
                    subject.push_str(&format!(
                        " {} {}",
                        locator.scope_kind.keyword(),
                        quote_text(scope)
                    ));
                }
                let known = snapshot
                    .preorder()
                    .into_iter()
                    .filter_map(|(node, _)| node.identity.retained_object.clone())
                    .collect();
                (
                    element_id(&found.token, "control"),
                    found.token,
                    subject,
                    known,
                )
            }
            _ => return Err(target_kind()),
        };
        let page = self.attach(&token.target_id, deadline)?;
        Ok(Resolved {
            token,
            page,
            id,
            subject,
            known,
        })
    }
}

pub(super) fn field_then_control<T>(
    mut find: impl FnMut(LocateIntent) -> Result<T, AppError>,
) -> Result<T, AppError> {
    match find(LocateIntent::Fill) {
        Err(error) if error.code == ErrorCode::ElementNotFound => find(LocateIntent::Click),
        result => result,
    }
}

fn quote_text(text: &str) -> String {
    format!("\"{}\"", crate::escape_line(text, true))
}
