import { dirname, join } from 'node:path';

import { mask } from './mask.mjs';

const SKIP = /\b(?:skipTest|SkipTest|__unittest_skip__|unittest\s*\.\s*skip\w*)\b/;
const HOOK = /^(?:(?:setUp|tearDown)(?:Class)?|async(?:SetUp|TearDown))$/;
const RUNNER = /^(?:run|debug|__\w+__)$/;
const REPLACED = /^(?:(?:setUp|tearDown)\w*|async(?:SetUp|TearDown)|run|debug|__\w+__)\s*(?::[^=]*)?=/;

const logicalLines = (code) => {
  const lines = [];
  let depth = 0;
  let joined = '';
  for (const line of code.split('\n')) {
    joined += joined ? ` ${line.trim()}` : line;
    for (const char of line) depth += '([{'.includes(char) ? 1 : ')]}'.includes(char) ? -1 : 0;
    if (depth > 0) continue;
    if (joined.trim()) lines.push(joined);
    joined = '';
    depth = 0;
  }
  return lines;
};

const mentions = (names, code) => [...names].some((name) => new RegExp(String.raw`\b${name}\b`).test(code));

const pythonScopes = (text) => {
  const file = { kind: 'file', indent: -1, body: '', outer: [] };
  const all = [file];
  const scopes = [file];
  const aliases = new Set();
  let marks = '';
  for (const line of logicalLines(mask(text, 'python'))) {
    const indent = line.search(/\S/);
    while (scopes.at(-1).indent >= indent) scopes.pop();
    const code = line.trim();
    if (code.startsWith('@')) {
      marks += `${code}\n`;
      continue;
    }
    const [, kind, name, bases = ''] = code.match(/^(?:async\s+)?(def|class)\s+(\w+)\s*(?:\(([^)]*)\))?/) ?? [];
    const scope = { kind, name, code, bases, marks, indent, body: '', outer: [...scopes] };
    scope.off = /\bskip/i.test(marks) || mentions(aliases, marks) || /^(?:if|while)\s+(?:False|0)\s*:/.test(code);
    const alias = code.match(/^(\w+)\s*=.*\bskip/i);
    if (alias) aliases.add(alias[1]);
    const functions = [...scopes, scope].filter((outer) => outer.kind === 'def');
    for (const outer of functions) outer.body += `${code}\n`;
    if (!functions.length && !/^(?:from|import)\b/.test(code) && !alias) scopes.findLast((outer) => outer.kind).body += `${code}\n`;
    all.push(scope);
    scopes.push(scope);
    marks = '';
  }
  return all;
};

const importsOf = (scopes) => scopes.flatMap(({ code }) => {
  const [, from, names] = code.match(/^(?:from\s+(\S+)\s+)?import\b\s*(.*)/) ?? [];
  return [...(names ?? '').matchAll(/([\w.*]+)(?:\s+as\s+(\w+))?/g)].map(([, name, local = name.split('.')[0]]) => ({ from, name, local }));
});

const skipNames = (scopes) => importsOf(scopes).filter(({ name }) => /skip/i.test(name)).map(({ local }) => local);

export const pythonImports = (path, text) => importsOf(pythonScopes(text).slice(1)).flatMap(({ from = '', name }) => {
  const [, dots, module] = from.match(/^(\.*)(.*)$/);
  const homes = dots ? [join(dirname(path), '../'.repeat(dots.length - 1))] : ['.', dirname(path)];
  const names = [module, [module, name].filter(Boolean).join('.')].filter(Boolean);
  return homes.flatMap((home) => names.map((dotted) => join(home, dotted.replaceAll('.', '/')))).flatMap((file) => [`${file}.py`, join(file, '__init__.py')]);
});

export const pythonInterferes = (text) => SKIP.test(mask(text, 'python')) || skipNames(pythonScopes(text).slice(1)).length > 0;

const casesOf = (imports, rebound) => {
  const genuine = new Map();
  const fits = ({ from, name }) => (from ? from === 'unittest' : /^unittest(?:\.|$)/.test(name));
  for (const { from, name, local } of imports.filter(fits)) {
    if (rebound(local) || imports.some((other) => (other.local === local || other.local === '*') && !fits(other))) continue;
    for (const kind of ['TestCase', 'IsolatedAsyncioTestCase']) {
      if (from ? name === kind : name === 'unittest' || local === 'unittest') genuine.set(from ? local : `${local}.${kind}`, { runs: true, loops: kind !== 'TestCase' });
    }
  }
  return genuine;
};

const bindings = (name, scopes) => scopes.filter(({ name: own, code }) => own === name
  || new RegExp(String.raw`^(?:(?:del|for|with)\b.*\b${name}\b|(?:[\w.]+\s*[,=]\s*)*${name}(?:\.\w+)?\s*(?:,.*)?(?::[^=]*)?=(?!=))`).test(code)).length;

export const python = (text) => {
  const [file, ...scopes] = pythonScopes(text);
  const ownerOf = (scope) => scope.outer.findLast((outer) => outer.kind);
  const owned = (owner) => scopes.filter((scope) => ownerOf(scope) === owner);
  const functions = scopes.filter((scope) => scope.kind === 'def');
  const skipping = new Set(skipNames(scopes));
  const skips = (body) => SKIP.test(body) || mentions(skipping, body);
  for (let size = -1; size !== skipping.size;) {
    size = skipping.size;
    for (const { name, body } of functions) if (!/^test/.test(name) && !HOOK.test(name) && skips(body)) skipping.add(name);
  }
  const module = owned(file);
  const imports = importsOf(module);
  const replaced = ({ code }) => REPLACED.test(code);
  const hooks = module.filter(({ kind, name }) => kind === 'def' && /^(?:setUp|tearDown)Module$/.test(name));
  if (mentions(['load_tests'], scopes.map(({ code }) => code).join('\n')) || module.some(replaced) || skips(file.body) || hooks.some(({ body }) => skips(body))) return [];
  const known = casesOf(imports, (name) => bindings(name, module) > 0);
  const issues = [];
  for (const scope of module.filter(({ kind }) => kind === 'class')) {
    const parents = scope.bases.split(',').map((base) => base.trim()).filter(Boolean).map((base) => known.get(base));
    const members = owned(scope);
    const methods = members.filter(({ kind }) => kind === 'def');
    const off = scope.off || skips(`${scope.marks}${scope.body}`) || parents.some((parent) => !parent || parent.off) || members.some(replaced)
      || bindings(scope.name, module) !== 1 || imports.some(({ local }) => local === scope.name || local === '*')
      || methods.some(({ name, body }) => RUNNER.test(name) || (HOOK.test(name) && skips(body)));
    const runs = parents.some((parent) => parent?.runs);
    const loops = parents.some((parent) => parent?.loops);
    known.set(scope.name, { runs, loops, off });
    if (!runs || off || scope.outer.at(-1) !== file) continue;
    for (const { name, code, body, marks, outer, off: skipped } of methods) {
      const issue = name.match(/^test_bug_(\d+)_\w/);
      const idle = /\byield\b/.test(body) || (/^async\b/.test(code) && !loops);
      if (issue && outer.at(-1) === scope && !skipped && !idle && !skips(`${marks}${body}`) && bindings(name, members) === 1) issues.push(Number(issue[1]));
    }
  }
  return issues;
};
