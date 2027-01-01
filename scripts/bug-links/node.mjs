import { dirname, join } from 'node:path';

import { blank, callArguments, closing, mask } from './mask.mjs';

const CALL = /(\w+)\s*(\()?/y;
const MODULE = /\bimport\s+([^;'"]*?)\s*from\s*(['"])node:test\2|\b(?:const|let|var)\s+([^;='"]*?)\s*=\s*require\s*\(\s*(['"])node:test\4\s*\)/g;
const MENTION = /(['"`])node:test\1/g;
const LOCAL = /(['"`])(\.{1,2}\/[^'"`]+)\1/g;
const OPTION = /^(?:(['"]?)(?:timeout|concurrency|signal|plan|only)\1\s*(?::|$)|(['"]?)(?:skip|todo)\2\s*:\s*false\s*$)/;
const TESTS = /^(?:test|it|describe|suite)$/;
const HOOK = /^(?:before|after)(?:Each)?$/;
const HARMLESS = /^(?:run|mock|snapshot|assert)$/;
const METHODS = /^(?:skip|todo|only)$/;
const SKIPS = /\b(?:skip|todo)\b/;
const CONTINUES = /^(?:await|case|const|default|delete|do|else|export|extends|import|in|instanceof|let|new|return|throw|typeof|var|void|yield)$/;
const CONTROLS = /(?<![.\w$])(?:if|for|while|with|for\s+await)\s*$/;

const opening = (code, from, outside = 0) => {
  let depth = outside;
  for (let i = from; i >= 0; i -= 1) {
    if (')]}'.includes(code[i])) depth += 1;
    else if ('([{'.includes(code[i])) depth -= 1;
    if (depth === 0) return i;
  }
  return 0;
};

const startsStatement = (code, from, at) => {
  const before = code.slice(from, at).replace(/(?<![.\w$])await\s*$/, '');
  const head = before.trimEnd();
  if (!head || /[;}]$/.test(head)) return true;
  if (!before.slice(head.length).includes('\n')) return false;
  const word = head.match(/(?<![.\w$])[a-z]+$/);
  if (word) return !CONTINUES.test(word[0]);
  if (!head.endsWith(')')) return /(?:[\p{ID_Continue}$\]"]|\+\+|--)$/u.test(head);
  const control = head.slice(0, opening(head, head.length - 1));
  if (!CONTROLS.test(control)) return true;
  const loop = control.match(/^([\s\S]*\})\s*while\s*$/)?.[1];
  return loop !== undefined && /(?<![.\w$])do\s*$/.test(loop.slice(0, opening(loop, loop.length - 1)));
};

const word = (name) => String.raw`(?<![\w$])(?<!(?<!\.\.)\.)${name.replaceAll('$', '\\$')}(?![\w$])`;

const functionAt = (code, from, to) => {
  const [head, classic] = code.slice(from, to).match(/^(?:async\b\s*)?(function\b\s*(?:[\w$]+\s*)?)?/);
  const start = from + head.length;
  const single = !classic && code.slice(start, to).match(/^[\w$]+(?=\s*=>)/);
  if (!single && code[start] !== '(') return undefined;
  const params = single ? [[start, start + single[0].length]] : callArguments(code, start);
  const after = single ? start + single[0].length : closing(code, start);
  const arrow = code.slice(after, to).match(classic ? /^\s*(?=\{)/ : /^\s*=>\s*/);
  if (!arrow) return undefined;
  const begin = after + arrow[0].length;
  const end = code[begin] === '{' ? closing(code, begin) : to;
  return { classic, params, begin, end };
};

const endOfValue = (code, from) => {
  for (let i = from; i < code.length; i += 1) {
    if (/[;,]/.test(code[i])) return i;
    if ('([{'.includes(code[i])) i = closing(code, i) - 1;
    else if (code[i] === '\n') {
      const next = i + code.slice(i).search(/\S|$/);
      if (/^(?!in(?:stanceof)?\b)[\w$"{]/.test(code.slice(next)) && startsStatement(code, from, next)) return i;
    }
  }
  return code.length;
};

const definitionOf = (code, name) => {
  const bound = [...code.matchAll(new RegExp(String.raw`\b(?:function|class)\s+${word(name)}|${word(name)}\s*=(?![=>])`, 'g'))];
  if (bound.length !== 1) return undefined;
  const [{ index, 0: found }] = bound;
  if (/^function\s/.test(found)) return [index, code.length];
  if (!/\bconst\s+$/.test(code.slice(0, index))) return undefined;
  const from = index + found.length + code.slice(index + found.length).search(/\S|$/);
  return [from, endOfValue(code, from)];
};

const inTemplate = (text, pattern) => new RegExp(`\`[^\`]*\\$\\{[^\`]*${pattern}`).test(text);

const maySkip = (code, text, [from, to], position = 0, seen = []) => {
  const name = code.slice(from, to).trim();
  if (/^[\w$]+$/.test(name)) {
    const visit = `${name} ${position}`;
    if (seen.includes(visit)) return false;
    const definition = definitionOf(code, name);
    return !definition || maySkip(code, text, definition, position, [...seen, visit]);
  }
  const found = functionAt(code, from, to);
  if (!found) return true;
  const own = String.raw`\b(?:this|arguments)\b`;
  if (found.classic && (new RegExp(own).test(code.slice(from, found.end)) || inTemplate(text.slice(from, found.end), own))) return true;
  const params = found.params.slice(0, position + 1).map((range) => code.slice(...range).trim());
  if (params.some((param) => param.startsWith('...'))) return true;
  const context = params[position];
  if (!context) return false;
  const [start, after] = found.params[position];
  if (context.startsWith('{')) return /\.\.\.|\[/.test(context) || SKIPS.test(text.slice(start, after));
  if (!/^[\w$]+$/.test(context) || inTemplate(text.slice(after, found.end), word(context))) return true;
  return [...code.slice(after, found.end).matchAll(new RegExp(word(context), 'g'))].some(({ index }) => {
    const at = after + index;
    const member = code.slice(at + context.length, found.end).match(/^\s*\??\.\s*([\w$]+)/);
    if (member) return SKIPS.test(member[1]);
    const open = opening(code, at - 1, 1);
    const callee = code.slice(0, open).match(/(?<![.\w$])(?<!\bnew\s+)[\w$]+$/)?.[0];
    const passed = callArguments(code, open).findIndex((range) => code.slice(...range).trim() === context);
    return code[open] !== '(' || !callee || passed < 0 || maySkip(code, text, [open - callee.length, open], passed, seen);
  });
};

const runs = (code, text, parts) => {
  const options = parts.slice(1, -1);
  const known = ([from]) => code[from] === '{' && callArguments(code, from).every((option) => OPTION.test(text.slice(...option).trim()));
  return parts.length > 1 && options.every(known) && !maySkip(code, text, parts.at(-1));
};

const clausesOf = (code, text) => [...text.matchAll(MODULE)].filter((found) => /^(?:import|const|let|var)\b/.test(code.slice(found.index)));

const namesIn = (clauses) => {
  const names = new Map();
  for (const found of clauses) {
    const clause = found[1] ?? found[3];
    const whole = clause.match(/^[\w$]+/);
    if (whole) names.set(whole[0], 'test');
    for (const [, name, local = name] of (clause.match(/\{([^}]*)\}/)?.[1] ?? '').matchAll(/(\w+)(?:\s*(?:\bas\b|:)\s*(\w+))?/g)) names.set(local, name === 'default' ? 'test' : name);
  }
  return names;
};

const usesHold = (code, text, [name, kind]) => [...code.matchAll(new RegExp(word(name), 'g'))].every(({ index }) => {
  if (/[{,]\s*$/.test(code.slice(0, index)) && /^\s*:/.test(code.slice(index + name.length))) return true;
  const [use, member] = code.slice(index + name.length).match(/^\s*(?:\.\s*(\w+)\s*)?/);
  const open = index + name.length + use.length;
  const called = TESTS.test(kind) && member ? member : kind;
  if (code[open] !== '(') return false;
  if (!HOOK.test(called)) return TESTS.test(called) || METHODS.test(called);
  const [hook] = callArguments(code, open);
  return hook !== undefined && !SKIPS.test(text.slice(open, closing(code, open))) && !maySkip(code, text, hook);
});

const mentions = (code, text) => [...text.matchAll(MENTION)].filter(({ index }) => code[index] === '"').length;

export const nodeImports = (path, text) => [...text.matchAll(LOCAL)]
  .flatMap(([, , name]) => ['', '.js', '.cjs', '.mjs', '/index.js'].map((end) => join(dirname(path), name + end)));

export const nodeInterferes = (text) => mentions(mask(text, 'js'), text) > 0;

const established = (code, text, clauses, names) => {
  if (code.includes('\\') || mentions(code, text) !== clauses.length || clauses.some(([clause]) => clause.includes('*'))) return false;
  const body = clauses.reduce((rest, { index, 0: clause }) => blank(rest, index, index + clause.length), code);
  return [...names].every((entry) => HARMLESS.test(entry[1]) || usesHold(body, text, entry));
};

export const node = (text) => {
  const code = mask(text, 'js');
  const clauses = clausesOf(code, text);
  const names = namesIn(clauses);
  if (!established(code, text, clauses, names)) return [];
  const walk = (from, to) => {
    const issues = [];
    for (let i = from; i < to; i += 1) {
      if ('([{'.includes(code[i])) i = closing(code, i) - 1;
      CALL.lastIndex = i;
      const call = CALL.exec(code);
      if (!call) continue;
      i += call[1].length - 1;
      if (/^(?:return|throw)$/.test(call[1]) && !/[.$]/.test(code[call.index - 1] ?? '')) break;
      const kind = names.get(call[1]);
      if (!call[2] || !kind) continue;
      const open = call.index + call[0].length - 1;
      if (!TESTS.test(kind) || !startsStatement(code, from, call.index)) continue;
      const parts = callArguments(code, open);
      if (!runs(code, text, parts)) continue;
      if (/^(?:test|it)$/.test(kind)) {
        const named = text.slice(parts[0][0]).match(/^['"`]bug_(\d+)_\w/);
        if (named) issues.push(Number(named[1]));
      } else {
        const body = functionAt(code, ...parts.at(-1));
        if (code[body?.begin] === '{') issues.push(...walk(body.begin + 1, body.end - 1));
      }
    }
    return issues;
  };
  return walk(0, code.length);
};

