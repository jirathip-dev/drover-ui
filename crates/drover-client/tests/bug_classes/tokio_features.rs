mod uses;

use std::collections::BTreeMap;
use std::ffi::OsStr;
use std::fmt::Write as _;
use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;

use super::repo_root;
use uses::undeclared;

const LINUX_TESTED: [&str; 5] = [
    "drover-client",
    "drover-ffi",
    "drover-presentation",
    "drover-protocol",
    "drover-sha256",
];
const TARGET: &str = "x86_64-unknown-linux-gnu";
const UNDECLARED: [&str; 2] = ["error[E0432]", "error[E0599]"];
const TARGETS: [&str; 2] = ["--lib", "--tests"];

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
pub mod runtime {
    pub struct Runtime;
    #[cfg(feature = "rt-multi-thread")]
    impl Runtime {
        pub fn new() -> Self { Self }
    }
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
const LINUX_RUNTIME: &str =
    "use tokio::runtime::Runtime;\n#[cfg(target_os = \"linux\")]\npub fn start() -> Runtime { Runtime::new() }\n";
const LISTENER: &str = "use tokio::net::TcpListener;\npub fn listen() -> TcpListener { TcpListener }\n";
const TEST_ONLY_MODULE: &str = "#[cfg(test)]\nmod stream_tests;\n";
const LISTENER_TEST: &str = "use tokio::net::TcpListener;\n#[test]\nfn listens() { let _listener = TcpListener; }\n";

fn cargo(args: &[&str]) -> Command {
    let mut cargo = Command::new(std::env::var_os("CARGO").unwrap_or_else(|| "cargo".into()));
    cargo.args(args).args(["--locked", "--color=never", "--target", TARGET]);
    cargo
}

#[derive(Default)]
struct Declared {
    lib: Vec<String>,
    dev: Vec<String>,
}

impl Declared {
    fn at(&self, targets: &str) -> Vec<String> {
        let dev = self.dev.iter().filter(|_| targets == "--tests");
        self.lib.iter().chain(dev).cloned().collect()
    }
}

fn tokio_feature(edge: &str) -> Option<&str> {
    edge.strip_prefix("tokio feature \"")?.split('"').next()
}

fn declared_features(tree: &str) -> BTreeMap<String, Declared> {
    let mut implied: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    let mut crates: BTreeMap<String, Declared> = BTreeMap::new();
    let (mut package, mut dev) = (String::new(), false);
    let mut parents: Vec<Option<&str>> = Vec::new();
    for line in tree.lines().filter(|line| !line.is_empty()) {
        let edge = line.trim_start_matches(['│', '├', '└', '─', ' ', '\u{a0}']);
        let depth = (line.chars().count() - edge.chars().count()) / 4;
        if depth == 0 {
            dev = edge == "[dev-dependencies]";
            if !edge.starts_with('[') {
                edge.split(' ').next().unwrap_or_default().clone_into(&mut package);
                crates.entry(package.clone()).or_default();
            }
            continue;
        }
        parents.truncate(depth - 1);
        let feature = tokio_feature(edge);
        if let (Some(feature), Some(Some(parent))) = (feature, parents.last()) {
            implied.entry(parent).or_default().push(feature);
        }
        if let (Some(feature), 1) = (feature, depth) {
            let declared = crates.entry(package.clone()).or_default();
            let features = if dev { &mut declared.dev } else { &mut declared.lib };
            features.push(feature.to_owned());
        }
        parents.push(feature);
    }
    for declared in crates.values_mut() {
        for features in [&mut declared.lib, &mut declared.dev] {
            let mut next = 0;
            while let Some(feature) = features.get(next) {
                let more = implied.get(feature.as_str()).into_iter().flatten();
                let more: Vec<String> = more.map(|name| (*name).to_owned()).collect();
                features.extend(
                    more.into_iter()
                        .filter(|name| !features.contains(name))
                        .collect::<Vec<_>>(),
                );
                next += 1;
            }
        }
    }
    crates
}

fn sources(dir: &Path) -> Vec<String> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let paths = entries.map(|entry| entry.expect("source entry").path());
    let read = |path: PathBuf| match path.extension().and_then(OsStr::to_str) {
        _ if path.is_dir() => sources(&path),
        Some("rs") => vec![fs::read_to_string(&path).expect("read source")],
        _ => Vec::new(),
    };
    paths.flat_map(read).collect()
}

fn undeclared_at(targets: &str, lib: &[String], tests: &[String], declared: &Declared) -> Vec<&'static str> {
    let tests = tests.iter().filter(|_| targets == "--tests");
    let files: Vec<&str> = lib.iter().chain(tests).map(String::as_str).collect();
    undeclared(&files, &declared.at(targets))
}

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

fn linux_check(package: &Path, targets: &str, output: Option<&Path>) -> Command {
    let mut check = cargo(&["check", "--quiet", "--keep-going", targets]);
    if let Some(output) = output {
        check
            .env("CARGO_TARGET_DIR", output)
            .env("CARGO_BUILD_BUILD_DIR", output)
            .env("CARGO_INCREMENTAL", "0")
            .env("RUSTC_WRAPPER", "");
    }
    check
        .args(["--message-format=json-render-diagnostics", "--manifest-path"])
        .arg(package.join("Cargo.toml"));
    check
}

fn check_on_linux(package: &Path, targets: &'static str, output: Option<&Path>) -> LinuxCheck {
    let check = linux_check(package, targets, output).output().expect("run cargo check");
    LinuxCheck {
        targets,
        passed: check.status.success(),
        artifacts: String::from_utf8_lossy(&check.stdout).into_owned(),
        errors: String::from_utf8_lossy(&check.stderr).into_owned(),
    }
}

fn feature_tree(workspace: &Path, names: &[&str]) -> Command {
    let mut tree = cargo(&["tree", "--edges=features", "--charset=utf8"]);
    tree.arg("--manifest-path").arg(workspace.join("Cargo.toml"));
    tree.args(names.iter().flat_map(|name| ["-p", *name]));
    tree
}

fn declared_by(mut tree: Command) -> BTreeMap<String, Declared> {
    let tree = tree.output().expect("run cargo tree");
    assert!(tree.status.success(), "{}", String::from_utf8_lossy(&tree.stderr));
    declared_features(&String::from_utf8_lossy(&tree.stdout))
}

struct Suspect {
    package: PathBuf,
    targets: &'static str,
    used: Vec<&'static str>,
}

fn suspect(package: PathBuf, targets: &'static str, declared: &Declared) -> Option<Suspect> {
    let (lib, tests) = (sources(&package.join("src")), sources(&package.join("tests")));
    assert!(!lib.is_empty(), "{} has no sources", package.display());
    let used = undeclared_at(targets, &lib, &tests, declared);
    (!used.is_empty()).then_some(Suspect { package, targets, used })
}

fn suspects(crates: &Path, names: &[&str], declared: &BTreeMap<String, Declared>) -> Vec<Suspect> {
    std::thread::scope(|scope| {
        let pairs = names.iter().flat_map(|name| TARGETS.map(|targets| (*name, targets)));
        let read = |(name, targets)| scope.spawn(move || suspect(crates.join(name), targets, &declared[name]));
        let threads: Vec<_> = pairs.map(read).collect();
        let found = threads.into_iter().map(|thread| thread.join().expect("read a crate"));
        found.flatten().collect()
    })
}

#[test]
fn bug_179_linux_tested_crates_declare_every_tokio_feature_they_use() {
    let declared = declared_by(feature_tree(&repo_root(), &LINUX_TESTED));
    assert!(declared["drover-client"].lib.iter().any(|feature| feature == "rt"));
    for Suspect { package, targets, used } in suspects(&repo_root().join("crates"), &LINUX_TESTED, &declared) {
        let check = check_on_linux(&package, targets, None);
        assert!(
            check.passed,
            "{} {targets} uses {used:?} without declaring it:\n{}",
            package.display(),
            check.errors
        );
    }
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
                let features: Vec<&str> = Some(feature).filter(|name| !name.is_empty()).into_iter().collect();
                format!("[{table}]\ntokio = {{ path = \"../tokio-{id}\", default-features = false, features = {features:?} }}\n")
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
        ] {
            scratch.write(&file, &text);
        }
        if self.source == TEST_ONLY_MODULE {
            scratch.write(&format!("probe-{id}/src/stream_tests.rs"), LISTENER_TEST);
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
        let unresolved = reports.any(|report| UNDECLARED.iter().any(|code| report.contains(code)));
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

fn judge(check: &LinuxCheck, probes: &[&Probe]) -> Result<Vec<bool>, String> {
    if let Some(package) = check.failed().find(|package| !package.starts_with("probe-")) {
        return Err(format!("the fixture {package} does not compile: {}", check.errors));
    }
    if !check.passed && check.failed().next().is_none() {
        return Err(format!("the run failed without naming a probe: {}", check.errors));
    }
    let probes = probes.iter().enumerate();
    probes.map(|(id, probe)| is_broken(check, id, probe)).collect()
}

fn workspace(probes: &[&Probe]) -> Scratch {
    let scratch = Scratch::new("bug-179");
    let mut lock = String::from("version = 4\n");
    for (id, probe) in probes.iter().enumerate() {
        probe.write(&scratch, id, TOKIO);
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
    scratch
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

const PROBES: [Probe; 14] = [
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
    probe(ALIASED_IO, "", "", "", (WINDOWS, "io-util"), &["--lib", "--tests"]),
    probe("", ALIASED_IO, "", "", (WINDOWS, "io-util"), &["--tests"]),
    probe(LINUX_RUNTIME, "", "rt", "rt-multi-thread", (WINDOWS, "rt"), &["--lib"]),
    probe(LINUX_RUNTIME, "", "rt-multi-thread", "rt", (WINDOWS, "rt"), &[]),
];

impl Probe {
    fn declared(&self) -> Declared {
        let features = |tables: &[&str]| {
            let named = self.dependencies.iter().filter(|(table, _)| tables.contains(table));
            let named = named.flat_map(|(_, feature)| match *feature {
                "" => Vec::new(),
                "rt-multi-thread" => vec!["rt-multi-thread", "rt"],
                feature => vec![feature],
            });
            named.map(str::to_owned).collect()
        };
        Declared {
            lib: features(&["dependencies", LINUX]),
            dev: features(&["dev-dependencies"]),
        }
    }

    fn undeclared(&self, targets: &str) -> Vec<&'static str> {
        let lib = if self.source == TEST_ONLY_MODULE && targets == "--tests" {
            LISTENER_TEST
        } else {
            self.source
        };
        undeclared_at(targets, &[lib.to_owned()], &[self.test.to_owned()], &self.declared())
    }
}

#[test]
fn bug_179_only_a_feature_missing_from_the_linux_build_is_reported() {
    for (id, probe) in PROBES.iter().enumerate() {
        let reported: Vec<&str> = TARGETS
            .into_iter()
            .filter(|targets| !probe.undeclared(targets).is_empty())
            .collect();
        assert_eq!(reported, probe.expected, "probe {id}: {}{}", probe.source, probe.test);
    }
}

#[test]
fn bug_179_the_compiler_agrees_with_the_declared_features() {
    let [_, _, declared, .., missing, _, _, featureless, _, runtime, _] = &PROBES;
    let probes = [missing, declared, featureless, runtime];
    let scratch = workspace(&probes);
    let names = ["probe-0", "probe-1", "probe-2", "probe-3"];
    let mut tree = feature_tree(&scratch.0, &names);
    tree.env("CARGO_TERM_COLOR", "always");
    let (declared, checks) = std::thread::scope(|scope| {
        let compile = |targets| check_on_linux(&scratch.0, targets, Some(&scratch.0.join(format!("target{targets}"))));
        let checks = TARGETS.map(|targets| scope.spawn(move || compile(targets)));
        let declared = declared_by(tree);
        (declared, checks.map(|check| check.join().expect("compile the probes")))
    });
    let suspects = suspects(&scratch.0, &names, &declared);
    let reported = |targets: &str| {
        names.map(|name| {
            let mut suspects = suspects.iter().filter(|suspect| suspect.targets == targets);
            suspects.any(|suspect| suspect.package.ends_with(name))
        })
    };
    assert_eq!(reported("--lib"), [true, false, true, true]);
    assert_eq!(reported("--tests"), [false, false, true, false]);
    for check in &checks {
        assert_eq!(
            judge(check, &probes),
            Ok(reported(check.targets).to_vec()),
            "{}",
            check.targets
        );
    }
}

#[test]
fn bug_179_fixtures_ignore_shared_build_directories() {
    let output = Path::new("/scratch/target");
    let check = linux_check(Path::new("/scratch"), "--lib", Some(output));
    let set: BTreeMap<&OsStr, Option<&OsStr>> = check.get_envs().collect();
    for name in ["CARGO_TARGET_DIR", "CARGO_BUILD_BUILD_DIR"] {
        assert_eq!(set.get(OsStr::new(name)), Some(&Some(output.as_os_str())), "{name}");
    }
}

#[test]
fn bug_179_a_stub_that_does_not_compile_is_never_a_pass() {
    let judged = |passed: bool, errors: &str| {
        let check = LinuxCheck {
            targets: "--lib",
            passed,
            artifacts: String::new(),
            errors: errors.to_owned(),
        };
        judge(&check, &[&PROBES[0]]).expect_err("nothing was compiled")
    };
    let stub = judged(
        false,
        "error: broken stub\n\nerror: could not compile `tokio` (lib) due to 1 error\n",
    );
    assert!(
        stub.contains("the fixture tokio does not compile") && stub.contains("broken stub"),
        "{stub}"
    );
    assert!(judged(false, "error: no such target").contains("without naming a probe"));
    assert!(judged(true, "").contains("probe-0 was never compiled by --lib"));
    let other =
        "error[E0308]: mismatched types\n --> probe-0/src/lib.rs:1:1\n\nerror: could not compile `probe-0` (lib)\n";
    assert!(judged(false, other).contains("failed for another reason"));
}

#[test]
fn declared_features_are_read_from_the_edges_of_each_crate() {
    let tree = r#"one v0.1.0 (/one)
├── reqwest v0.13.5
│   └── tokio feature "net"
│       ├── tokio v1.54.2
│       └── tokio feature "mio"
├── tokio feature "rt-multi-thread"
│   ├── tokio v1.54.2 (*)
│   └── tokio feature "rt"
└── serde feature "default"
[dev-dependencies]
└── tokio feature "net" (*)

two v0.1.0 (/two)
├── one feature "default"
│   └── one v0.1.0 (/one) (*)
└── tokio feature "rt-multi-thread" (*)

three v0.1.0 (/three)
"#;
    let declared = declared_features(tree);
    let of = |name: &str, targets: &str| declared[name].at(targets).join(" ");
    assert_eq!(of("one", "--lib"), "rt-multi-thread rt");
    assert_eq!(of("one", "--tests"), "rt-multi-thread rt net mio");
    assert_eq!(of("two", "--tests"), "rt-multi-thread rt");
    assert_eq!(of("three", "--tests"), "");
}
