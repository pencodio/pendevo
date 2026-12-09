//! Puts the app icon and the Windows version info (company, product, version) into
//! pendevo-cli.exe, so the Properties → Details tab and antivirus scanners see who made it
//! (spec: Release checklist). The version comes from the workspace version in Cargo.toml. The
//! manifest makes it long-path aware, as pendevo.exe (roadmap 42.12).

/// Compiles the version resource and links it into the executable.
///
/// @return Ok when the resource was built, or the error from the resource compiler.
fn main() -> std::io::Result<()> {
    let target_os = std::env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if target_os != "windows" {
        return Ok(());
    }

    println!("cargo:rerun-if-changed=../app/assets/pendevo.ico");
    println!("cargo:rerun-if-changed=../app/assets/pendevo.manifest");
    // Security review L5: the DLLs this exe imports load only from System32
    // (LOAD_LIBRARY_SEARCH_SYSTEM32), never from its own folder or the current one.
    if std::env::var("CARGO_CFG_TARGET_ENV").unwrap_or_default() == "msvc" {
        println!("cargo:rustc-link-arg-bins=/DEPENDENTLOADFLAG:0x800");
    }
    let mut resource = winresource::WindowsResource::new();
    resource
        .set_icon("../app/assets/pendevo.ico")
        // Long paths (roadmap 42.12), the same manifest as pendevo.exe.
        .set_manifest_file("../app/assets/pendevo.manifest")
        .set("CompanyName", "PenCodio")
        .set("ProductName", "PenDevo")
        .set("FileDescription", "PenDevo command")
        .set("InternalName", "pendevo-cli")
        .set("OriginalFilename", "pendevo-cli.exe")
        .set("LegalCopyright", "Copyright (c) PenCodio");
    resource.compile()
}
