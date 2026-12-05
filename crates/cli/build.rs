//! Puts the app icon and the Windows version info (company, product, version) into
//! pendevo-cli.exe, so the Properties → Details tab and antivirus scanners see who made it
//! (spec: Release checklist). The version comes from the workspace version in Cargo.toml.

/// Compiles the version resource and links it into the executable.
///
/// @return Ok when the resource was built, or the error from the resource compiler.
fn main() -> std::io::Result<()> {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return Ok(());
    }

    println!("cargo:rerun-if-changed=../app/assets/pendevo.ico");
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("../app/assets/pendevo.ico")
        .set("CompanyName", "PenCodio")
        .set("ProductName", "PenDevo")
        .set("FileDescription", "PenDevo command")
        .set("InternalName", "pendevo-cli")
        .set("OriginalFilename", "pendevo-cli.exe")
        .set("LegalCopyright", "Copyright (c) PenCodio");
    resource.compile()
}
