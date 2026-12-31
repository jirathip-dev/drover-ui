use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

use super::repo_root;

const LINUX_TESTED: [&str; 5] = [
    "drover-client",
    "drover-ffi",
    "drover-presentation",
    "drover-protocol",
    "drover-sha256",
];

const TOKIO: &str = r#"
#[cfg(feature = "io-util")]
pub mod io {
    pub trait AsyncReadExt {}
    pub trait AsyncWriteExt {}
}
#[cfg(feature = "net")]
pub mod net {
    pub struct TcpListener;
}
#[cfg(feature = "rt")]
pub mod task {
    #[cfg(feature = "rt-multi-thread")]
    pub fn block_in_place() {}
}
"#;
const TOKIO_FEATURES: &str = r#"[features]
io-util = []
net = []
rt = []
rt-multi-thread = ["rt"]
"#;

const ALIASED_IO: &str = "use tokio as rt;\nuse rt::io::{AsyncReadExt, AsyncWriteExt};\npub fn copy<T: AsyncReadExt + AsyncWriteExt>(_: T) {}\n";
const MULTI_THREAD: &str = "use tokio::task::block_in_place;\npub fn run() { block_in_place() }\n";
const LISTENER: &str = "use tokio::net::TcpListener;\npub fn listen() -> TcpListener { TcpListener }\n";
const TEST_ONLY_MODULE: &str = "#[cfg(test)]\nmod stream_tests;\n";
const LISTENER_TEST: &str = "use tokio::net::TcpListener;\n#[test]\nfn listens() { let _listener = TcpListener; }\n";

struct LinuxCheck {
    targets: &'static str,
    passed: bool,
    artifacts: String,
    errors: String,
}

impl LinuxCheck {
    fn compiled(&self, package: &str, kind: &str) -> bool {
        let messages = self
            .artifacts
            .lines()
            .filter_map(|line| serde_json::from_str(line).ok());
        messages.into_iter().any(|message: serde_json::Value| {
            let (target, id) = (&message["target"], message["package_id"].as_str());
            message["reason"] == "compiler-artifact"
                && id.is_some_and(|id| id.contains(&format!("/{package}#")))
                && target["kind"][0] == kind
                && message["profile"]["test"] == (self.targets == "--tests")
        })
    }

    fn failed(&self) -> impl Iterator<Item = &str> {
        let packages = self.errors.split("could not compile `").skip(1);
        packages.filter_map(|rest| rest.split('`').next())
    }
}

fn check_on_linux(package: &Path, output: Option<&Path>) -> [LinuxCheck; 2] {
    let check = |targets: &'static str| {
        let mut check = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
        if let Some(output) = output {
            check
                .env("CARGO_TARGET_DIR", output)
                .env("CARGO_BUILD_BUILD_DIR", output)
                .env("CARGO_INCREMENTAL", "0")
                .env("RUSTC_WRAPPER", "");
        }
        let check = check
            .args(["check", "--locked", "--quiet", "--keep-going", "--color=never", targets])
            .arg("--message-format=json-render-diagnostics")
            .args(["--target=x86_64-unknown-linux-gnu", "--manifest-path"])
            .arg(package.join("Cargo.toml"))
            .output()
            .expect("run cargo check");
        LinuxCheck {
            targets,
            passed: check.status.success(),
            artifacts: String::from_utf8_lossy(&check.stdout).into_owned(),
            errors: String::from_utf8_lossy(&check.stderr).into_owned(),
        }
    };
    std::thread::scope(|scope| {
        ["--lib", "--tests"]
            .map(|targets| scope.spawn(move || check(targets)))
            .map(|run| run.join().expect("check for Linux"))
    })
}

#[test]
fn bug_179_linux_tested_crates_compile_for_linux_on_their_own() {
    std::thread::scope(|scope| {
        for name in LINUX_TESTED {
            scope.spawn(move || {
                for check in check_on_linux(&repo_root().join("crates").join(name), None) {
                    assert!(check.passed, "{name} does not compile for Linux:\n{}", check.errors);
                }
            });
        }
    });
}

struct Scratch(PathBuf);

impl Scratch {
    fn new(name: &str) -> Self {
        let scratch = Self(Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("{name}-{}", std::process::id())));
        drop(fs::remove_dir_all(&scratch.0));
        scratch
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

struct Probe {
    source: &'static str,
    test: &'static str,
    dependencies: [(&'static str, &'static str); 3],
    expected: &'static [&'static str],
}

impl Probe {
    fn write(&self, scratch: &Scratch, id: usize, tokio: &str) {
        let tables = self
            .dependencies
            .map(|(table, feature)| {
                format!("[{table}]\ntokio = {{ path = \"../tokio-{id}\", features = [{feature:?}] }}\n")
            })
            .concat();
        let package = |name: &str| format!("[package]\nname = {name:?}\nversion = \"0.0.{id}\"\nedition = \"2024\"\n");
        for (file, text) in [
            (format!("tokio-{id}/Cargo.toml"), package("tokio") + TOKIO_FEATURES),
            (format!("tokio-{id}/src/lib.rs"), tokio.to_owned()),
            (
                format!("probe-{id}/Cargo.toml"),
                package(&format!("probe-{id}")) + &tables,
            ),
            (format!("probe-{id}/src/lib.rs"), self.source.to_owned()),
            (format!("probe-{id}/src/stream_tests.rs"), LISTENER_TEST.to_owned()),
        ] {
            scratch.write(&file, &text);
        }
        if !self.test.is_empty() {
            scratch.write(&format!("probe-{id}/tests/probe.rs"), self.test);
        }
    }
}

fn is_broken(check: &LinuxCheck, id: usize, probe: &Probe) -> Result<bool, String> {
    let (name, errors) = (format!("probe-{id}"), &check.errors);
    if check.failed().any(|package| package == name) {
        let source = format!("--> {name}/");
        let mut reports = errors.split("\n\n").filter(|report| report.contains(&source));
        let unresolved = reports.any(|report| report.contains("error[E0432]"));
        return unresolved
            .then_some(true)
            .ok_or_else(|| format!("{name} failed for another reason: {errors}"));
    }
    let tested = check.targets == "--tests" && !probe.test.is_empty();
    let compiled = check.compiled(&name, "lib") && (!tested || check.compiled(&name, "test"));
    compiled
        .then_some(false)
        .ok_or_else(|| format!("{name} was never compiled by {}: {errors}", check.targets))
}

fn broken_probes(name: &str, tokio: &str, probes: &[Probe]) -> Result<Vec<Vec<&'static str>>, String> {
    let scratch = Scratch::new(name);
    let mut lock = String::from("version = 4\n");
    for (id, probe) in probes.iter().enumerate() {
        probe.write(&scratch, id, tokio);
        writeln!(
            lock,
            "\n[[package]]\nname = \"probe-{id}\"\nversion = \"0.0.{id}\"\ndependencies = [\"tokio 0.0.{id}\"]"
        )
        .unwrap();
    }
    for id in 0..probes.len() {
        writeln!(lock, "\n[[package]]\nname = \"tokio\"\nversion = \"0.0.{id}\"").unwrap();
    }
    scratch.write("Cargo.lock", &lock);
    let stubs: Vec<String> = (0..probes.len()).map(|id| format!("tokio-{id}")).collect();
    scratch.write(
        "Cargo.toml",
        &format!("[workspace]\nresolver = \"3\"\nmembers = [\"probe-*\"]\nexclude = {stubs:?}\n"),
    );
    let checks = check_on_linux(&scratch.0, Some(&scratch.0.join("target")));
    let dir = scratch.0.clone();
    drop(scratch);
    assert!(!dir.exists(), "{} is left behind", dir.display());
    for check in &checks {
        if let Some(package) = check.failed().find(|package| !package.starts_with("probe-")) {
            return Err(format!("the fixture {package} does not compile: {}", check.errors));
        }
        if !check.passed && check.failed().next().is_none() {
            return Err(format!("a run failed without naming a probe: {}", check.errors));
        }
    }
    let broken = probes.iter().enumerate().map(|(id, probe)| {
        let mut broken = Vec::new();
        for check in &checks {
            if is_broken(check, id, probe)? {
                broken.push(check.targets);
            }
        }
        Ok(broken)
    });
    broken.collect()
}

const LINUX: &str = "target.'cfg(target_os = \"linux\")'.dependencies";
const WINDOWS: &str = "target.'cfg(windows)'.dependencies";

const fn probe(
    source: &'static str,
    test: &'static str,
    normal: &'static str,
    dev: &'static str,
    target: (&'static str, &'static str),
    expected: &'static [&'static str],
) -> Probe {
    Probe {
        source,
        test,
        dependencies: [("dependencies", normal), ("dev-dependencies", dev), target],
        expected,
    }
}

const PROBES: [Probe; 10] = [
    probe(ALIASED_IO, "", "rt", "rt", (WINDOWS, "io-util"), &["--lib", "--tests"]),
    probe(ALIASED_IO, "", "rt", "io-util", (WINDOWS, "io-util"), &["--lib"]),
    probe(ALIASED_IO, "", "rt", "rt", (LINUX, "io-util"), &[]),
    probe("", ALIASED_IO, "rt", "rt", (WINDOWS, "io-util"), &["--tests"]),
    probe("", ALIASED_IO, "rt", "io-util", (WINDOWS, "rt"), &[]),
    probe(TEST_ONLY_MODULE, "", "rt", "net", (WINDOWS, "rt"), &[]),
    probe(TEST_ONLY_MODULE, "", "rt", "rt", (WINDOWS, "net"), &["--tests"]),
    probe(LISTENER, "", "rt", "net", (WINDOWS, "net"), &["--lib"]),
    probe(MULTI_THREAD, "", "rt", "rt-multi-thread", (WINDOWS, "rt"), &["--lib"]),
    probe(MULTI_THREAD, "", "rt-multi-thread", "rt", (WINDOWS, "rt"), &[]),
];

const SHARED_BUILD: &str = "BUG_179_SHARED_BUILD";

struct SharedRun {
    passed: bool,
    said: String,
    leaked: bool,
}

fn run_with_shared_build_directories() -> &'static SharedRun {
    static RUN: OnceLock<SharedRun> = OnceLock::new();
    RUN.get_or_init(|| {
        const FIXTURES: &str = "bug_179_only_a_feature_missing_from_the_linux_build_is_reported";
        let (_, module) = module_path!().split_once("::").expect("test module");
        let shared = Scratch::new("bug-179-shared");
        let run = Command::new(std::env::current_exe().expect("test binary"))
            .args(["--exact", &format!("{module}::{FIXTURES}")])
            .env(SHARED_BUILD, "1")
            .env("CARGO_TARGET_DIR", shared.0.join("target"))
            .env("CARGO_BUILD_TARGET_DIR", shared.0.join("target"))
            .env("CARGO_BUILD_BUILD_DIR", shared.0.join("build"))
            .output()
            .expect("run the fixtures");
        let said = String::from_utf8_lossy(&run.stdout).into_owned();
        SharedRun {
            passed: run.status.success() && said.contains("1 passed"),
            said,
            leaked: shared.0.exists(),
        }
    })
}

#[test]
fn bug_179_only_a_feature_missing_from_the_linux_build_is_reported() {
    if std::env::var_os(SHARED_BUILD).is_none() {
        let run = run_with_shared_build_directories();
        assert!(run.passed, "{}", run.said);
        return;
    }
    let broken = broken_probes("bug-179", TOKIO, &PROBES).expect("judge every probe");
    for (id, (probe, broken)) in PROBES.iter().zip(broken).enumerate() {
        let Probe {
            source,
            test,
            dependencies,
            expected,
        } = probe;
        assert_eq!(broken, *expected, "probe {id}: {source}{test}{dependencies:?}");
    }
}

#[test]
fn bug_179_fixtures_ignore_shared_build_directories() {
    let run = run_with_shared_build_directories();
    assert!(run.passed, "{}", run.said);
    assert!(!run.leaked, "a fixture was built in the shared directories");
}

#[test]
fn bug_179_a_stub_that_does_not_compile_is_never_a_pass() {
    let stub = format!("{TOKIO}#[cfg(feature = \"rt-multi-thread\")]\ncompile_error!(\"broken stub\");\n");
    let [.., probe] = PROBES;
    let said = broken_probes("bug-179-stub", &stub, &[probe]).expect_err("the stub is broken");
    assert!(
        said.contains("the fixture tokio does not compile") && said.contains("broken stub"),
        "{said}"
    );
}
