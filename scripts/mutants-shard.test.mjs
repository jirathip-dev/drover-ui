import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import test from 'node:test';
import { globs, narrowed, split } from './mutants-shard.mjs';

const mutants = (counts) => Object.entries(counts).flatMap(([file, count]) => Array.from({ length: count }, () => ({ file })));
const config = '[rust]\nname = "x"\n\n[rust.mutants]\npaths = [\n    "crates/a/src/**",\n    "crates/b/src/one.rs",\n]\ncap_secs = 60\n';

test('every file lands in exactly one shard and the shards are even', () => {
  const counts = { a: 50, b: 40, c: 30, d: 20, e: 10, f: 10 };
  const shards = split(mutants(counts), 3);
  assert.deepEqual(shards.flatMap(({ files }) => files).sort(), Object.keys(counts));
  assert.deepEqual(shards.map((shard) => shard.mutants), [60, 50, 50]);
  for (const { files, mutants: total } of shards) {
    assert.equal(files.reduce((sum, file) => sum + counts[file], 0), total);
  }
});

test('the order of the listing does not change the shards', () => {
  const all = mutants({ a: 3, b: 3, c: 2, d: 2 });
  assert.deepEqual(split(all, 2), split([...all].reverse(), 2));
});

test('a shard keeps its own files and survivors and the rest of the config', () => {
  assert.deepEqual(globs(config), ['crates/a/src/**', 'crates/b/src/one.rs']);
  const survivors = '# list\ncrates/a/src/x.rs: replace x\ncrates/b/src/one.rs: replace y\n';
  const [own, left] = narrowed(config, survivors, ['crates/a/src/y.rs', 'crates/a/src/x.rs']);
  assert.equal(own, config.replace('crates/a/src/**', 'crates/a/src/x.rs').replace('crates/b/src/one.rs', 'crates/a/src/y.rs'));
  assert.equal(left, '# list\ncrates/a/src/x.rs: replace x\n');
});

test('a config without paths is an error and the real one has some', () => {
  assert.throws(() => globs('[rust]\n'), /no \[rust.mutants\] paths/);
  assert(globs(readFileSync('.gatekeeper/config.toml', 'utf8')).length > 10);
});
