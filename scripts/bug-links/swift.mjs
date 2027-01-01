import { blank, callArguments, closing, itemEnd, mask } from './mask.mjs';

const SWIFT_FUNC = /\s*(?:@\w+(?:\([^()]*\))?\s+|(?:public|package|internal|private|fileprivate|static|final|class|mutating|nonisolated)\s+)*func\s+(?:test_)?bug_(\d+)_\w/y;
const SWIFT_ALWAYS = /^(?:"|\.(?:tags|bug|timeLimit|serialized)\b)/;
const BOTH = { 'arch(arm64)': true, 'arch(x86_64)': false, 'canImport(Foundation)': true, 'canImport(SwiftUI)': true, 'canImport(Testing)': true };
const TARGETS = [
  { ...BOTH, 'os(macOS)': true, 'os(OSX)': true, 'canImport(AppKit)': true, 'canImport(UIKit)': false, 'targetEnvironment(simulator)': false },
  { ...BOTH, 'os(iOS)': true, 'canImport(AppKit)': false, 'canImport(UIKit)': true, 'targetEnvironment(simulator)': true },
];

const truth = (condition, target) => {
  const tokens = condition.match(/\w+\s*\([^()]*\)|\w+|&&|\|\||\S/g) ?? [];
  let broken = false;
  const one = () => {
    const token = (tokens.shift() ?? '').replace(/\s/g, '');
    if (token === '!') {
      const value = one();
      return value === undefined ? undefined : !value;
    }
    if (token === '(') {
      const inner = either();
      broken ||= tokens.shift() !== ')';
      return inner;
    }
    broken ||= !/^\w/.test(token);
    if (token.startsWith('os(')) return target[token] ?? false;
    return token.includes('(') ? target[token] : /^(?:true|DEBUG)$/.test(token);
  };
  const joined = (operator, decides, next) => () => {
    let value = next();
    while (tokens[0] === operator) {
      tokens.shift();
      const right = next();
      if (value === decides || right === decides) value = decides;
      else value = value === undefined || right === undefined ? undefined : !decides;
    }
    return value;
  };
  const both = joined('&&', false, one);
  const either = joined('||', true, both);
  const value = either();
  return broken || tokens.length ? undefined : value;
};

const compiledFor = (code, target) => {
  const branches = [];
  return code.split('\n').map((line) => {
    const [, word, condition] = line.match(/^\s*#(if|elseif|else|endif)\b\s*(.*?)\s*$/) ?? [];
    if (word === 'if') branches.push({ open: true });
    if (word === 'endif') branches.pop();
    else if (word && branches.length) {
      const branch = branches.at(-1);
      const value = word === 'else' || truth(condition, target);
      branch.shown = branch.open && value === true;
      branch.open &&= value === false;
    }
    return branches.every(({ shown }) => shown) ? line : ' '.repeat(line.length);
  }).join('\n');
};

const alwaysRuns = (code, open) => {
  const traits = callArguments(code, open).map(([from, to]) => code.slice(from, to));
  const cases = traits.findIndex((trait) => /^arguments\s*:/.test(trait));
  return (cases < 0 ? traits : traits.slice(0, cases)).every((trait) => SWIFT_ALWAYS.test(trait));
};

const testsIn = (compiled) => {
  let code = compiled;
  const suite = /@Suite\s*\(/g;
  for (let found = suite.exec(code); found; found = suite.exec(code)) {
    const open = suite.lastIndex - 1;
    if (alwaysRuns(code, open)) continue;
    const end = closing(code, open);
    const name = code.slice(end).match(/^[^{]*?\b(?:struct|class|actor|enum|extension)\s+(\w+)/)?.[1];
    code = blank(code, found.index, itemEnd(code, end));
    for (const more of code.matchAll(new RegExp(String.raw`\bextension\s+${name}\b`, 'g'))) code = blank(code, more.index, itemEnd(code, more.index));
  }
  return [...code.matchAll(/@Test\b(?:\s*(\())?/g)].flatMap((found) => {
    const at = found.index + found[0].length;
    if (found[1] && !alwaysRuns(code, at - 1)) return [];
    SWIFT_FUNC.lastIndex = found[1] ? closing(code, at - 1) : at;
    const named = SWIFT_FUNC.exec(code);
    if (!named || /\bTest\s*\.\s*cancel\b/.test(code.slice(named.index, itemEnd(code, SWIFT_FUNC.lastIndex)))) return [];
    return [Number(named[1])];
  });
};

export const swift = (text) => {
  const code = mask(text, 'swift');
  if (/\S[^\S\n]*#(?:if|elseif|else|endif)\b/.test(code)) return [];
  return [...new Set(TARGETS.flatMap((target) => testsIn(compiledFor(code, target))))];
};
