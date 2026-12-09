//! Helpers the command line tests share.

use std::ffi::OsString;

use super::{Invocation, UsageError, parse};

/// Reads a command line written as one string, its words split at spaces.
///
/// * `line` - the arguments after the program name.
///
/// Returns what [`parse`] returns.
pub(super) fn read(line: &str) -> Result<Invocation, UsageError> {
    let arguments: Vec<String> = line.split_whitespace().map(str::to_owned).collect();
    parse(&arguments)
}

/// Returns words as the arguments a tool is given.
///
/// * `words` - the words.
pub(super) fn strings(words: &[&str]) -> Vec<OsString> {
    words.iter().map(OsString::from).collect()
}
