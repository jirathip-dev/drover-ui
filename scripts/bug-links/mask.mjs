const BEFORE_REGEX = {
  js: /(?:^|[(,=:;[!&|?{+*%~^<>-]|\b(?:return|typeof|case|in|of|delete|void|throw|new|else|do|await|yield))\s*$/,
  swift: /(?:^|[(,=:[{])\s*$/,
};
const COMMENT = { rust: '//', swift: '//', js: '//', python: '#' };
const NESTED_COMMENTS = new Set(['rust', 'swift']);
const OPENERS = {
  rust: [/(?<!\w)[bc]?r(#*)"/y, /(?<!\w)[bc]?"/y],
  swift: [/(#*)"""/y, /(#*)"/y],
  js: [/['"`]/y],
  python: [/"""|'''|["']/y],
};

const matchAt = (pattern, text, at) => {
  pattern.lastIndex = at;
  return pattern.exec(text);
};

const commentEnd = (text, at, nested) => {
  let depth = 0;
  for (let i = at; i < text.length; i += 1) {
    const pair = text.slice(i, i + 2);
    if (pair === '/*' && (nested || depth === 0)) depth += 1;
    else if (pair === '*/') depth -= 1;
    else continue;
    i += 1;
    if (depth === 0) return i + 1;
  }
  return text.length;
};

const stringEnd = (text, at, language) => {
  for (const [kind, opener] of OPENERS[language].entries()) {
    const found = matchAt(opener, text, at);
    if (!found) continue;
    const hashes = found[1] ?? '';
    const quote = language === 'rust' ? '"' : found[0].slice(hashes.length);
    const close = quote + hashes;
    const raw = language === 'rust' && kind === 0;
    const escape = `\\${hashes}`;
    const manyLines = language === 'rust' || quote.length === 3 || quote === '`';
    let i = at + found[0].length;
    while (i < text.length) {
      if (text.startsWith(close, i)) return i + close.length;
      if (!manyLines && text[i] === '\n') return i;
      if (!raw && text.startsWith(escape, i)) {
        i += escape.length;
        if (language === 'swift' && text[i] === '(') i += scan(text, i + 1, language, true).length + 1;
        i += 1;
      } else if (quote === '`' && text.startsWith('${', i)) {
        i += scan(text, i + 2, language, true).length + 3;
      } else i += 1;
    }
    return text.length;
  }
  return at;
};

const literalEnd = (text, at, language, before) => {
  if (language === 'rust') {
    const char = matchAt(/b?'(?:\\(?:u\{[^}]*\}|x..|.)|[^\\'])'/uy, text, at);
    if (char) return at + char[0].length;
  }
  if (language === 'swift' && text.startsWith('#/', at)) {
    const end = text.indexOf('/#', at + 2);
    return end < 0 ? text.length : end + 2;
  }
  if (text[at] === '/' && BEFORE_REGEX[language]?.test(before.slice(-200))) {
    const regex = matchAt(/\/(?![\s*/])(?:\\.|\[(?:\\.|[^\]\\\n])*\]|[^/\\[\n])+\/\w*/y, text, at);
    if (regex) return at + regex[0].length;
  }
  return stringEnd(text, at, language);
};

function scan(text, start, language, inside) {
  let out = '';
  let depth = 0;
  for (let at = start; at < text.length; at = start + out.length) {
    if (text.startsWith(COMMENT[language], at)) {
      const end = text.indexOf('\n', at);
      out += ' '.repeat((end < 0 ? text.length : end) - at);
      continue;
    }
    if (language !== 'python' && text.startsWith('/*', at)) {
      out += text.slice(at, commentEnd(text, at, NESTED_COMMENTS.has(language))).replace(/[^\n]/g, ' ');
      continue;
    }
    const end = Math.min(literalEnd(text, at, language, out), text.length);
    if (end > at) {
      out += `"${' '.repeat(Math.max(end - at - 2, 0))}"`.slice(0, end - at);
      continue;
    }
    if (inside && '([{'.includes(text[at])) depth += 1;
    if (inside && ')]}'.includes(text[at])) {
      if (depth === 0) return out;
      depth -= 1;
    }
    out += text[at];
  }
  return out;
}

export const mask = (text, language) => scan(text, 0, language, false);

export const closing = (masked, open) => {
  let depth = 0;
  for (let i = open; i < masked.length; i += 1) {
    if ('([{'.includes(masked[i])) depth += 1;
    else if (')]}'.includes(masked[i])) {
      depth -= 1;
      if (depth === 0) return i + 1;
    }
  }
  return masked.length;
};

export const blank = (masked, from, to) => masked.slice(0, from) + masked.slice(from, to).replace(/[^\n]/g, ' ') + masked.slice(to);

export const callArguments = (masked, open) => {
  const end = closing(masked, open);
  const parts = [];
  let from = open + 1;
  for (let i = from; i < end; i += 1) {
    if ('([{'.includes(masked[i])) i = closing(masked, i) - 1;
    else if (masked[i] === ',' || i === end - 1) {
      if (masked.slice(from, i).trim()) parts.push([from + masked.slice(from, i).search(/\S/), i]);
      from = i + 1;
    }
  }
  return parts;
};

export const itemEnd = (masked, from) => {
  for (let i = from; i < masked.length; i += 1) {
    if (masked[i] === ';') return i + 1;
    if (masked[i] === '{') return closing(masked, i);
    if ('(['.includes(masked[i])) i = closing(masked, i) - 1;
  }
  return masked.length;
};
