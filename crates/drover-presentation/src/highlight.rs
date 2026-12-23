#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SyntaxLang {
    Rust,
    JavaScript,
    Swift,
    Python,
    Go,
    CStyle,
    Shell,
    Data,
    Json,
    Html,
    Css,
    Sql,
    Plain,
}

impl SyntaxLang {
    pub(super) fn from_path_or_tag(input: &str) -> Self {
        let lower = input.trim().to_ascii_lowercase();
        let name = lower.rsplit('/').next().unwrap_or_default();
        match name.rsplit_once('.').map_or(lower.as_str(), |(_, ext)| ext) {
            "rs" | "rust" => Self::Rust,
            "js" | "mjs" | "cjs" | "jsx" | "ts" | "tsx" | "javascript" | "typescript" => Self::JavaScript,
            "swift" => Self::Swift,
            "py" | "pyi" | "python" => Self::Python,
            "go" | "golang" => Self::Go,
            "c" | "h" | "cc" | "cpp" | "cxx" | "hpp" | "m" | "mm" | "java" | "kt" | "cs" => Self::CStyle,
            "sh" | "bash" | "zsh" | "fish" | "shell" => Self::Shell,
            "json" | "jsonc" | "webmanifest" => Self::Json,
            "toml" | "yml" | "yaml" => Self::Data,
            "html" | "htm" | "xml" | "svg" => Self::Html,
            "css" | "scss" => Self::Css,
            "sql" => Self::Sql,
            _ => Self::Plain,
        }
    }

    const fn line_comment(self) -> Option<&'static str> {
        match self {
            Self::Rust | Self::JavaScript | Self::Swift | Self::Go | Self::CStyle | Self::Css => Some("//"),
            Self::Python | Self::Shell | Self::Data => Some("#"),
            Self::Sql => Some("--"),
            Self::Json | Self::Html | Self::Plain => None,
        }
    }

    const fn keywords(self) -> &'static str {
        match self {
            Self::Rust => {
                "as async await break const continue crate else enum extern false fn for if impl in let loop match mod
                 move mut pub ref return self Self static struct super trait true type unsafe use where while"
            }
            Self::JavaScript => {
                "async await break case catch class const continue default delete do else export extends false finally
                 for from function if import in instanceof interface let new null of return static super switch this
                 throw true try type typeof undefined var void while yield"
            }
            Self::Swift => {
                "actor as async await break case catch class continue default defer do else enum extension false for
                 func guard if import in init internal is let nil open private protocol public repeat return self Self
                 some static struct switch throw throws true try typealias var where while"
            }
            Self::Python => {
                "and as assert async await break class continue def del elif else except False finally for from global
                 if import in is lambda None nonlocal not or pass raise return True try while with yield"
            }
            Self::Go => {
                "break case chan const continue default defer else fallthrough false for func go goto if import
                 interface map nil package range return select struct switch true type var"
            }
            Self::CStyle => {
                "auto bool break case char class const continue default do double else enum extern false float for if
                 inline int long namespace new nullptr private protected public return short signed sizeof static
                 struct switch template this true typedef typename unsigned using virtual void volatile while"
            }
            Self::Shell => "case do done elif else esac export fi for function if in local return set then until while",
            Self::Sql => {
                "SELECT FROM WHERE INSERT INTO UPDATE DELETE CREATE TABLE INDEX JOIN LEFT RIGHT INNER ON AND OR NOT
                 NULL ORDER BY GROUP LIMIT AS VALUES SET PRIMARY KEY"
            }
            Self::Json | Self::Data => "true false null yes no",
            Self::Html | Self::Css | Self::Plain => "",
        }
    }

    const fn types(self) -> Option<&'static str> {
        match self {
            Self::Rust => Some("bool char str u8 u16 u32 u64 u128 usize i8 i16 i32 i64 i128 isize f32 f64"),
            Self::Go => Some("bool byte error int int32 int64 rune string uint uint32 uint64 any"),
            Self::JavaScript | Self::Swift | Self::Python | Self::CStyle => Some(""),
            _ => None,
        }
    }

    fn word_ink(self, word: &str) -> Option<&'static str> {
        let listed = |words: &str, word: &str| words.split_whitespace().any(|w| w == word);
        let capitalized =
            word.starts_with(|c: char| c.is_ascii_uppercase()) && word.contains(|c: char| c.is_ascii_lowercase());
        if listed(self.keywords(), word) || (self == Self::Sql && listed(self.keywords(), &word.to_ascii_uppercase())) {
            return Some("keyword");
        }
        self.types()
            .filter(|types| capitalized || listed(types, word))
            .map(|_| "type")
    }
}

pub(super) fn highlight_line(lang: SyntaxLang, line: &str) -> Vec<(&str, &'static str)> {
    let mut pieces = Vec::new();
    let mut rest = line;
    let mut plain = 0;
    while lang != SyntaxLang::Plain
        && let Some(first) = rest[plain..].chars().next()
    {
        let (len, ink) = next_token(lang, &rest[plain..], first);
        let Some(ink) = ink else {
            plain += len;
            continue;
        };
        let (before, token) = rest.split_at(plain);
        let (token, after) = token.split_at(len);
        pieces.extend([(before, "plain"), (token, ink)]);
        (rest, plain) = (after, 0);
    }
    pieces.push((rest, "plain"));
    pieces.retain(|(text, _)| !text.is_empty());
    pieces
}

fn next_token(lang: SyntaxLang, rest: &str, first: char) -> (usize, Option<&'static str>) {
    let is_rust = lang == SyntaxLang::Rust;
    let through = |from: usize, close: &str| {
        let end = rest[from..].find(close).map(|at| from + at + close.len());
        end.unwrap_or(rest.len())
    };
    let run = |from: usize, keep: fn(char) -> bool| rest[from..].find(|c| !keep(c)).map_or(rest.len(), |n| from + n);
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let (len, ink) = match first {
        _ if lang.line_comment().is_some_and(|prefix| rest.starts_with(prefix)) => (rest.len(), "comment"),
        '/' if rest.starts_with("/*") => (through(2, "*/"), "comment"),
        '\'' if is_rust => match rest.strip_prefix("'\\").map(|escape| escape.find('\'')) {
            Some(Some(end)) => (end + 3, "string"),
            Some(None) => (1, "type"),
            None if rest.as_bytes().get(2) == Some(&b'\'') => (3, "string"),
            None => (run(1, is_word), "type"),
        },
        '"' | '\'' => (string_len(rest, first), "string"),
        '`' if lang == SyntaxLang::JavaScript => (string_len(rest, first), "string"),
        '0'..='9' => {
            let is_number = |c: char| c.is_ascii_hexdigit() || "_.xXo".contains(c);
            (run(1, is_number), "number")
        }
        '#' if is_rust && (rest.starts_with("#[") || rest.starts_with("#![")) => (through(0, "]"), "macro"),
        '@' if matches!(lang, SyntaxLang::Swift | SyntaxLang::Python | SyntaxLang::JavaScript) => {
            (run(1, is_word), "macro")
        }
        c if is_word(c) => {
            let (word, after) = rest.split_at(run(1, is_word));
            if !is_rust || !after.starts_with('!') {
                return (word.len(), lang.word_ink(word));
            }
            (word.len() + 1, "macro")
        }
        c => return (c.len_utf8(), None),
    };
    (len, Some(ink))
}

fn string_len(rest: &str, quote: char) -> usize {
    let mut escaped = false;
    let end = rest.char_indices().skip(1).find(|(_, c)| {
        let closes = !escaped && *c == quote;
        escaped = !escaped && *c == '\\';
        closes
    });
    end.map_or(rest.len(), |(at, _)| at + 1)
}
