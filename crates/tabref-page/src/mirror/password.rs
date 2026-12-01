use super::Node;

pub(crate) const HIDDEN_VALUE: &str = "••••••••";

pub(crate) fn password_type(value: &str) -> bool {
    value.trim().eq_ignore_ascii_case("password")
}

pub(crate) fn mask(value: &mut String) {
    if !value.is_empty() && value != HIDDEN_VALUE {
        *value = HIDDEN_VALUE.to_owned();
    }
}

pub(crate) fn password_role(role: &str) -> bool {
    role.eq_ignore_ascii_case("password")
}

impl Node {
    pub(crate) fn is_password(&self) -> bool {
        self.tag.as_deref() == Some("input")
            && self
                .attrs
                .get("type")
                .is_some_and(|kind| password_type(kind))
    }

    pub(crate) fn mask_password(&mut self) {
        if self.is_password()
            || self
                .attrs
                .get("role")
                .is_some_and(|role| password_role(role))
        {
            for value in self
                .properties
                .value
                .iter_mut()
                .chain(self.attrs.get_mut("value"))
            {
                mask(value);
            }
        }
    }
}
