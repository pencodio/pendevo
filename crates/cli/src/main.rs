//! pendevo-cli.exe, the `pendevo` command (roadmap milestone 22): a console program that
//! reads its command line, talks to the running PenDevo and prints the outcome.

#![forbid(unsafe_code)]

use std::process::ExitCode;

fn main() -> ExitCode {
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
    ExitCode::from(code)
}
