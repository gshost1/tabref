use std::fmt;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RefError {
    Malformed,
    StaleRef,
    RefOtherTab,
}

impl fmt::Display for RefError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(match self {
            Self::Malformed => "ref_malformed",
            Self::StaleRef => "stale_ref",
            Self::RefOtherTab => "ref_other_tab",
        })
    }
}
