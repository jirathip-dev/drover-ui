import assert from 'node:assert/strict';
import { spawnSync } from 'node:child_process';
import { existsSync, readFileSync } from 'node:fs';
import { basename, dirname, join } from 'node:path';

import { callArguments, closing, itemEnd, mask } from './mask.mjs';
import { readToml } from './toml.mjs';

const SHARED = ['test', 'unix', 'debug_assertions', 'panic="unwind"', 'target_family="unix"', 'target_pointer_width="64"', 'target_endian="little"'];
const HOSTS = [
  [...SHARED, 'target_os="macos"', 'target_vendor="apple"', 'target_arch="aarch64"', 'target_env=""'],
  [...SHARED, 'target_os="linux"', 'target_vendor="unknown"', 'target_arch="x86_64"', 'target_env="gnu"'],
];
const SHOWN = String.raw`\s*(?:pub(?:\s*\([^)]*\))?\s+)?`;
const ATTRIBUTE = /\s*#\s*(!?)\s*\[\s*/y;
const MODULE = new RegExp(String.raw`${SHOWN}mod\s+(?:r#)?(\w+)\s*([;{])`, 'y');
const BUG_FN = new RegExp(String.raw`${SHOWN}(?:const\s+)?(?:async\s+)?(?:unsafe\s+)?fn\s+bug_(\d+)_\w`, 'y');
const PROPTEST = /\s*(?:\w+\s*::\s*)*proptest!\s*[({[]/y;
const TEST = /^(?:::\s*)?(?:\w+\s*::\s*)*test\b/;

const at = (pattern, text, from) => {
  pattern.lastIndex = from;
  return pattern.exec(text);
};

const holds = (predicate, world) => {
  const tokens = predicate.match(/\w+|"[^"]*"|\S/g) ?? [];
  const next = () => {
    const name = tokens.shift();
    if (tokens[0] === '=') return world.has(`${name}=${tokens.splice(0, 2)[1]}`);
    if (tokens[0] !== '(') return name === 'true' || world.has(name);
    tokens.shift();
    const parts = [];
    while (tokens.length && tokens[0] !== ')') {
      parts.push(next());
      if (tokens[0] === ',') tokens.shift();
    }
    tokens.shift();
    if (name === 'not') return !parts[0];
    return name === 'all' ? parts.every(Boolean) : name === 'any' && parts.some(Boolean);
  };
  return next();
};

const active = ({ text, code }, [from, to], world) => {
  const conditional = code.slice(from, to).match(/^cfg_attr\s*\(/);
  if (!conditional) return [text.slice(from, to)];
  const [when, ...attributes] = callArguments(code, from + conditional[0].length - 1);
  return when && holds(text.slice(...when), world) ? attributes.flatMap((range) => active({ text, code }, range, world)) : [];
};

const compiled = (attributes, world) => attributes.every((attribute) => {
  const predicate = attribute.match(/^cfg\s*\(([\s\S]*)\)\s*$/);
  return !predicate || holds(predicate[1], world);
});

const walk = (source, from, to, place, context) => {
  const { text, code } = source;
  const { read, seen, world } = context;
  const issues = [];
  for (let start = from; start < to;) {
    const attributes = [];
    for (let found = at(ATTRIBUTE, code, start); found && ATTRIBUTE.lastIndex < to; found = at(ATTRIBUTE, code, start)) {
      const range = ATTRIBUTE.lastIndex;
      start = closing(code, code.lastIndexOf('[', range - 1));
      const shown = active(source, [range, start - 1], world);
      if (!found[1]) attributes.push(...shown);
      else if (!compiled(shown, world)) return [];
    }
    const end = Math.min(itemEnd(code, start), to);
    if (compiled(attributes, world)) {
      const module = at(MODULE, code, start);
      const inside = MODULE.lastIndex;
      const path = attributes.map((attribute) => attribute.match(/^path\s*=\s*"([^"]*)"/)?.[1]).find(Boolean);
      const bug = at(BUG_FN, code, start);
      if (bug && attributes.some((attribute) => TEST.test(attribute)) && !attributes.some((attribute) => /^ignore\b/.test(attribute))) issues.push(Number(bug[1]));
      else if (module?.[2] === '{') {
        const inner = path ? join(place.paths, path) : join(place.modules, module[1]);
        issues.push(...walk(source, inside, end - 1, { paths: inner, modules: inner }, context));
      } else if (module) {
        const files = path ? [join(place.paths, path)] : [join(place.modules, `${module[1]}.rs`), join(place.modules, module[1], 'mod.rs')];
        const file = files.find((name) => read(name) !== undefined);
        if (file) issues.push(...testsIn(file, file === files[0] && !path, { read, seen, world }));
      } else if (at(PROPTEST, code, start)) issues.push(...walk(source, PROPTEST.lastIndex, closing(code, PROPTEST.lastIndex - 1) - 1, place, context));
    }
    start = end;
  }
  return issues;
};

function testsIn(file, named, { read, seen, world }) {
  if (seen.has(file)) return [];
  const text = read(file);
  if (text === undefined) return [];
  const paths = dirname(file);
  const modules = named ? join(paths, basename(file, '.rs')) : paths;
  return walk({ text, code: mask(text, 'rust') }, 0, text.length, { paths, modules }, { read, seen: new Set([...seen, file]), world });
}

export const rustIssues = (entry, read, features = []) => [...new Set(HOSTS.flatMap(
  (host) => testsIn(entry, false, { read, seen: new Set(), world: new Set([...host, ...features.map((name) => `feature="${name}"`)]) }),
))];

const filtered = (config) => {
  if (config === undefined) return false;
  const [{ document }] = readToml([config]);
  return !document || JSON.stringify(document).includes('"default-filter":');
};

const harnessed = (manifest, { kind, name }) => {
  const [table] = ['bin', 'test', 'bench', 'example'].filter((word) => kind.includes(word));
  const declared = table ? (manifest[table] ?? []).find((target) => target.name === name) : manifest.lib;
  return declared?.harness !== false;
};

export const rustLinks = (root) => {
  if (!existsSync(join(root, 'Cargo.toml'))) return [];
  const { status, stdout, stderr, error } = spawnSync('cargo', ['metadata', '--no-deps', '--offline', '--format-version', '1'], { cwd: root, encoding: 'utf8', maxBuffer: 2 ** 28 });
  assert(status === 0, `cargo metadata cannot list the test targets: ${error?.message ?? stderr}`);
  const read = (path) => (existsSync(path) ? readFileSync(path, 'utf8') : undefined);
  if (filtered(read(join(root, '.config/nextest.toml')))) return [];
  const { packages } = JSON.parse(stdout);
  const manifests = readToml(packages.map((member) => readFileSync(member.manifest_path, 'utf8')));
  return packages.flatMap(({ features, targets }, index) => targets
    .filter((target) => target.test && harnessed(manifests[index].document, target))
    .flatMap((target) => rustIssues(target.src_path, read, Object.keys(features))));
};
