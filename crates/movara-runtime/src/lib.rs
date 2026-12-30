//! Transport-independent project transactions, session inputs and safety studies.
pub mod package;
pub mod project;
pub mod protocol;
pub mod roads;
pub mod scenario;
pub mod study;
pub mod traffic;

#[derive(Debug)]
pub enum Error {
    Invalid(String),
    Internal(String),
    Conflict(String),
}

impl Error {
    fn invalid(reason: impl ToString) -> Self {
        Self::Invalid(reason.to_string())
    }
    fn internal(reason: impl ToString) -> Self {
        Self::Internal(reason.to_string())
    }
    fn conflict(reason: impl ToString) -> Self {
        Self::Conflict(reason.to_string())
    }
}
impl std::fmt::Display for Error {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Self::Invalid(s) | Self::Internal(s) | Self::Conflict(s) => f.write_str(s),
        }
    }
}
impl std::error::Error for Error {}
