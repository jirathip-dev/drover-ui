/// Supported syntax highlighting languages.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SyntaxLang {
    Rust,
    JavaScript,
    Swift,
    Python,
    Go,
    CStyle,
    Shell,
    Json,
    Toml,
    Yaml,
    Html,
    Css,
    Sql,
    Plain,
}

impl SyntaxLang {
    /// Detects language from a file path or markdown fence language tag.
    #[must_use]
    pub fn from_path_or_tag(input: &str) -> Self {
        let lower = input.trim().to_ascii_lowercase();
        let ext = lower
            .rsplit('/')
            .next()
            .and_then(|name| name.rsplit_once('.').map(|(_, e)| e))
            .unwrap_or(lower.as_str());
        match ext {
            "rs" | "rust" => Self::Rust,
            "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "javascript" | "typescript" => Self::JavaScript,
            "swift" => Self::Swift,
            "py" | "pyi" | "python" => Self::Python,
            "go" | "golang" => Self::Go,
            "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "m" | "mm" | "java" | "kt" | "cs" => Self::CStyle,
            "sh" | "bash" | "zsh" | "fish" | "shell" => Self::Shell,
            "json" | "jsonc" | "webmanifest" => Self::Json,
            "toml" => Self::Toml,
            "yml" | "yaml" => Self::Yaml,
            "html" | "htm" | "xml" | "svg" => Self::Html,
            "css" | "scss" => Self::Css,
            "sql" => Self::Sql,
            _ => Self::Plain,
        }
    }

    const fn line_comment_prefix(self) -> Option<&'static str> {
        match self {
            Self::Rust | Self::JavaScript | Self::Swift | Self::Go | Self::CStyle | Self::Css => Some("//"),
            Self::Python | Self::Shell | Self::Toml | Self::Yaml => Some("#"),
            Self::Sql => Some("--"),
            Self::Json | Self::Html | Self::Plain => None,
        }
    }
}

/// Semantic syntax token category.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokenKind {
    Plain,
    Keyword,
    Type,
    String,
    Comment,
    Number,
    Macro,
}

/// One highlighted UTF-8 byte range `[start, end)` within a line.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct HighlightSpan {
    pub start: usize,
    pub end: usize,
    pub kind: TokenKind,
}

/// Highlights a single line of code into sorted, non-overlapping byte spans.
#[must_use]
pub fn highlight_line(lang: SyntaxLang, line: &str) -> Vec<HighlightSpan> {
    if line.is_empty() || lang == SyntaxLang::Plain {
        return Vec::new();
    }
    let bytes = line.as_bytes();
    let mut spans = Vec::new();
    let mut i = 0;
    while i < bytes.len() {
        let (next, kind) = scan_next_token(lang, line, bytes, i);
        if let Some(k) = kind {
            push_span(&mut spans, i, next, k);
        }
        i = next;
    }
    spans
}

fn scan_next_token(lang: SyntaxLang, line: &str, bytes: &[u8], i: usize) -> (usize, Option<TokenKind>) {
    if lang
        .line_comment_prefix()
        .is_some_and(|p| line.get(i..).is_some_and(|s| s.starts_with(p)))
    {
        return (bytes.len(), Some(TokenKind::Comment));
    }
    if line.get(i..).is_some_and(|s| s.starts_with("/*")) {
        let end = line
            .get(i + 2..)
            .and_then(|s| s.find("*/").map(|p| i + 4 + p))
            .unwrap_or(bytes.len());
        return (end, Some(TokenKind::Comment));
    }
    let Some(&b) = bytes.get(i) else {
        return (bytes.len(), None);
    };
    scan_byte_token(lang, line, bytes, i, b)
}

fn scan_byte_token(lang: SyntaxLang, line: &str, bytes: &[u8], i: usize, b: u8) -> (usize, Option<TokenKind>) {
    if b == b'"' || (b == b'\'' && lang != SyntaxLang::Rust) || (b == b'`' && lang == SyntaxLang::JavaScript) {
        return (scan_string(bytes, i, b), Some(TokenKind::String));
    }
    if b == b'\'' && lang == SyntaxLang::Rust {
        let end = scan_rust_quote(bytes, i);
        let kind = if end > i + 1 && bytes.get(end - 1) == Some(&b'\'') {
            TokenKind::String
        } else {
            TokenKind::Type
        };
        return (end, Some(kind));
    }
    if b.is_ascii_digit() {
        return (scan_number(bytes, i), Some(TokenKind::Number));
    }
    if b == b'#'
        && lang == SyntaxLang::Rust
        && line
            .get(i..)
            .is_some_and(|s| s.starts_with("#[") || s.starts_with("#!["))
    {
        let end = line
            .get(i..)
            .and_then(|s| s.find(']').map(|p| i + p + 1))
            .unwrap_or(bytes.len());
        return (end, Some(TokenKind::Macro));
    }
    if b == b'@' && matches!(lang, SyntaxLang::Swift | SyntaxLang::Python | SyntaxLang::JavaScript) {
        return (scan_ident(bytes, i + 1), Some(TokenKind::Macro));
    }
    if is_ident_start(b) {
        let end = scan_ident(bytes, i);
        if lang == SyntaxLang::Rust && bytes.get(end) == Some(&b'!') {
            return (end + 1, Some(TokenKind::Macro));
        }
        return (end, classify_word(lang, line.get(i..end).unwrap_or("")));
    }
    (next_char_boundary(line, i), None)
}

fn push_span(spans: &mut Vec<HighlightSpan>, start: usize, end: usize, kind: TokenKind) {
    if end > start {
        spans.push(HighlightSpan { start, end, kind });
    }
}

fn next_char_boundary(s: &str, idx: usize) -> usize {
    s.get(idx..)
        .and_then(|tail| tail.chars().next())
        .map_or(s.len(), |c| idx + c.len_utf8())
}

const fn is_ident_start(b: u8) -> bool {
    b.is_ascii_alphabetic() || b == b'_'
}

const fn is_ident_continue(b: u8) -> bool {
    b.is_ascii_alphanumeric() || b == b'_'
}

fn scan_ident(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    while let Some(&b) = bytes.get(i) {
        if !is_ident_continue(b) {
            break;
        }
        i += 1;
    }
    i
}

fn scan_number(bytes: &[u8], start: usize) -> usize {
    let mut i = start;
    while let Some(&b) = bytes.get(i) {
        if !(b.is_ascii_hexdigit() || matches!(b, b'_' | b'.' | b'x' | b'X' | b'o' | b'b')) {
            break;
        }
        i += 1;
    }
    i
}

fn scan_string(bytes: &[u8], start: usize, quote: u8) -> usize {
    let mut i = start + 1;
    while let Some(&b) = bytes.get(i) {
        if b == b'\\' {
            i = (i + 2).min(bytes.len());
            continue;
        }
        if b == quote {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn scan_rust_quote(bytes: &[u8], start: usize) -> usize {
    if bytes.get(start + 1) == Some(&b'\\') {
        let mut i = start + 2;
        while let Some(&b) = bytes.get(i) {
            i += 1;
            if b == b'\'' {
                return i;
            }
        }
        return (start + 1).min(bytes.len());
    }
    if bytes.get(start + 2) == Some(&b'\'') {
        return start + 3;
    }
    scan_ident(bytes, start + 1)
}

fn classify_word(lang: SyntaxLang, word: &str) -> Option<TokenKind> {
    if is_keyword(lang, word) {
        return Some(TokenKind::Keyword);
    }
    if is_type_name(lang, word) {
        return Some(TokenKind::Type);
    }
    None
}

fn is_type_name(lang: SyntaxLang, word: &str) -> bool {
    let first_upper =
        word.bytes().next().is_some_and(|b| b.is_ascii_uppercase()) && word.bytes().any(|b| b.is_ascii_lowercase());
    match lang {
        SyntaxLang::Rust => {
            first_upper
                || matches!(
                    word,
                    "bool"
                        | "char"
                        | "str"
                        | "u8"
                        | "u16"
                        | "u32"
                        | "u64"
                        | "u128"
                        | "usize"
                        | "i8"
                        | "i16"
                        | "i32"
                        | "i64"
                        | "i128"
                        | "isize"
                        | "f32"
                        | "f64"
                )
        }
        SyntaxLang::Go => {
            first_upper
                || matches!(
                    word,
                    "bool"
                        | "byte"
                        | "error"
                        | "int"
                        | "int32"
                        | "int64"
                        | "rune"
                        | "string"
                        | "uint"
                        | "uint32"
                        | "uint64"
                        | "any"
                )
        }
        SyntaxLang::JavaScript | SyntaxLang::Swift | SyntaxLang::Python | SyntaxLang::CStyle => first_upper,
        _ => false,
    }
}

const RUST_KW: &[&str] = &[
    "as", "async", "await", "break", "const", "continue", "crate", "else", "enum", "extern", "false", "fn", "for",
    "if", "impl", "in", "let", "loop", "match", "mod", "move", "mut", "pub", "ref", "return", "self", "Self", "static",
    "struct", "super", "trait", "true", "type", "unsafe", "use", "where", "while",
];
const JS_KW: &[&str] = &[
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "const",
    "continue",
    "default",
    "delete",
    "do",
    "else",
    "export",
    "extends",
    "false",
    "finally",
    "for",
    "from",
    "function",
    "if",
    "import",
    "in",
    "instanceof",
    "interface",
    "let",
    "new",
    "null",
    "of",
    "return",
    "static",
    "super",
    "switch",
    "this",
    "throw",
    "true",
    "try",
    "type",
    "typeof",
    "undefined",
    "var",
    "void",
    "while",
    "yield",
];
const SWIFT_KW: &[&str] = &[
    "actor",
    "as",
    "async",
    "await",
    "break",
    "case",
    "catch",
    "class",
    "continue",
    "default",
    "defer",
    "do",
    "else",
    "enum",
    "extension",
    "false",
    "for",
    "func",
    "guard",
    "if",
    "import",
    "in",
    "init",
    "internal",
    "is",
    "let",
    "nil",
    "open",
    "private",
    "protocol",
    "public",
    "repeat",
    "return",
    "self",
    "Self",
    "some",
    "static",
    "struct",
    "switch",
    "throw",
    "throws",
    "true",
    "try",
    "typealias",
    "var",
    "where",
    "while",
];
const PY_KW: &[&str] = &[
    "and", "as", "assert", "async", "await", "break", "class", "continue", "def", "del", "elif", "else", "except",
    "False", "finally", "for", "from", "global", "if", "import", "in", "is", "lambda", "None", "nonlocal", "not", "or",
    "pass", "raise", "return", "True", "try", "while", "with", "yield",
];
const GO_KW: &[&str] = &[
    "break",
    "case",
    "chan",
    "const",
    "continue",
    "default",
    "defer",
    "else",
    "fallthrough",
    "false",
    "for",
    "func",
    "go",
    "goto",
    "if",
    "import",
    "interface",
    "map",
    "nil",
    "package",
    "range",
    "return",
    "select",
    "struct",
    "switch",
    "true",
    "type",
    "var",
];
const C_KW: &[&str] = &[
    "auto",
    "bool",
    "break",
    "case",
    "char",
    "class",
    "const",
    "continue",
    "default",
    "do",
    "double",
    "else",
    "enum",
    "extern",
    "false",
    "float",
    "for",
    "if",
    "inline",
    "int",
    "long",
    "namespace",
    "new",
    "nullptr",
    "private",
    "protected",
    "public",
    "return",
    "short",
    "signed",
    "sizeof",
    "static",
    "struct",
    "switch",
    "template",
    "this",
    "true",
    "typedef",
    "typename",
    "unsigned",
    "using",
    "virtual",
    "void",
    "volatile",
    "while",
];
const SH_KW: &[&str] = &[
    "case", "do", "done", "elif", "else", "esac", "export", "fi", "for", "function", "if", "in", "local", "return",
    "set", "then", "until", "while",
];
const SQL_KW: &[&str] = &[
    "SELECT", "FROM", "WHERE", "INSERT", "INTO", "UPDATE", "DELETE", "CREATE", "TABLE", "INDEX", "JOIN", "LEFT",
    "RIGHT", "INNER", "ON", "AND", "OR", "NOT", "NULL", "ORDER", "BY", "GROUP", "LIMIT", "AS", "VALUES", "SET",
    "PRIMARY", "KEY",
];

fn is_keyword(lang: SyntaxLang, word: &str) -> bool {
    match lang {
        SyntaxLang::Rust => RUST_KW.contains(&word),
        SyntaxLang::JavaScript => JS_KW.contains(&word),
        SyntaxLang::Swift => SWIFT_KW.contains(&word),
        SyntaxLang::Python => PY_KW.contains(&word),
        SyntaxLang::Go => GO_KW.contains(&word),
        SyntaxLang::CStyle => C_KW.contains(&word),
        SyntaxLang::Shell => SH_KW.contains(&word),
        SyntaxLang::Json | SyntaxLang::Toml | SyntaxLang::Yaml => {
            matches!(word, "true" | "false" | "null" | "yes" | "no")
        }
        SyntaxLang::Sql => SQL_KW.contains(&word.to_ascii_uppercase().as_str()),
        SyntaxLang::Html | SyntaxLang::Css | SyntaxLang::Plain => false,
    }
}
