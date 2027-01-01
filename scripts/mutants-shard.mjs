import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync } from 'node:fs';
import { fileURLToPath } from 'node:url';

const CONFIG = '.gatekeeper/config.toml';
const SURVIVORS = '.gatekeeper/baseline/rust-mutants.txt';
const PATHS = /(\n\[rust\.mutants\]\npaths = \[\n)((?: {4}"[^"\n]+",\n)+)(\])/;

export function globs(config) {
  const found = config.match(PATHS);
  if (!found) throw new Error(`${CONFIG} has no [rust.mutants] paths, one on each line`);
  return [...found[2].matchAll(/"([^"]+)"/g)].map((path) => path[1]);
}

export function split(mutants, total) {
  const files = new Map();
  for (const { file } of mutants) files.set(file, (files.get(file) ?? 0) + 1);
  const shards = Array.from({ length: total }, () => ({ mutants: 0, files: [] }));
  const largest = [...files].sort(([a, x], [b, y]) => y - x || (a < b ? -1 : 1));
  for (const [file, count] of largest) {
    const least = shards.reduce((a, b) => (b.mutants < a.mutants ? b : a));
    least.mutants += count;
    least.files.push(file);
  }
  return shards;
}

export function narrowed(config, survivors, files) {
  const paths = [...files].sort().map((file) => `    "${file}",\n`).join('');
  const own = (line) => files.some((file) => line.startsWith(`${file}:`));
  const kept = survivors.split('\n').filter((line) => !line.startsWith('crates/') || own(line));
  return [config.replace(PATHS, (_, open, _all, close) => open + paths + close), kept.join('\n')];
}

function main([shard, total]) {
  const [own, all] = [shard, total].map(Number);
  if (!(Number.isInteger(own) && Number.isInteger(all) && own >= 1 && own <= all)) {
    throw new Error('usage: node scripts/mutants-shard.mjs <shard, from 1> <number of shards>');
  }
  if (all === 1) return console.log('one shard: [rust.mutants] stays whole');
  const [config, survivors] = [CONFIG, SURVIVORS].map((path) => readFileSync(path, 'utf8'));
  const args = ['mutants', '--list', '--json', ...globs(config).flatMap((path) => ['--file', path])];
  const listed = execFileSync('cargo', args, { encoding: 'utf8', maxBuffer: 2 ** 30 });
  const shards = split(JSON.parse(listed), all);
  if (shards.some(({ files }) => files.length === 0)) throw new Error(`${all} shards are more than the files to mutate`);
  const { mutants, files } = shards[own - 1];
  const [ownConfig, ownSurvivors] = narrowed(config, survivors, files);
  writeFileSync(CONFIG, ownConfig);
  writeFileSync(SURVIVORS, ownSurvivors);
  console.log(`shard ${own} of ${all}: ${mutants} mutants in ${files.length} files`);
}

if (process.argv[1] === fileURLToPath(import.meta.url)) main(process.argv.slice(2));
