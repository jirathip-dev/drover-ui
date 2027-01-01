#![allow(
    clippy::unwrap_used,
    clippy::panic,
    clippy::indexing_slicing,
    reason = "test helpers fail loudly without a Swift toolchain"
)]

use std::collections::{BTreeMap, BTreeSet};
use std::env::consts::DLL_EXTENSION;
use std::fmt::Write as _;
use std::fs;
use std::io::Write as _;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use std::thread::available_parallelism;

use proptest::collection::vec;
use proptest::prelude::*;
use serde_json::Value;

use crate::shapes::SHAPES;
use drover_ffi::calls::{BOUNDARY, CALLS, REQUESTS, TRIES};
use drover_ffi::wire::{Call, Shape};

const TYPE: usize = 20;
const TYPE_NAME: usize = 24;
const VARIANT_NAME: usize = 32;

fn run(command: &mut Command) -> Vec<u8> {
    let done = command
        .output()
        .unwrap_or_else(|why| panic!("{command:?} did not start: {why}"));
    let errors = String::from_utf8_lossy(&done.stderr);
    assert!(done.status.success(), "{command:?} failed: {errors}");
    done.stdout
}

fn library() -> PathBuf {
    let report = run(Command::new(env!("CARGO"))
        .args(["build", "--locked", "--lib", "--message-format", "json"])
        .current_dir(env!("CARGO_MANIFEST_DIR")));
    let built = serde_json::Deserializer::from_slice(&report)
        .into_iter::<Value>()
        .map(Result::unwrap)
        .filter(|line| line["target"]["name"] == "drover_ffi")
        .last()
        .unwrap();
    let files = built["filenames"].as_array().unwrap().iter().filter_map(Value::as_str);
    files
        .map(PathBuf::from)
        .find(|file| file.extension().is_some_and(|end| end == DLL_EXTENSION))
        .unwrap()
}

fn bindgen(action: &str, library: &Path) -> Command {
    let mut command = Command::new(env!("CARGO_BIN_EXE_uniffi-bindgen"));
    command.args([action, "--metadata-no-deps", "--library"]).arg(library);
    command
}

fn in_metadata() -> BTreeMap<String, Vec<String>> {
    let tree = run(bindgen("pipeline", &library()).args(["--pass", "initial", "python"]));
    let mut shapes = BTreeMap::new();
    let (mut kind, mut shape) = ("", None);
    for line in std::str::from_utf8(&tree).unwrap().lines() {
        let word = line.trim_start();
        let depth = line.len() - word.len();
        if depth == TYPE && word.ends_with('{') {
            (kind, shape) = (word, None);
        }
        let name = word.strip_prefix("name: \"").and_then(|rest| rest.strip_suffix("\","));
        match (depth, kind, name) {
            (TYPE_NAME, "Record {" | "Enum {", Some(name)) => {
                shape = Some(shapes.entry(name.to_owned()).or_insert_with(Vec::new));
            }
            (VARIANT_NAME, "Enum {", Some(name)) => shape.as_mut().unwrap().push(name.to_owned()),
            _ => {}
        }
    }
    shapes
}

fn note(shape: &Shape, seen: &mut BTreeMap<String, Vec<String>>) {
    let (name, cases, parts) = match *shape {
        Shape::Plain(_) => return,
        Shape::List(item) | Shape::Maybe(item) => return note(item, seen),
        Shape::Record { name, fields } => (name, Vec::new(), fields.iter().collect()),
        Shape::Names { name, cases } => (name, cases.to_vec(), Vec::new()),
        Shape::Choice { name, cases } => {
            let (names, parts): (Vec<_>, Vec<_>) = cases.iter().copied().unzip();
            (name, names, parts.into_iter().flatten().collect())
        }
    };
    let cases = cases.into_iter().map(str::to_owned).collect();
    if seen.insert(name.to_owned(), cases).is_none() {
        for part in parts {
            note(part.shape, seen);
        }
    }
}

fn calls() -> Vec<Call> {
    [CALLS, TRIES, REQUESTS].concat()
}

fn on_the_wire() -> BTreeMap<String, Vec<String>> {
    let mut seen = BTreeMap::new();
    for shape in BOUNDARY {
        note(shape, &mut seen);
    }
    for call in calls() {
        for part in call.takes {
            note(part.shape, &mut seen);
        }
        note(call.gives, &mut seen);
    }
    seen
}

fn rust_sources() -> String {
    let folder = Path::new(env!("CARGO_MANIFEST_DIR")).join("src");
    let files = fs::read_dir(folder).unwrap().map(|entry| entry.unwrap().path());
    files
        .filter(|file| file.extension().is_some_and(|end| end == "rs"))
        .map(|file| fs::read_to_string(file).unwrap())
        .collect()
}

#[test]
fn every_call_passes_its_arguments_in_the_order_of_its_function() {
    let sources = rust_sources();
    for call in calls() {
        let (_, rest) = sources
            .split_once(&format!("pub fn {}(", call.name))
            .or_else(|| sources.split_once(&format!("pub async fn {}(", call.name)))
            .unwrap_or_else(|| panic!("no function {}", call.name));
        let (arguments, _) = rest.split_once(") ").unwrap();
        let names = arguments.split(',').filter_map(|argument| argument.split_once(": "));
        let names: Vec<_> = names.map(|(name, _)| name.trim().trim_start_matches("mut ")).collect();
        let listed: Vec<_> = call.takes.iter().map(|part| part.name).collect();
        assert_eq!(listed, names, "{}", call.name);
    }
}

#[test]
fn prop_every_shape_and_variant_that_crosses_is_in_the_crossing_list() {
    let owned = |variants: &[&str]| variants.iter().map(|&name| name.to_owned()).collect();
    let listed: BTreeMap<_, _> = SHAPES
        .iter()
        .map(|shape| (shape.name.to_owned(), owned(shape.variants)))
        .collect();
    let (by_uniffi, as_json) = (in_metadata(), on_the_wire());
    assert!(!by_uniffi.is_empty() && !as_json.is_empty());
    let kept: BTreeSet<_> = SHAPES
        .iter()
        .filter(|shape| shape.by_uniffi)
        .map(|shape| shape.name)
        .collect();
    assert_eq!(by_uniffi.keys().map(String::as_str).collect::<BTreeSet<_>>(), kept);
    let exported = by_uniffi.into_iter().chain(as_json);
    let (listed, exported) = (BTreeSet::from_iter(listed), BTreeSet::from_iter(exported));
    let differ: Vec<_> = listed.symmetric_difference(&exported).collect();
    assert!(differ.is_empty(), "listed and exported shapes differ: {differ:?}");
}

static BRIDGES: AtomicUsize = AtomicUsize::new(0);

struct Bridge(PathBuf);

impl Bridge {
    fn build() -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!(
            "swift-bridge-{}-{}",
            std::process::id(),
            BRIDGES.fetch_add(1, Relaxed)
        ));
        fs::create_dir_all(&folder).unwrap();
        let bridge = Self(folder);
        let folder = &bridge.0;
        let library = library();
        run(bindgen("generate", &library)
            .args(["--no-format", "--language", "swift", "--out-dir"])
            .arg(folder));
        run(Command::new(env!("CARGO_BIN_EXE_uniffi-bindgen"))
            .arg("wire")
            .arg(folder.join("drover_ffi_wire.swift")));
        fs::rename(folder.join("drover_ffiFFI.modulemap"), folder.join("module.modulemap")).unwrap();
        fs::write(folder.join("cross.swift"), switch()).unwrap();
        let beside = library.parent().unwrap();
        run(Command::new("swiftc")
            .args(["-swift-version", "6", "-parse-as-library"])
            .arg(format!("-j{}", available_parallelism().unwrap()))
            .arg("-I")
            .arg(folder)
            .args(["drover_ffi.swift", "drover_ffi_wire.swift", "cross.swift"].map(|file| folder.join(file)))
            .arg(Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/bridge.swift"))
            .arg("-L")
            .arg(beside)
            .args(["-ldrover_ffi", "-Xlinker", "-rpath", "-Xlinker"])
            .arg(beside)
            .arg("-o")
            .arg(folder.join("bridge")));
        bridge
    }

    fn cross(&self, sent: &[u8]) -> Result<Vec<u8>, TestCaseError> {
        let mut swift = Command::new(self.0.join("bridge"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()?;
        swift.stdin.take().unwrap().write_all(sent)?;
        let done = swift.wait_with_output()?;
        let errors = String::from_utf8_lossy(&done.stderr);
        prop_assert!(done.status.success(), "Swift refused {errors}");
        Ok(done.stdout)
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.0).ok();
    }
}

fn switch() -> String {
    let mut code =
        "import Foundation\nfunc cross(_ name: String, _ sent: Data) throws -> [UInt8] {\nswitch name {\n".to_owned();
    for shape in SHAPES {
        let name = shape.name;
        let pass = if shape.by_uniffi {
            format!("pass(sent, FfiConverterType{name}.read, FfiConverterType{name}.write)")
        } else {
            format!("[UInt8](toWire(fromWire(sent) as {name}))")
        };
        writeln!(code, "case \"{name}\": return try {pass}").unwrap();
    }
    code + "default: throw Refused.unknownShape(name)\n}\n}\n"
}

fn frame(bytes: &[u8]) -> Vec<u8> {
    let mut frame = u32::try_from(bytes.len()).unwrap().to_be_bytes().to_vec();
    frame.extend(bytes);
    frame
}

fn framed(rest: &mut &[u8]) -> Option<Vec<u8>> {
    let size = rest.split_off(..4)?;
    let size = usize::try_from(u32::from_be_bytes(size.try_into().ok()?)).ok()?;
    rest.split_off(..size).map(<[u8]>::to_vec)
}

#[test]
fn prop_every_shape_crosses_to_swift_and_back_unchanged() {
    let bridge = Bridge::build();
    proptest!(|(bytes in vec(any::<u64>(), 1..60))| {
        let (mut sent, mut wanted) = (Vec::new(), Vec::new());
        for shape in SHAPES {
            for value in shape.each_variant(&bytes)? {
                sent.extend(frame(shape.name.as_bytes()));
                sent.extend(frame(&value));
                wanted.push((shape, value));
            }
        }
        let answer = bridge.cross(&sent)?;
        let mut rest = answer.as_slice();
        for (shape, value) in wanted {
            let back = framed(&mut rest).unwrap_or_default();
            prop_assert!((shape.crossed)(&value, &back), "{} came back from Swift changed", shape.name);
        }
        prop_assert!(rest.is_empty());
    });
}

#[test]
fn swift_reaches_rust_by_name_and_hears_its_errors() {
    let bridge = Bridge::build();
    let shared = bridge.0.join("shared");
    fs::create_dir_all(shared.join("pets")).unwrap();
    for file in ["fleet.json", "pets/fox.png", "kept"] {
        fs::write(shared.join(file), "").unwrap();
    }
    run(Command::new(bridge.0.join("bridge")).arg(&shared));
    let left = fs::read_dir(&shared).unwrap().map(|entry| entry.unwrap().file_name());
    assert_eq!(left.collect::<Vec<_>>(), ["kept"]);
}
