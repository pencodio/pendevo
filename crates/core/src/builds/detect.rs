//! Recognising a folder that has no manifest (design updates F): run the program and ask for
//! its version (a), else read its version resource (b), else guess from the folder name (c).
//! A missing Visual C++ runtime is named from the DLLs the program imports.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

use crate::builds::manifest::{Arch, VersionSource};
use crate::builds::names::{composer_version_from_phar, guess_from_folder_name};
use crate::builds::output::{RunInfo, parse, parse_node_arch};
use crate::builds::pe::read_pe;
use crate::builds::vcruntime::{VcRuntime, missing_runtime, runtime_of_dll, runtime_of_toolset};
use crate::builds::{main_file, main_file_name};
use crate::catalog::ComponentKind;

/// Exit code Windows uses when a program cannot load a DLL it needs.
pub const STATUS_DLL_NOT_FOUND: u32 = 0xC000_0135;

/// Whether a build can be used.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Health {
    /// Recognised and runs.
    Ready,
    /// The program does not start because a Visual C++ runtime is missing.
    CantRun {
        /// The missing DLL, such as "msvcr110.dll"; empty when Windows did not say.
        dll: String,
        runtime: VcRuntime,
        arch: Arch,
    },
    /// The main file is missing, or the folder holds something PenDevo does not run.
    NotRecognised { reason: String },
    /// The main file is there, but no way found the version.
    VersionUnknown,
    /// The folder has a manifest but its main file is gone.
    MainFileMissing,
}

/// What a detection found.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Detection {
    pub version: Option<String>,
    pub build: Option<String>,
    pub toolset: Option<String>,
    pub arch: Option<Arch>,
    pub version_source: Option<VersionSource>,
    pub health: Health,
}

impl Detection {
    /// A detection that found nothing, with the reason.
    fn not_recognised(reason: String) -> Detection {
        Detection {
            version: None,
            build: None,
            toolset: None,
            arch: None,
            version_source: None,
            health: Health::NotRecognised { reason },
        }
    }
}

/// What a version command printed and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RunOutput {
    /// `None` when it did not end in time and was stopped.
    pub exit_code: Option<u32>,
    /// stdout and stderr together.
    pub text: String,
}

/// Runs a program with arguments and returns what it printed; `None` when it could not be
/// started. The real one runs hidden in a job with a 5-second limit.
pub type Runner<'a> = &'a dyn Fn(&Path, &[String]) -> Option<RunOutput>;

/// Tells whether a DLL is installed in Windows for a processor.
pub type DllCheck<'a> = &'a dyn Fn(&str, Arch) -> bool;

/// Recognises folders. The scan takes one, so tests can use a fake.
pub trait Detector {
    /// Finds what a folder holds.
    ///
    /// * `kind` - the component, from the `bin` subfolder.
    /// * `folder` - the build folder.
    /// * `php` - `php.exe` of a recognised PHP build, to ask Composer its version.
    fn detect(&self, kind: ComponentKind, folder: &Path, php: Option<&Path>) -> Detection;
}

/// The files whose version resource tells a component's version (way b).
///
/// * `kind` - the component.
fn version_files(kind: ComponentKind) -> &'static [&'static str] {
    match kind {
        ComponentKind::Php => &[
            "php8.dll",
            "php8ts.dll",
            "php7.dll",
            "php7ts.dll",
            "php5.dll",
            "php5ts.dll",
        ],
        ComponentKind::Apache => &["bin\\httpd.exe", "bin\\libhttpd.dll"],
        ComponentKind::Node => &["node.exe"],
        ComponentKind::Nginx => &["nginx.exe"],
        ComponentKind::Mysql => &["bin\\mysqld.exe"],
        ComponentKind::Mariadb => &["bin\\mariadbd.exe"],
        ComponentKind::Redis => &["redis-server.exe"],
        ComponentKind::Postgresql => &["bin\\postgres.exe"],
        ComponentKind::Mongodb => &["bin\\mongod.exe"],
        ComponentKind::Mongosh => &["bin\\mongosh.exe"],
        ComponentKind::Bun => &["bun.exe"],
        ComponentKind::Mailpit => &["mailpit.exe"],
        ComponentKind::Cloudflared => &["cloudflared.exe"],
        ComponentKind::Meilisearch => &["meilisearch.exe"],
        // mongodump.exe has no version resource. The one of git.exe has four numbers
        // ("2.56.1.1"), which do not say the Git for Windows release the way the catalog does.
        ComponentKind::Git
        | ComponentKind::Composer
        | ComponentKind::CaBundle
        | ComponentKind::Adminer
        | ComponentKind::MongodbTools => &[],
    }
}

/// Collects the DLLs the main program imports, and those imported by the DLLs next to it
/// that it loads (php-cgi.exe loads php8.dll, which needs vcruntime140.dll).
///
/// * `folder` - the folder of the main program.
/// * `imports` - what the main program imports.
fn imports_one_level_down(folder: &Path, imports: &[String]) -> Vec<String> {
    let mut all = imports.to_vec();
    for dll in imports {
        let local = folder.join(dll);
        if local.is_file()
            && let Some(facts) = read_pe(&local)
        {
            for name in facts.imports {
                if !all.contains(&name) {
                    all.push(name);
                }
            }
        }
    }
    all
}

/// Finds a DLL that comes with the build but is gone from its folder, such as php7.dll
/// missing from a half-copied PHP. Windows DLLs and Visual C++ runtime DLLs do not count:
/// those mean a runtime is missing, not a file of the build.
///
/// * `program_folder` - the folder of the program that failed to start.
/// * `imports` - the DLLs that program imports.
/// * `arch` - the program's processor, to look in the right Windows folder.
/// * `dll_installed` - tells whether Windows has a DLL.
///
/// Returns the missing DLL, if any.
fn missing_build_dll(
    program_folder: &Path,
    imports: &[String],
    arch: Arch,
    dll_installed: DllCheck,
) -> Option<String> {
    for dll in imports {
        let lower = dll.to_ascii_lowercase();
        if lower.starts_with("api-ms-") || lower.starts_with("ext-ms-") {
            continue;
        }
        if runtime_of_dll(dll).is_some() {
            continue;
        }
        if program_folder.join(dll).is_file() || dll_installed(dll, arch) {
            continue;
        }
        return Some(dll.clone());
    }
    None
}

/// Returns the program and arguments that print a component's version (way a), or `None`
/// when the component has no such command or it needs a PHP that is not there.
///
/// * `kind` - the component.
/// * `folder` - the build folder.
/// * `php` - a PHP to run Composer with.
fn version_command(
    kind: ComponentKind,
    folder: &Path,
    php: Option<&Path>,
) -> Option<(PathBuf, Vec<String>)> {
    let arguments = |list: &[&str]| -> Vec<String> {
        let mut owned = Vec::new();
        for item in list {
            owned.push((*item).to_owned());
        }
        owned
    };
    match kind {
        ComponentKind::Php => {
            let cli = folder.join("php.exe");
            let program = if cli.is_file() {
                cli
            } else {
                folder.join("php-cgi.exe")
            };
            Some((program, arguments(&["-n", "-v"])))
        }
        ComponentKind::Apache => Some((folder.join(main_file(kind)), arguments(&["-v"]))),
        ComponentKind::Nginx => Some((folder.join(main_file(kind)), arguments(&["-v"]))),
        ComponentKind::Mysql | ComponentKind::Mariadb => {
            Some((folder.join(main_file(kind)), arguments(&["--version"])))
        }
        ComponentKind::Redis
        | ComponentKind::Postgresql
        | ComponentKind::Mongodb
        | ComponentKind::Mongosh
        | ComponentKind::MongodbTools => {
            Some((folder.join(main_file(kind)), arguments(&["--version"])))
        }
        ComponentKind::Node => Some((folder.join(main_file(kind)), arguments(&["-v"]))),
        ComponentKind::Bun => Some((folder.join(main_file(kind)), arguments(&["--version"]))),
        ComponentKind::Mailpit => Some((folder.join(main_file(kind)), arguments(&["version"]))),
        ComponentKind::Cloudflared | ComponentKind::Git | ComponentKind::Meilisearch => {
            Some((folder.join(main_file(kind)), arguments(&["--version"])))
        }
        ComponentKind::Composer => {
            let php = php?;
            let phar = folder.join(main_file(kind));
            Some((
                php.to_path_buf(),
                vec![
                    "-n".to_owned(),
                    phar.to_string_lossy().into_owned(),
                    "--version".to_owned(),
                    "--no-ansi".to_owned(),
                ],
            ))
        }
        ComponentKind::CaBundle | ComponentKind::Adminer => None,
    }
}

/// Recognises a folder with the given ways to run programs and check DLLs.
///
/// * `kind` - the component.
/// * `folder` - the build folder.
/// * `php` - a PHP to run Composer with.
/// * `run` - runs a version command.
/// * `dll_installed` - tells whether Windows has a DLL.
///
/// Returns what was found.
pub fn detect_with(
    kind: ComponentKind,
    folder: &Path,
    php: Option<&Path>,
    run: Runner,
    dll_installed: DllCheck,
) -> Detection {
    let main = folder.join(main_file(kind));
    if !main.is_file() {
        return Detection::not_recognised(format!("no {} inside", main_file_name(kind)));
    }
    let name = folder
        .file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default();
    let guess = guess_from_folder_name(kind, &name);

    let main_facts = read_pe(&main);
    let pe_arch = main_facts.as_ref().and_then(|facts| facts.arch);
    let mut cant_run: Option<(String, VcRuntime)> = None;
    let mut missing_file: Option<String> = None;
    if let Some(facts) = &main_facts {
        let imports = imports_one_level_down(folder, &facts.imports);
        let arch = pe_arch.unwrap_or(Arch::X64);
        cant_run = missing_runtime(folder, &imports, arch, dll_installed);
    }

    let mut detection = Detection {
        version: None,
        build: None,
        toolset: None,
        arch: pe_arch,
        version_source: None,
        health: Health::Ready,
    };

    // a. Run the program, unless a runtime is known to be missing.
    if cant_run.is_none()
        && let Some((program, arguments)) = version_command(kind, folder, php)
        && let Some(output) = run(&program, &arguments)
    {
        if output.exit_code == Some(STATUS_DLL_NOT_FOUND) {
            let program_folder = program.parent().unwrap_or(folder);
            let arch = pe_arch.unwrap_or(Arch::X64);
            if let Some(facts) = read_pe(&program) {
                missing_file =
                    missing_build_dll(program_folder, &facts.imports, arch, dll_installed);
            }
            let runtime = guess
                .as_ref()
                .and_then(|guess| guess.toolset.as_deref())
                .and_then(runtime_of_toolset)
                .unwrap_or(VcRuntime::Vc2015To2022);
            cant_run = Some((String::new(), runtime));
        } else if let Some(info) = parse(kind, &output.text) {
            apply_run_info(&mut detection, info);
            if kind == ComponentKind::Node
                && let Some(arch_output) =
                    run(&program, &["-p".to_owned(), "process.arch".to_owned()])
                && let Some(arch) = parse_node_arch(&arch_output.text)
                && detection.arch.is_none()
            {
                detection.arch = Some(arch);
            }
        }
    }

    // b. Read the version resource.
    if detection.version.is_none() {
        for file in version_files(kind) {
            if let Some(facts) = read_pe(&folder.join(file))
                && let Some(version) = facts.version
            {
                detection.version = Some(version);
                detection.version_source = Some(VersionSource::Pe);
                break;
            }
        }
    }
    if detection.version.is_none()
        && kind == ComponentKind::Composer
        && let Ok(bytes) = std::fs::read(&main)
        && let Some(version) = composer_version_from_phar(&bytes)
    {
        detection.version = Some(version);
        detection.version_source = Some(VersionSource::Pe);
    }

    // c. Guess from the folder name; the build details also fill gaps left by a and b.
    if let Some(guess) = &guess {
        if detection.version.is_none() {
            detection.version = Some(guess.version.clone());
            detection.version_source = Some(VersionSource::Name);
        }
        if detection.build.is_none() {
            detection.build = guess.build.clone();
        }
        if detection.toolset.is_none() {
            detection.toolset = guess.toolset.clone();
        }
        if detection.arch.is_none() {
            detection.arch = guess.arch;
        }
    }

    if let Some(dll) = missing_file {
        detection.health = Health::NotRecognised {
            reason: format!("{dll} is missing from the folder"),
        };
    } else if let Some((dll, runtime)) = cant_run {
        detection.health = Health::CantRun {
            dll,
            runtime,
            arch: detection.arch.unwrap_or(Arch::X64),
        };
    } else if matches!(detection.health, Health::Ready) && detection.version.is_none() {
        detection.health = Health::VersionUnknown;
    }
    detection
}

/// Copies what a version command said into a detection. The processor from the PE header
/// wins over the printed one, because it is what Windows loads.
fn apply_run_info(detection: &mut Detection, info: RunInfo) {
    detection.version = Some(info.version);
    detection.version_source = Some(VersionSource::Run);
    detection.build = info.build;
    detection.toolset = info.toolset;
    if detection.arch.is_none() {
        detection.arch = info.arch;
    }
    if let Some(reason) = info.unsupported {
        detection.health = Health::NotRecognised { reason };
    }
}

/// The detector the app uses: runs programs hidden, in a job, for at most 5 seconds.
#[cfg(windows)]
#[derive(Debug, Clone)]
pub struct SystemDetector {
    /// An empty folder to run programs in (`<data>\run\detect`).
    pub work_dir: PathBuf,
}

#[cfg(windows)]
impl Detector for SystemDetector {
    fn detect(&self, kind: ComponentKind, folder: &Path, php: Option<&Path>) -> Detection {
        let work_dir = self.work_dir.clone();
        let run = move |program: &Path, arguments: &[String]| -> Option<RunOutput> {
            run_version_command(program, arguments, &work_dir)
        };
        detect_with(
            kind,
            folder,
            php,
            &run,
            &crate::builds::vcruntime::dll_in_windows,
        )
    }
}

/// How long a version command may take.
#[cfg(windows)]
const RUN_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

/// Runs a version command hidden, in a job, in an empty work folder, and reads stdout and
/// stderr. A command that does not end within 5 seconds is stopped.
///
/// * `program` - the program.
/// * `arguments` - its arguments.
/// * `work_dir` - the empty folder to run in.
///
/// Returns what it printed, or `None` when it could not be started.
#[cfg(windows)]
pub fn run_version_command(
    program: &Path,
    arguments: &[String],
    work_dir: &Path,
) -> Option<RunOutput> {
    use std::ffi::OsString;

    use crate::platform::windows::{CommandLine, Job, SpawnRequest, Window, spawn};

    std::fs::create_dir_all(work_dir).ok()?;
    static NEXT_LOG: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let number = NEXT_LOG.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
    let log = work_dir.join(format!("version-{}-{number}.log", std::process::id()));
    let job = Job::new().ok()?;
    let mut argument_list = Vec::new();
    for argument in arguments {
        argument_list.push(OsString::from(argument));
    }
    let request = SpawnRequest {
        program: program.to_path_buf(),
        command_line: CommandLine::Arguments(argument_list),
        working_dir: work_dir.to_path_buf(),
        environment: program_environment(program),
        output_log: Some(log.clone()),
        job: &job,
        window: Window::Hidden,
    };
    let child = spawn(&request).ok()?;
    let exit_code = match child.wait(Some(RUN_TIMEOUT)) {
        Ok(Some(code)) => Some(code),
        _ => {
            let _ = job.terminate(1);
            None
        }
    };
    drop(child);
    drop(job);
    let bytes = std::fs::read(&log).unwrap_or_default();
    let _ = std::fs::remove_file(&log);
    Some(RunOutput {
        exit_code,
        text: String::from_utf8_lossy(&bytes).into_owned(),
    })
}

/// The environment for a version command or an install check: Windows' own folders, and
/// the program's folder first on `PATH` so it loads its own DLLs.
///
/// * `program` - the program that will run.
#[cfg(windows)]
pub fn program_environment(program: &Path) -> Vec<(std::ffi::OsString, std::ffi::OsString)> {
    use std::ffi::OsString;

    let mut environment = Vec::new();
    for name in ["SystemRoot", "SystemDrive", "WINDIR", "TEMP", "TMP"] {
        if let Some(value) = std::env::var_os(name) {
            environment.push((OsString::from(name), value));
        }
    }
    let mut path = OsString::new();
    if let Some(folder) = program.parent() {
        path.push(folder.as_os_str());
        path.push(";");
    }
    if let Some(system_root) = std::env::var_os("SystemRoot") {
        let system_root = PathBuf::from(system_root);
        path.push(system_root.join("System32").as_os_str());
        path.push(";");
        path.push(system_root.as_os_str());
    }
    environment.push((OsString::from("PATH"), path));
    environment
}

#[cfg(test)]
mod tests {
    use super::*;

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir()
            .join(format!("pendevo-detect-{}", std::process::id()))
            .join(name);
        std::fs::create_dir_all(&folder).unwrap();
        folder
    }

    fn no_dll(_dll: &str, _arch: Arch) -> bool {
        true
    }

    #[test]
    fn a_folder_without_the_main_program_is_not_recognised() {
        let xampp = folder("xampp");
        let never = |_: &Path, _: &[String]| -> Option<RunOutput> { None };
        let found = detect_with(ComponentKind::Php, &xampp, None, &never, &no_dll);
        assert_eq!(
            found.health,
            Health::NotRecognised {
                reason: "no php-cgi.exe inside".to_owned()
            }
        );
    }

    #[test]
    fn the_printed_version_wins_over_the_folder_name() {
        let php = folder("php-8.4.15-nts-Win32-vs17-x64");
        std::fs::write(php.join("php-cgi.exe"), "fake").unwrap();
        let prints = |_: &Path, _: &[String]| -> Option<RunOutput> {
            Some(RunOutput {
                exit_code: Some(0),
                text: "PHP 8.4.16 (cgi-fcgi) (built: Dec 1 2025) (NTS Visual C++ 2022 x64)"
                    .to_owned(),
            })
        };
        let found = detect_with(ComponentKind::Php, &php, None, &prints, &no_dll);
        assert_eq!(found.version.as_deref(), Some("8.4.16"));
        assert_eq!(found.version_source, Some(VersionSource::Run));
        assert_eq!(found.build.as_deref(), Some("nts"));
        assert_eq!(found.arch, Some(Arch::X64));
        assert_eq!(found.health, Health::Ready);
    }

    #[test]
    fn the_folder_name_is_the_last_resort() {
        let node = folder("node-v10.24.1-win-x86");
        std::fs::write(node.join("node.exe"), "fake").unwrap();
        let silent = |_: &Path, _: &[String]| -> Option<RunOutput> {
            Some(RunOutput {
                exit_code: None,
                text: String::new(),
            })
        };
        let found = detect_with(ComponentKind::Node, &node, None, &silent, &no_dll);
        assert_eq!(found.version.as_deref(), Some("10.24.1"));
        assert_eq!(found.version_source, Some(VersionSource::Name));
        assert_eq!(found.arch, Some(Arch::X86));
    }

    #[test]
    fn nothing_found_is_version_unknown() {
        let custom = folder("my-php");
        std::fs::write(custom.join("php-cgi.exe"), "fake").unwrap();
        let silent = |_: &Path, _: &[String]| -> Option<RunOutput> { None };
        let found = detect_with(ComponentKind::Php, &custom, None, &silent, &no_dll);
        assert_eq!(found.health, Health::VersionUnknown);
    }

    #[test]
    fn a_missing_dll_exit_code_means_cant_run() {
        let old = folder("php-5.6.40-nts-Win32-VC11-x86");
        std::fs::write(old.join("php-cgi.exe"), "fake").unwrap();
        let fails = |_: &Path, _: &[String]| -> Option<RunOutput> {
            Some(RunOutput {
                exit_code: Some(STATUS_DLL_NOT_FOUND),
                text: String::new(),
            })
        };
        let found = detect_with(ComponentKind::Php, &old, None, &fails, &no_dll);
        assert_eq!(found.version.as_deref(), Some("5.6.40"));
        assert_eq!(
            found.health,
            Health::CantRun {
                dll: String::new(),
                runtime: VcRuntime::Vc2012,
                arch: Arch::X86
            }
        );
    }

    #[test]
    fn a_dll_of_the_build_itself_is_not_a_missing_runtime() {
        let copy = folder("php-7.4.33-half-copied");
        std::fs::write(copy.join("php7.dll"), "fake").unwrap();
        let imports = vec![
            "KERNEL32.dll".to_owned(),
            "api-ms-win-crt-runtime-l1-1-0.dll".to_owned(),
            "VCRUNTIME140.dll".to_owned(),
            "php7.dll".to_owned(),
            "php_extra.dll".to_owned(),
        ];
        let windows_has = |dll: &str, _arch: Arch| dll == "KERNEL32.dll";
        assert_eq!(
            missing_build_dll(&copy, &imports, Arch::X64, &windows_has),
            Some("php_extra.dll".to_owned())
        );
        std::fs::remove_file(copy.join("php7.dll")).unwrap();
        assert_eq!(
            missing_build_dll(&copy, &imports[..4], Arch::X64, &windows_has),
            Some("php7.dll".to_owned())
        );
        assert_eq!(
            missing_build_dll(&copy, &imports[..3], Arch::X64, &windows_has),
            None
        );
    }

    #[test]
    fn meilisearch_is_recognised_by_its_printed_version_or_its_folder_name() {
        let meilisearch = folder("meilisearch-1.59.0");
        std::fs::write(meilisearch.join("meilisearch.exe"), "fake").unwrap();
        let prints = |program: &Path, arguments: &[String]| -> Option<RunOutput> {
            assert!(program.ends_with("meilisearch.exe"));
            assert_eq!(arguments, ["--version"]);
            Some(RunOutput {
                exit_code: Some(0),
                text: "meilisearch 1.59.1\n".to_owned(),
            })
        };
        let found = detect_with(
            ComponentKind::Meilisearch,
            &meilisearch,
            None,
            &prints,
            &no_dll,
        );
        assert_eq!(found.version.as_deref(), Some("1.59.1"));
        assert_eq!(found.version_source, Some(VersionSource::Run));
        assert_eq!(found.health, Health::Ready);

        let silent = |_: &Path, _: &[String]| -> Option<RunOutput> { None };
        let found = detect_with(
            ComponentKind::Meilisearch,
            &meilisearch,
            None,
            &silent,
            &no_dll,
        );
        assert_eq!(found.version.as_deref(), Some("1.59.0"));
        assert_eq!(found.version_source, Some(VersionSource::Name));
    }

    #[test]
    fn mariadb_in_the_mysql_folder_is_not_recognised() {
        let mariadb = folder("mariadb-10.11.6-winx64");
        std::fs::create_dir_all(mariadb.join("bin")).unwrap();
        std::fs::write(mariadb.join("bin").join("mysqld.exe"), "fake").unwrap();
        let prints = |_: &Path, _: &[String]| -> Option<RunOutput> {
            Some(RunOutput {
                exit_code: Some(0),
                text: "mysqld  Ver 10.11.6-MariaDB for Win64 on AMD64".to_owned(),
            })
        };
        let found = detect_with(ComponentKind::Mysql, &mariadb, None, &prints, &no_dll);
        assert_eq!(
            found.health,
            Health::NotRecognised {
                reason: "This is MariaDB: put it in the mariadb folder".to_owned()
            }
        );
    }
}
