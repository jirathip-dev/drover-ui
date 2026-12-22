use super::Tone;
use std::collections::BTreeMap;
#[derive(Debug, PartialEq, Eq)]
pub struct Gate {
    pub name: String,
    pub status: String,
    pub time: String,
    pub tone: Tone,
}
#[derive(Default, Debug, PartialEq, Eq)]
pub struct GateReport {
    pub gates: Vec<Gate>,
    pub summary: String,
}
fn result(line: &str) -> Option<Gate> {
    let mut fields = line.split_whitespace();
    let status = fields.next()?;
    let tone = match status {
        "ok" | "cached" => Tone::Ok,
        "warn" => Tone::Warn,
        "skip" => Tone::Muted,
        s if s.chars().all(|c| c.is_ascii_uppercase()) => Tone::Bad,
        _ => return None,
    };
    let name = fields.next()?;
    let (first, second) = name.split_once('/')?;
    if first.is_empty() || second.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || "._-/".contains(c)) {
        return None;
    }
    let time = fields
        .next()
        .map(|v| v.trim_matches(['(', ')']))
        .filter(|v| {
            v.strip_suffix('s')
                .and_then(|n| n.parse::<f64>().ok())
                .is_some_and(|n| n.is_finite() && n >= 0.)
        })
        .unwrap_or_default();
    Some(Gate {
        name: name.to_owned(),
        status: status.to_owned(),
        time: time.to_owned(),
        tone,
    })
}
#[must_use]
pub fn parse(raw: &str) -> GateReport {
    let mut summary = String::new();
    let mut latest = BTreeMap::new();
    for line in raw.lines().map(str::trim) {
        if let Some(g) = result(line) {
            latest.insert(g.name.clone(), g);
        } else if let Some((count, text)) = line.split_once(' ')
            && count.parse::<usize>().is_ok()
            && (text.starts_with("gates passed") || text.starts_with("failed: "))
        {
            line.clone_into(&mut summary);
        }
    }
    if let Some((_, tail)) = summary.split_once("failed: ") {
        for name in tail
            .split(" · ")
            .next()
            .unwrap_or_default()
            .split(',')
            .map(str::trim)
            .filter(|n| !n.is_empty())
        {
            if let Some(g) = result(&format!("FAIL {name}")) {
                latest.insert(g.name.clone(), g);
            }
        }
    }
    let mut gates = latest.into_values().collect::<Vec<_>>();
    gates.sort_by_key(|v| (v.tone != Tone::Bad, v.status == "skip", v.status == "cached"));
    GateReport { gates, summary }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn retry_and_clipped_failure() {
        let r = parse(
            "FAIL rust/ui\nok rust/ui (3.0s)\nproject secrets/config\nskip rust/apple\ncached a/b\n1 failed: rust/tests · ran 3s",
        );
        assert_eq!(r.gates.len(), 4);
        assert_eq!(r.gates[0].name, "rust/tests");
        assert_eq!(r.gates[1].time, "3.0s");
        assert_eq!(r.gates[3].status, "skip");
    }
}
