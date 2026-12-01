use serde::{Deserialize, Serialize};

/// Why the chosen input took the files.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FileInputVia {
    #[serde(rename = "target")]
    Itself,
    Label,
    Nearest,
    #[serde(rename = "only")]
    OnlyOnPage,
}

impl FileInputVia {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Itself => "target",
            Self::Label => "label",
            Self::Nearest => "nearest",
            Self::OnlyOnPage => "only",
        }
    }

    pub fn describe(self) -> &'static str {
        match self {
            Self::Itself => "the target itself",
            Self::Label => "the input its label controls",
            Self::Nearest => "the nearest file input",
            Self::OnlyOnPage => "the only file input on the page",
        }
    }
}
