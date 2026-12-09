//! pendevo-cli.exe, the `pendevo` command (roadmap milestone 22): a console program that
//! reads its command line, talks to the running PenDevo and prints the outcome, or runs a
//! command in a project's environment (`exec`).

#![forbid(unsafe_code)]

/// Runs the command with this process's arguments and ends with its exit code.
fn main() {
    // Security review L5: DLLs load only from System32, before anything else can load one.
    #[cfg(windows)]
    if let Err(error) = pendevo_core::platform::windows::limit_dll_search() {
        eprintln!("pendevo cannot limit where DLLs load from: {error}");
    }
    let arguments: Vec<String> = std::env::args_os()
        .skip(1)
        .map(|argument| argument.to_string_lossy().into_owned())
        .collect();
    let setup = pendevo_cli::Setup::from_system();
    let code = pendevo_cli::run(
        &arguments,
        &setup,
        &mut std::io::stdout().lock(),
        &mut std::io::stderr().lock(),
    );
    // Windows exit codes are 32 bits; the command passes on `exec`'s exit code unchanged.
    std::process::exit(code.cast_signed());
}
