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

use proptest::collection::vec;
use proptest::prelude::*;
use serde_json::Value;

use crate::shapes::SHAPES;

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

#[test]
fn prop_every_shape_and_variant_in_the_uniffi_metadata_is_in_the_crossing_list() {
    let owned = |variants: &[&str]| variants.iter().map(|&name| name.to_owned()).collect();
    let listed: BTreeMap<_, _> = SHAPES
        .iter()
        .map(|shape| (shape.name.to_owned(), owned(shape.variants)))
        .collect();
    let (listed, exported) = (BTreeSet::from_iter(listed), BTreeSet::from_iter(in_metadata()));
    assert!(!exported.is_empty());
    let differ: Vec<_> = listed.symmetric_difference(&exported).collect();
    assert!(differ.is_empty(), "listed and exported shapes differ: {differ:?}");
}

struct Bridge(PathBuf);

impl Bridge {
    fn build() -> Self {
        let folder = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("swift-bridge-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        let bridge = Self(folder);
        let folder = &bridge.0;
        let library = library();
        run(bindgen("generate", &library)
            .args(["--no-format", "--language", "swift", "--out-dir"])
            .arg(folder));
        fs::rename(folder.join("drover_ffiFFI.modulemap"), folder.join("module.modulemap")).unwrap();
        fs::write(folder.join("cross.swift"), switch()).unwrap();
        let beside = library.parent().unwrap();
        run(Command::new("swiftc")
            .args(["-swift-version", "6", "-parse-as-library", "-I"])
            .arg(folder)
            .args([folder.join("drover_ffi.swift"), folder.join("cross.swift")])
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
        let (name, converter) = (shape.name, format!("FfiConverterType{}", shape.name));
        writeln!(
            code,
            "case \"{name}\": return try pass(sent, {converter}.read, {converter}.write)"
        )
        .unwrap();
    }
    code + "default: throw Refused.unknownShape(name)\n}\n}\n"
}

fn frame(bytes: &[u8]) -> Vec<u8> {
    let mut frame = u32::try_from(bytes.len()).unwrap().to_be_bytes().to_vec();
    frame.extend(bytes);
    frame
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
                wanted.push((shape.name, frame(&value)));
            }
        }
        let answer = bridge.cross(&sent)?;
        let mut rest = answer.as_slice();
        for (name, value) in wanted {
            let back = rest.split_off(..value.len().min(rest.len()));
            prop_assert_eq!(back, Some(value.as_slice()), "{} came back from Swift changed", name);
        }
        prop_assert!(rest.is_empty());
    });
}
