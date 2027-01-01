use std::{fmt, io};

#[derive(Debug)]
enum Rejection {
    AccessDenied,
    NotFound,
    RateLimited,
    RangeIgnored,
}

impl Rejection {
    fn message(&self) -> &'static str {
        match self {
            Self::AccessDenied => {
                "anonymous Hub access denied; choose a publicly accessible repository and file"
            }
            Self::NotFound => {
                "Hub resource not found; check the repository, revision, and file path"
            }
            Self::RateLimited => "Hub rate limit reached; try again later",
            Self::RangeIgnored => "server ignored the byte range; full download refused",
        }
    }
}

impl fmt::Display for Rejection {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.message())
    }
}

impl std::error::Error for Rejection {}

/// Called only for rejected final statuses: a metadata 200 is accepted.
pub(super) fn rejected_status(code: u16) -> io::Error {
    let rejection = match code {
        401 | 403 => Rejection::AccessDenied,
        404 => Rejection::NotFound,
        429 => Rejection::RateLimited,
        200 => Rejection::RangeIgnored,
        _ => return super::invalid("unexpected Hub response status"),
    };
    io::Error::new(io::ErrorKind::InvalidData, rejection)
}

/// A fixed user-facing message for a Hub inspection error. Never forwards the
/// error's text, even when passed an error from outside this client.
pub fn diagnostic(error: &io::Error) -> &'static str {
    if let Some(rejection) = error.get_ref().and_then(|e| e.downcast_ref::<Rejection>()) {
        return rejection.message();
    }
    match error.kind() {
        io::ErrorKind::TimedOut => "Hub inspection timed out",
        io::ErrorKind::InvalidData => "invalid Hub response or remote Safetensors file",
        _ => "Hub inspection failed",
    }
}
