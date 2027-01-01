import { readdirSync, readFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';

import { testedBy } from './commands.mjs';
import { linksIn, undisturbed } from './declared.mjs';
import { callArguments, mask } from './mask.mjs';
import { rustLinks } from './rust.mjs';
import { readToml } from './toml.mjs';

const GATES = /^\.gatekeeper\/gates\/[^/]+\.toml$/;
const SEED = /^bug-(\d+)\.toml$/;
const BUG = /\bbug_\d+_/;

const swiftRuns = (path, files, read) => {
  let root = dirname(path);
  while (root !== '.' && !files.includes(join(root, 'Package.swift'))) root = dirname(root);
  const manifest = join(root, 'Package.swift');
  if (!files.includes(manifest)) return false;
  const text = read(manifest);
  const code = mask(text, 'swift');
  return [...code.matchAll(/\.testTarget\s*\(/g)].some((found) => {
    const fields = Object.fromEntries(callArguments(code, found.index + found[0].length - 1)
      .map(([from, to]) => text.slice(from, to).match(/^(\w+)\s*:\s*([\s\S]*)$/)?.slice(1) ?? []));
    const strings = (field) => [...(fields[field] ?? '').matchAll(/"([^"]*)"/g)].map(([, value]) => value);
    const home = join(root, strings('path')[0] ?? join('Tests', strings('name')[0] ?? ''));
    const inside = (folder) => path === folder || path.startsWith(`${folder}/`);
    const sources = strings('sources').map((name) => join(home, name));
    return inside(home) && !strings('exclude').some((name) => inside(join(home, name))) && (!fields.sources || sources.some(inside));
  });
};

export const linksOf = (root) => {
  const files = readdirSync(root, { recursive: true, withFileTypes: true })
    .filter((entry) => entry.isFile())
    .map((entry) => join(entry.parentPath, entry.name).slice(root.length + 1));
  const read = (path) => readFileSync(join(root, path), 'utf8');
  const seeds = files.filter((path) => SEED.test(basename(path)));
  const gates = files.filter((path) => GATES.test(path));
  const documents = readToml([...seeds, ...gates].map(read));
  const runners = documents.slice(seeds.length).flatMap(({ document }) => (typeof document?.run === 'string' ? testedBy(document.run) : []));
  const runs = (path) => (path.endsWith('.swift') ? swiftRuns(path, files, read) : runners.some((tests) => tests(path)) && undisturbed(path, files, read));
  return new Set([
    ...seeds.filter((_, index) => documents[index].seeded).map((path) => Number(basename(path).match(SEED)[1])),
    ...(files.some((path) => path.endsWith('.rs') && BUG.test(read(path))) ? rustLinks(root) : []),
    ...files.flatMap((path) => {
      const issues = linksIn(path, read(path));
      return issues.length && runs(path) ? issues : [];
    }),
  ]);
};
