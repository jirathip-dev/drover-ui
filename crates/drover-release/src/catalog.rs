use serde_json::Value;

const WANTED: [(&str, &str); 2] = [
    ("NSAppearanceNameAqua", "AppIcon_Assets/light"),
    ("NSAppearanceNameDarkAqua", "AppIcon_Assets/dark"),
];

fn layers<'a>(rows: &'a [Value], appearance: &str) -> Vec<&'a str> {
    let group = rows
        .iter()
        .rfind(|row| row["AssetType"] == "IconGroup" && row["Appearance"] == appearance);
    let layers = group.and_then(|group| group["Layers"].as_array());
    let names = layers.into_iter().flatten().filter_map(|layer| layer["Name"].as_str());
    names.collect()
}

pub(crate) fn check_catalog(info: &str) -> Result<(), String> {
    let report: Vec<Value> =
        serde_json::from_str(info).map_err(|err| format!("the compiled AppIcon has no readable report: {err}"))?;
    let rows = report.get(1..).unwrap_or_default();
    let missing: Vec<String> = WANTED
        .into_iter()
        .map(|(appearance, artwork)| (appearance, artwork, layers(rows, appearance)))
        .filter(|(_, artwork, shown)| !shown.contains(artwork))
        .map(|(appearance, artwork, shown)| format!("{appearance} -> {shown:?} (want {artwork})"))
        .collect();
    if missing.is_empty() {
        return Ok(());
    }
    Err(format!(
        "compiled AppIcon is missing an appearance: {}",
        missing.join("; ")
    ))
}
