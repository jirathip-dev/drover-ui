use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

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
const TOKIO_MANIFEST: &str = r#"[package]
name = "tokio"
version = "0.0.0"
edition = "2024"
[features]
io-util = []
net = []
rt = []
rt-multi-thread = ["rt"]
"#;
const LOCK: &str = r#"version = 4

[[package]]
name = "probe"
version = "0.0.0"
dependencies = ["tokio"]

[[package]]
name = "tokio"
version = "0.0.0"
"#;

const ALIASED_IO: &str = "use tokio as rt;\nuse rt::io::{AsyncReadExt, AsyncWriteExt};\npub fn copy<T: AsyncReadExt + AsyncWriteExt>(_: T) {}\n";
const MULTI_THREAD: &str = "use tokio::task::block_in_place;\npub fn run() { block_in_place() }\n";
const LISTENER: &str = "use tokio::net::TcpListener;\npub fn listen() -> TcpListener { TcpListener }\n";
const TEST_ONLY_MODULE: &str = "#[cfg(test)]\nmod stream_tests;\n";
const LISTENER_TEST: &str = "use tokio::net::TcpListener;\n#[test]\nfn listens() { let _listener = TcpListener; }\n";

fn broken_on_linux(package: &Path, output: Option<&Path>) -> Vec<(&'static str, String)> {
    ["--lib", "--tests"]
        .into_iter()
        .filter_map(|targets| {
            let mut check = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
            if let Some(output) = output {
                check
                    .env("CARGO_TARGET_DIR", output)
                    .env("CARGO_BUILD_BUILD_DIR", output);
            }
            let check = check
                .args(["check", "--locked", "--quiet", "--color=never", targets])
                .args(["--target=x86_64-unknown-linux-gnu", "--manifest-path"])
                .arg(package.join("Cargo.toml"))
                .output()
                .expect("run cargo check");
            (!check.status.success()).then(|| (targets, String::from_utf8_lossy(&check.stderr).into_owned()))
        })
        .collect()
}

#[test]
fn bug_179_linux_tested_crates_compile_for_linux_on_their_own() {
    for name in LINUX_TESTED {
        let broken = broken_on_linux(&repo_root().join("crates").join(name), None);
        let errors: Vec<_> = broken.iter().map(|(_, errors)| errors.as_str()).collect();
        assert!(
            broken.is_empty(),
            "{name} does not compile for Linux:\n{}",
            errors.concat()
        );
    }
}

struct Probe(PathBuf);

impl Probe {
    fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        let unique = format!(
            "bug-179-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        );
        let probe = Self(Path::new(env!("CARGO_TARGET_TMPDIR")).join(unique));
        drop(fs::remove_dir_all(&probe.0));
        for (file, text) in [
            ("Cargo.lock", LOCK),
            ("tokio/Cargo.toml", TOKIO_MANIFEST),
            ("tokio/src/lib.rs", TOKIO),
            ("src/stream_tests.rs", LISTENER_TEST),
        ] {
            probe.write(file, text);
        }
        probe
    }

    fn write(&self, file: &str, text: &str) {
        let path = self.0.join(file);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, text).unwrap();
    }

    fn broken(&self, source: &str, test: &str, dependencies: [(&str, &str); 3]) -> Vec<&'static str> {
        let tables = dependencies
            .map(|(table, feature)| format!("[{table}]\ntokio = {{ path = \"tokio\", features = [{feature:?}] }}\n"))
            .concat();
        self.write("src/lib.rs", source);
        self.write("tests/probe.rs", test);
        self.write(
            "Cargo.toml",
            &format!("[package]\nname = \"probe\"\nversion = \"0.0.0\"\nedition = \"2024\"\n[workspace]\n{tables}"),
        );
        broken_on_linux(&self.0, Some(&self.0.join("target")))
            .into_iter()
            .map(|(targets, errors)| {
                assert!(errors.contains("error[E0432]"), "{source}{test}{tables}{errors}");
                targets
            })
            .collect()
    }
}

impl Drop for Probe {
    fn drop(&mut self) {
        drop(fs::remove_dir_all(&self.0));
    }
}

#[test]
fn bug_179_only_a_feature_missing_from_the_linux_build_is_reported() {
    const LINUX: &str = "target.'cfg(target_os = \"linux\")'.dependencies";
    const WINDOWS: &str = "target.'cfg(windows)'.dependencies";
    let none = Vec::<&str>::new;
    std::thread::scope(|scope| {
        for (source, test, normal, dev, (table, feature), expected) in [
            (
                ALIASED_IO,
                "",
                "rt",
                "rt",
                (WINDOWS, "io-util"),
                vec!["--lib", "--tests"],
            ),
            (ALIASED_IO, "", "rt", "io-util", (WINDOWS, "io-util"), vec!["--lib"]),
            (ALIASED_IO, "", "rt", "rt", (LINUX, "io-util"), none()),
            ("", ALIASED_IO, "rt", "rt", (WINDOWS, "io-util"), vec!["--tests"]),
            ("", ALIASED_IO, "rt", "io-util", (WINDOWS, "rt"), none()),
            (TEST_ONLY_MODULE, "", "rt", "net", (WINDOWS, "rt"), none()),
            (TEST_ONLY_MODULE, "", "rt", "rt", (WINDOWS, "net"), vec!["--tests"]),
            (LISTENER, "", "rt", "net", (WINDOWS, "net"), vec!["--lib"]),
            (
                MULTI_THREAD,
                "",
                "rt",
                "rt-multi-thread",
                (WINDOWS, "rt"),
                vec!["--lib"],
            ),
            (MULTI_THREAD, "", "rt-multi-thread", "rt", (WINDOWS, "rt"), none()),
        ] {
            scope.spawn(move || {
                let probe = Probe::new();
                let dependencies = [("dependencies", normal), ("dev-dependencies", dev), (table, feature)];
                let broken = probe.broken(source, test, dependencies);
                assert_eq!(broken, expected, "{source}{test}{dependencies:?}");
                let dir = probe.0.clone();
                drop(probe);
                assert!(!dir.exists(), "{} is left behind", dir.display());
            });
        }
    });
}

#[test]
fn bug_179_fixtures_ignore_shared_build_directories() {
    const FIXTURES: &str = "bug_179_only_a_feature_missing_from_the_linux_build_is_reported";
    let (_, module) = module_path!().split_once("::").expect("test module");
    let shared = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("bug-179-shared-{}", std::process::id()));
    drop(fs::remove_dir_all(&shared));
    let run = Command::new(std::env::current_exe().expect("test binary"))
        .args(["--exact", &format!("{module}::{FIXTURES}")])
        .env("CARGO_TARGET_DIR", shared.join("target"))
        .env("CARGO_BUILD_TARGET_DIR", shared.join("target"))
        .env("CARGO_BUILD_BUILD_DIR", shared.join("build"))
        .output()
        .expect("run the fixtures");
    let leaked = shared.exists();
    drop(fs::remove_dir_all(&shared));
    let said = String::from_utf8_lossy(&run.stdout);
    assert!(run.status.success() && said.contains("1 passed"), "{said}");
    assert!(!leaked, "a fixture was built in {}", shared.display());
}
