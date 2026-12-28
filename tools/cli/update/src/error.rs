use std::fmt;

pub type Result<T> = std::result::Result<T, Error>;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
    NotFound(String),
    Invalid(String),
    Io(String),
    Unreachable(String),
    Server(String),
    Config(String),
}

impl Error {
    pub fn exit_code(&self) -> i32 {
        match self {
            Error::Invalid(_) | Error::Config(_) | Error::Io(_) => 2,
            Error::Unreachable(_) => 3,
            Error::NotFound(_) | Error::Server(_) => 4,
        }
    }
}

impl fmt::Display for Error {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Error::NotFound(m) => write!(f, "not found: {m}"),
            Error::Invalid(m)
            | Error::Io(m)
            | Error::Unreachable(m)
            | Error::Server(m)
            | Error::Config(m) => write!(f, "{m}"),
        }
    }
}

impl std::error::Error for Error {}
