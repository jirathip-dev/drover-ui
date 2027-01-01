use std::collections::BTreeMap;
use std::iter;

use drover_ffi::calls::{BOUNDARY, CALLS, REQUESTS, TRIES};
use drover_ffi::wire::{Call, Part, Shape};

const RUNTIME: &str = include_str!("wire.swift");

pub fn source() -> String {
    let mut types = BTreeMap::new();
    let calls = [CALLS, TRIES, REQUESTS].concat();
    let parts = calls.iter().flat_map(|call| call.takes).map(|part| part.shape);
    for shape in BOUNDARY
        .iter()
        .copied()
        .chain(parts)
        .chain(calls.iter().map(|call| call.gives))
    {
        declare(shape, &mut types);
    }
    let types: String = types.into_values().collect();
    let shared = functions(CALLS, "", "try! askShared") + &functions(TRIES, " throws", "try askShared");
    let requests = functions(REQUESTS, " async throws", "try await ask");
    format!("{RUNTIME}{types}{shared}\nextension DroverFfiClient {{{requests}}}\n")
}

fn functions(calls: &[Call], effects: &str, ask: &str) -> String {
    let each = calls.iter().map(|call| {
        let takes = joined(call.takes.iter().map(typed), ", ");
        let raw = format!("\"{}\"", call.name);
        let sent = joined(
            iter::once(raw).chain(call.takes.iter().map(|part| camel(part.name))),
            ", ",
        );
        let (gives, kept) = match call.gives {
            Shape::Plain("Nothing") => (String::new(), "let _: Nothing = "),
            shape => (format!(" -> {}", swift_type(shape)), ""),
        };
        let name = camel(call.name);
        format!("\npublic func {name}({takes}){effects}{gives} {{\n    {kept}{ask}({sent})\n}}\n")
    });
    each.collect()
}

fn declare(shape: &Shape, types: &mut BTreeMap<&'static str, String>) {
    let (name, code, parts): (_, _, Vec<&Part>) = match shape {
        Shape::Plain(_) => return,
        Shape::List(item) | Shape::Maybe(item) => return declare(item, types),
        Shape::Record { name, fields } => (*name, record(name, fields), fields.iter().collect()),
        Shape::Names { name, cases } => (*name, names(name, cases), Vec::new()),
        Shape::Choice { name, cases } => {
            let parts = cases.iter().flat_map(|(_, parts)| *parts).collect();
            (*name, choice(name, cases), parts)
        }
    };
    if types.insert(name, code).is_none() {
        for part in parts {
            declare(part.shape, types);
        }
    }
}

fn swift_type(shape: &Shape) -> String {
    match shape {
        Shape::Plain(name) | Shape::Record { name, .. } | Shape::Names { name, .. } | Shape::Choice { name, .. } => {
            (*name).to_owned()
        }
        Shape::List(item) => format!("[{}]", swift_type(item)),
        Shape::Maybe(item) => format!("{}?", swift_type(item)),
    }
}

fn camel(name: &str) -> String {
    let mut words = name.split('_');
    let first = words.next().unwrap_or_default().to_owned();
    words.fold(first, |done, word| {
        let (head, rest) = word.split_at(word.len().min(1));
        done + &head.to_uppercase() + rest
    })
}

fn case(name: &str) -> String {
    let (head, rest) = name.split_at(name.len().min(1));
    head.to_lowercase() + rest
}

fn typed(part: &Part) -> String {
    let kind = swift_type(part.shape);
    let default = match part.default {
        Some("None") => " = nil".to_owned(),
        Some(value) => format!(" = {value}"),
        None => String::new(),
    };
    if part.name.is_empty() {
        return kind;
    }
    format!("{}: {kind}{default}", camel(part.name))
}

fn read(shape: &Shape) -> String {
    match shape {
        Shape::Maybe(item) => format!("try row.decodeIfPresent({}.self)", swift_type(item)),
        _ => format!("try row.decode({}.self)", swift_type(shape)),
    }
}

fn joined(items: impl IntoIterator<Item = String>, between: &str) -> String {
    items.into_iter().collect::<Vec<_>>().join(between)
}

fn record(name: &str, fields: &[Part]) -> String {
    let each = |line: &dyn Fn(String, &Part) -> String, between: &str| {
        joined(fields.iter().map(|part| line(camel(part.name), part)), between)
    };
    let fields_of = joined(
        fields
            .iter()
            .map(|part| format!("public var {}: {}", camel(part.name), swift_type(part.shape))),
        "\n    ",
    );
    let takes = joined(fields.iter().map(typed), ", ");
    let sets = each(&|field, _| format!("self.{field} = {field}"), "\n        ");
    let reads = each(
        &|field, part| format!("self.{field} = {}", read(part.shape)),
        "\n        ",
    );
    let writes = each(&|field, _| format!("wireItem(self.{field}, &out)"), "\n            ");
    format!(
        "
public struct {name}: Equatable, Hashable, WireValue, Decodable, Sendable {{
    {fields_of}

    public init({takes}) {{
        {sets}
    }}

    public init(from decoder: any Decoder) throws {{
        var row = try decoder.unkeyedContainer()
        {reads}
    }}

    func put(_ out: inout [UInt8]) {{
        wireRow(&out) {{ out in
            {writes}
        }}
    }}
}}
"
    )
}

fn names(name: &str, cases: &[&str]) -> String {
    let cases = joined(
        cases.iter().map(|raw| format!("case {} = \"{raw}\"", case(raw))),
        "\n    ",
    );
    format!("\npublic enum {name}: String, WireValue, Decodable, Sendable {{\n    {cases}\n}}\n")
}

fn choice(name: &str, cases: &[(&str, &[Part])]) -> String {
    let listed = |parts: &[Part], item: &dyn Fn(usize, &Part) -> String| {
        let items = joined(parts.iter().enumerate().map(|(at, part)| item(at, part)), ", ");
        if items.is_empty() { items } else { format!("({items})") }
    };
    let declared = cases
        .iter()
        .map(|(raw, parts)| format!("case {}{}", case(raw), listed(parts, &|_, part| typed(part))));
    let reads = cases.iter().map(|(raw, parts)| {
        let parts = listed(parts, &|_, part| {
            let label = if part.name.is_empty() {
                String::new()
            } else {
                format!("{}: ", camel(part.name))
            };
            label + &read(part.shape)
        });
        format!("case \"{raw}\": self = .{}{parts}", case(raw))
    });
    let writes = cases.iter().map(|(raw, parts)| {
        let bound = listed(parts, &|at, _| format!("let part{at}"));
        let each = (0..parts.len()).map(|at| format!("wireItem(part{at}, &out)"));
        let name = format!("wireItem(\"{raw}\", &out)");
        format!(
            "case .{}{bound}:
                {}",
            case(raw),
            joined(
                iter::once(name).chain(each),
                "
                "
            )
        )
    });
    let (declared, reads, writes) = (
        joined(declared, "\n    "),
        joined(reads, "\n        "),
        joined(writes, "\n            "),
    );
    format!(
        "
public enum {name}: Equatable, Hashable, WireValue, Decodable, Sendable {{
    {declared}

    public init(from decoder: any Decoder) throws {{
        var row = try decoder.unkeyedContainer()
        switch try row.decode(String.self) {{
        {reads}
        case let other: throw WireRefused(reason: \"{name} has no case \\(other)\")
        }}
    }}

    func put(_ out: inout [UInt8]) {{
        wireRow(&out) {{ out in
            switch self {{
            {writes}
            }}
        }}
    }}
}}
"
    )
}
