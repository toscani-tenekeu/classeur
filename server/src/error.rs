//! The errors a route answers with: `{ ok: false, message }` and a status.

use std::fmt;
use std::io;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ApiError {
    pub status: u16,
    pub message: String,
}

impl ApiError {
    pub fn new(status: u16, message: impl Into<String>) -> Self {
        ApiError {
            status,
            message: message.into(),
        }
    }
    /// A 400 with this message.
    pub fn bad(message: impl Into<String>) -> Self {
        ApiError::new(400, message)
    }
    pub fn server() -> Self {
        ApiError::new(500, "Something went wrong on the server.")
    }
    /// The work was cancelled (a job's Cancel button, or the browser stopped waiting).
    pub fn cancelled() -> Self {
        ApiError::new(499, "Cancelled.")
    }
    pub fn is_cancelled(&self) -> bool {
        self.status == 499
    }
}

impl fmt::Display for ApiError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.message)
    }
}

impl std::error::Error for ApiError {}

impl From<io::Error> for ApiError {
    fn from(e: io::Error) -> Self {
        ApiError::bad(explain(&e))
    }
}

impl From<rusqlite::Error> for ApiError {
    fn from(e: rusqlite::Error) -> Self {
        eprintln!("database: {e}");
        ApiError::server()
    }
}

pub type ApiResult<T> = Result<T, ApiError>;

/// A plain sentence for a system error.
pub fn explain(e: &io::Error) -> String {
    match e.raw_os_error() {
        Some(libc::ENOENT) => "It does not exist any more.".into(),
        Some(libc::EEXIST) => "Something with that name already exists.".into(),
        Some(libc::EACCES) | Some(libc::EPERM) => "Permission denied.".into(),
        Some(libc::ENOTEMPTY) => "The folder is not empty.".into(),
        Some(libc::ENOSPC) => "The disk is full.".into(),
        Some(libc::EROFS) => "This disk is mounted read-only.".into(),
        Some(libc::EISDIR) => "This is a folder.".into(),
        Some(libc::ENOTDIR) => "This is not a folder.".into(),
        Some(libc::EXDEV) => "It is on another disk.".into(),
        Some(libc::ENAMETOOLONG) => "The name is too long.".into(),
        Some(libc::EBUSY) => "It is in use.".into(),
        _ => {
            let text = e.to_string();
            // "Permission denied (os error 13)" reads better without the number.
            match text.find(" (os error") {
                Some(i) => format!("{}.", &text[..i]),
                None => text,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn explains_common_errors() {
        assert_eq!(explain(&io::Error::from_raw_os_error(libc::ENOENT)), "It does not exist any more.");
        assert_eq!(explain(&io::Error::from_raw_os_error(libc::EACCES)), "Permission denied.");
        assert_eq!(explain(&io::Error::from_raw_os_error(libc::ENOSPC)), "The disk is full.");
        assert_eq!(
            explain(&io::Error::from_raw_os_error(libc::ELOOP)),
            "Too many levels of symbolic links."
        );
    }
}
