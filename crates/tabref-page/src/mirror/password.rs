use super::Node;
use crate::secret_value::{HIDDEN_VALUE, SecretFacts, shown_value};

pub(crate) fn password_role(role: &str) -> bool {
    role.eq_ignore_ascii_case("password")
}

impl Node {
    pub(crate) fn is_secret(&self) -> bool {
        self.properties.value.as_deref() == Some(HIDDEN_VALUE)
            || SecretFacts {
                input_type: (self.tag.as_deref() == Some("input"))
                    .then(|| self.attrs.get("type").map_or("text", String::as_str)),
                autocomplete: self.attrs.get("autocomplete").map(String::as_str),
                text_security: None,
            }
            .is_secret()
    }

    pub(crate) fn mask_password(&mut self) {
        if self.is_secret()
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
                *value = shown_value(true, value);
            }
        }
    }
}
