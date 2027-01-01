import assert from 'node:assert/strict';
import { test } from 'node:test';

import { rustIssues } from './rust.mjs';

const issues = (files, features) => rustIssues('a/src/lib.rs', (path) => files[path], features);
const holds = (name, counted, ignored) => test(name, () => {
  for (const [why, files] of Object.entries(counted)) assert.deepEqual(issues(files, ['gui']), [7], `${why} must count`);
  for (const [why, files] of Object.entries(ignored)) assert.deepEqual(issues(files, ['gui']), [], `${why} must not count`);
});
const inLib = (texts) => Object.fromEntries(Object.entries(texts).map(([why, text]) => [why, { 'a/src/lib.rs': text }]));

const RUST = '#[test]\nfn bug_7_law() {}\n';
holds('only a test that runs holds a link', inLib({
  'a test': RUST,
  'an async test': '#[tokio::test(flavor = "current_thread")]\nasync fn bug_7_law() {}',
  'a test with attributes': '#[cfg(unix)]\n#[test]\n#[should_panic(expected = "a [b] ]")]\npub(crate) fn bug_7_law() {}',
  'a test with a comment before its name': '#[test]\n// SAFETY: none\nfn bug_7_law() {}',
  'a property test': 'proptest! {\n    #![proptest_config(c())]\n    #[test]\n    fn bug_7_law(a in 0..9) { prop_assert!(a < 9); }\n}',
  'a test after confusing literals': `const A: [char; 3] = ['"', '\\'', '\\u{22}'];\nconst B: &str = r#"a " b"#;\nfn f<'a>(x: &'a str) {}\n${RUST}`,
  'a test after a nested comment': `/* a /* b */ " */\n${RUST}`,
  'a test after a switched off item': `#[cfg(any())]\nfn f(a: [u8; 2]) { { } }\n${RUST}`,
  'a test in a module': `#[cfg(test)]\nmod tests {\n    use super::{f};\n    ${RUST}}`,
  'a test for one system': '#[cfg(target_os = "macos")]\n#[test]\nfn bug_7_law() {}',
  'a test for the other system': '#[cfg(all(unix, not(target_vendor = "apple")))]\n#[test]\nfn bug_7_law() {}',
  'a test behind a feature that is on': '#[cfg(feature = "gui")]\n#[test]\nfn bug_7_law() {}',
  'a test ignored on a system that runs no tests': '#[test]\n#[cfg_attr(windows, ignore)]\nfn bug_7_law() {}',
}), inLib({
  'a plain function': 'fn bug_7_law() {}',
  'a string': `const A: &str = "\n${RUST}";`,
  'an escaped string': `const A: &str = "\\"\n${RUST}";`,
  'a raw string': `const A: &str = r#"" \n${RUST}"#;`,
  'a byte string': `const A: &[u8] = b"\n${RUST}";`,
  'a line comment': '// #[test] fn bug_7_law() {}',
  'a block comment': `/* /* */\n${RUST}*/`,
  'a commented attribute': '// #[test]\nfn bug_7_law() {}',
  'an ignored test': '#[ignore = "slow"]\n#[test]\nfn bug_7_law() {}',
  'a test ignored by a cfg': '#[test]\n#[cfg_attr(unix, ignore)]\nfn bug_7_law() {}',
  'a test that is never compiled': '#[test]\n#[cfg(any())]\nfn bug_7_law() {}',
  'a module that is never compiled': `#[cfg(false)]\nmod tests {\n${RUST}}`,
  'a file that is never compiled': `#![cfg(any())]\n${RUST}`,
  'a macro definition': `macro_rules! laws {\n() => {\n${RUST}};\n}`,
  'the tokens of a macro': `const A: &str = stringify!(\n${RUST});`,
  'a test inside a function': `fn f() {\n${RUST}}`,
  'a module left out of tests': `#[cfg(not(test))]\nmod tests {\n${RUST}}`,
  'a test behind a feature that is off': '#[cfg(feature = "slow")]\n#[test]\nfn bug_7_law() {}',
  'a test only without a feature that is on': '#[cfg(not(feature = "gui"))]\n#[test]\nfn bug_7_law() {}',
  'a test behind a flag that nothing sets': '#[cfg(kani)]\n#[test]\nfn bug_7_law() {}',
  'a test for a system that runs no tests': '#[cfg(all(test, windows))]\n#[test]\nfn bug_7_law() {}',
  'a test switched off by a condition': '#[test]\n#[cfg_attr(unix, cfg(any()))]\nfn bug_7_law() {}',
  'a module that switches itself off': `mod tests {\n#![cfg(any())]\n${RUST}}`,
}));

const BUGS = { 'a/src/bug_tests.rs': RUST };
holds('only a test file that a crate compiles holds a link', {
  'a registered file': { 'a/src/lib.rs': '#[cfg(test)]\nmod bug_tests;', ...BUGS },
  'a folder with a mod.rs': { 'a/src/lib.rs': 'mod laws;', 'a/src/laws/mod.rs': 'mod bug_tests;', 'a/src/laws/bug_tests.rs': RUST },
  'a folder beside its file': { 'a/src/lib.rs': 'pub(crate) mod laws;', 'a/src/laws.rs': 'mod bug_tests;', 'a/src/laws/bug_tests.rs': RUST },
  'a folder of an inline module': { 'a/src/lib.rs': 'mod laws { mod bug_tests; }', 'a/src/laws/bug_tests.rs': RUST },
  'a file with a path': { 'a/src/lib.rs': 'mod laws;', 'a/src/laws.rs': '#[cfg(test)]\n#[path = "bug_tests.rs"]\nmod tests;', ...BUGS },
  'a file under a file with a path': { 'a/src/lib.rs': '#[path = "../laws/all.rs"]\nmod laws;', 'a/laws/all.rs': 'mod bug_tests;', 'a/laws/bug_tests.rs': RUST },
  'a path in an inline module': { 'a/src/lib.rs': 'mod laws;', 'a/src/laws.rs': 'mod inner { #[path = "b.rs"] mod tests; }', 'a/src/laws/inner/b.rs': RUST },
  'a path on a condition': { 'a/src/lib.rs': '#[cfg_attr(test, path = "bug_tests.rs")]\nmod laws;', ...BUGS },
}, {
  'a file without its module': { 'a/src/lib.rs': '', ...BUGS },
  'a file whose module is commented out': { 'a/src/lib.rs': '// mod bug_tests;', ...BUGS },
  'a file whose module is quoted': { 'a/src/lib.rs': 'const A: &str = "mod bug_tests;";', ...BUGS },
  'a file whose module is never compiled': { 'a/src/lib.rs': '#[cfg(any())]\nmod bug_tests;', ...BUGS },
  'a file whose parent is not registered': { 'a/src/lib.rs': '', 'a/src/laws.rs': 'mod bug_tests;', 'a/src/laws/bug_tests.rs': RUST },
  'a file whose parent is never compiled': { 'a/src/lib.rs': '#[cfg(windows)]\nmod laws;', 'a/src/laws.rs': 'mod bug_tests;', 'a/src/laws/bug_tests.rs': RUST },
  'a module that names another file': { 'a/src/lib.rs': '#[path = "other.rs"]\nmod bug_tests;', 'a/src/other.rs': '', ...BUGS },
  'a file that only loads itself': { 'a/src/lib.rs': '#[path = "lib.rs"]\nmod again;' },
});
