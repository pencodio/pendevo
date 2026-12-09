//! Platform-specific code. Everything that talks to the operating system directly
//! lives here behind a small, safe and tested API.

#[cfg(windows)]
#[expect(
    unsafe_code,
    reason = "this module wraps the Windows API, which needs FFI calls"
)]
pub mod windows;
