use tabref_core::contract::{Action, Deadline, Refusal, Target};

use super::super::shared::refusals::{refusal, target_kind};
use super::LegacyEngine;
use super::resolve::{Resolved, ResolvedTarget, validate_request};
use crate::act::actionable::check_actionable;
use crate::{ActionNeed, FocusTarget, focus, focus_target, read_element};

#[allow(clippy::result_large_err)]
pub(super) fn validate_target(
    target: &Target,
    action: Option<&Action>,
    deadline: Deadline,
) -> Result<(), Refusal> {
    validate_request(action, deadline)?;
    let Some(action) = action else {
        return Ok(());
    };
    if match (target, action) {
        (
            Target::Page,
            Action::Press {
                in_target: false, ..
            }
            | Action::Scroll(_),
        )
        | (Target::Block(_), Action::Scroll(_))
        | (Target::Css(_), Action::Upload { .. }) => false,
        (Target::Page | Target::Block(_) | Target::Css(_), _)
        | (
            _,
            Action::Press {
                in_target: false, ..
            },
        ) => true,
        _ => false,
    } {
        return Err(refusal(target_kind()));
    }
    Ok(())
}

impl LegacyEngine<'_> {
    #[allow(clippy::result_large_err)]
    pub(super) fn action_preflight(
        &mut self,
        target: &ResolvedTarget,
        action: &Action,
        deadline: Deadline,
    ) -> Result<(bool, Option<FocusTarget>), Refusal> {
        let poll = !self.mirror_action;
        let ResolvedTarget::Element(target) = target else {
            return Ok((false, None));
        };
        let need = match action {
            Action::Click { .. } => ActionNeed::Click,
            Action::Fill { .. } | Action::Type { .. } | Action::Append { .. } => ActionNeed::Fill,
            Action::Select { .. } => ActionNeed::Select,
            Action::SetChecked(checked) => {
                if read_element(self.connection, &target.page, &target.token, deadline)
                    .map_err(refusal)?
                    .checked
                    == Some(*checked)
                {
                    return Ok((true, None));
                }
                ActionNeed::Check
            }
            Action::Hover => ActionNeed::Hover,
            Action::Focus | Action::Press { .. } => ActionNeed::Press,
            Action::Scroll(_) | Action::Upload { .. } => return Ok((false, None)),
        };
        match check_actionable(
            self.connection,
            &target.page,
            &target.token,
            need,
            (deadline, poll),
        ) {
            Ok(Some(blocked)) => return Err(refusal(blocked.error(&target.subject))),
            Ok(None) => {}
            Err(error) => return Err(refusal(error)),
        }
        if self.mirror_action
            && let Action::Select { option } = action
        {
            crate::act::select_option::resolve_option(
                self.connection,
                &target.page,
                &target.token,
                option,
                deadline,
            )
            .map_err(refusal)?;
        }
        if matches!(action, Action::Focus) {
            let chosen = focus_target(self.connection, &target.page, &target.token, deadline)
                .map_err(refusal)?;
            if chosen.token != target.token
                && let Some(blocked) = check_actionable(
                    self.connection,
                    &target.page,
                    &chosen.token,
                    ActionNeed::Press,
                    (deadline, poll),
                )
                .map_err(refusal)?
            {
                return Err(refusal(blocked.error(&target.subject)));
            }
            Ok((false, Some(chosen)))
        } else {
            Ok((false, None))
        }
    }

    #[allow(clippy::result_large_err)]
    pub(super) fn focus_for_press(
        &mut self,
        target: &Resolved,
        deadline: Deadline,
    ) -> Result<(), Refusal> {
        focus(
            self.connection,
            &target.page,
            &FocusTarget {
                token: target.token.clone(),
                in_page: false,
            },
            deadline,
        )
        .map_err(refusal)
    }
}
