//! Platform-specific code. Everything that talks to the operating system directly
//! lives here behind a small, safe and tested API.

#[cfg(windows)]
#[allow(unsafe_code)]
pub mod windows;
