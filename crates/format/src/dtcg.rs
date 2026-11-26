//! Design tokens in the W3C Design Tokens Community Group format (DTCG, `.tokens.json`), the
//! format design tools export one collection mode per file in: groups nest tokens, a token is an
//! object with `$value` (and `$type`, given on it or inherited from a group), and `{group.token}`
//! points at another token. [`read_tokens`] turns one such file into one collection with one mode,
//! in the shape [`crate::rest::read_variables`] returns, so `variable.import` merges it the same
//! way: by collection, mode and variable name, so a second mode's file adds that mode.
//!
//! Only types a variable can hold are read: colours, numbers (`number`, `dimension` in px or rem,
//! `duration`, `fontWeight`), strings (`string`, `fontFamily`) and booleans. Composite tokens
//! (shadows, typography, borders, gradients…) are skipped with a warning.

use std::collections::BTreeMap;

use figcraft_doc::color::Color;
use figcraft_doc::{CODE_PLATFORMS, Collection, Mode, Variable, VariableType, VariableValue, Variables, normalize_scopes};
use serde_json::{Map, Value};

/// Deepest group nesting read.
const MAX_DEPTH: usize = 32;
/// Most tokens read from one file.
const MAX_TOKENS: usize = 100_000;
/// Longest name segment, string value and description kept (characters).
const MAX_NAME: usize = 256;
const MAX_STRING: usize = 10_000;
/// The size of 1rem in px when a dimension is given in rem (the browsers' default font size).
const REM_PX: f64 = 16.0;
/// Most aliases followed through to find an alias token's type.
const MAX_ALIAS_HOPS: usize = 64;

/// Whether `v` reads as a design tokens file: an object holding a token (`$value`) somewhere in its
/// groups, and not a local variables JSON.
pub fn is_tokens(v: &Value) -> bool {
    fn any_token(v: &Value, depth: usize) -> bool {
        let Some(map) = v.as_object() else { return false };
        if map.contains_key("$value") {
            return true;
        }
        depth < MAX_DEPTH && map.iter().filter(|(k, _)| !k.starts_with('$')).any(|(_, c)| any_token(c, depth + 1))
    }
    v.is_object() && !crate::rest::is_variables_json(v) && any_token(v, 0)
}

/// The collection named `collection` with the one mode `mode`, holding a variable per token of `v`
/// (named by its group path joined with `/`), with the warnings about what was skipped; None when
/// `v` isn't a design tokens file.
pub fn read_tokens(v: &Value, collection: &str, mode: &str) -> Option<(Variables, Vec<String>)> {
    if !is_tokens(v) {
        return None;
    }
    let mut r = Reader::default();
    r.walk(v, &[], None, 0);
    r.finish(collection, mode)
}

/// A token as found: its path, inherited or own type, raw value and metadata.
struct Raw<'v> {
    name: String,
    kind: Option<&'v str>,
    value: &'v Value,
    token: &'v Map<String, Value>,
}

#[derive(Default)]
struct Reader<'v> {
    raw: Vec<Raw<'v>>,
    warnings: Warnings,
}

/// Warnings counted by reason, so a file with many skipped tokens says so once per reason.
#[derive(Default)]
struct Warnings(BTreeMap<String, usize>);

impl Warnings {
    fn add(&mut self, why: impl Into<String>) {
        *self.0.entry(why.into()).or_default() += 1;
    }

    fn finish(self) -> Vec<String> {
        self.0.into_iter().map(|(why, n)| if n == 1 { why } else { format!("{why} ({n} tokens)") }).collect()
    }
}

impl<'v> Reader<'v> {
    fn walk(&mut self, v: &'v Value, path: &[String], inherited: Option<&'v str>, depth: usize) {
        let Some(map) = v.as_object() else { return };
        let kind = map.get("$type").and_then(Value::as_str).or(inherited);
        if let Some(value) = map.get("$value") {
            if self.raw.len() >= MAX_TOKENS {
                self.warnings.add(format!("tokens past the first {MAX_TOKENS} were skipped"));
                return;
            }
            let name = if path.is_empty() { "token".to_string() } else { path.join("/") };
            self.raw.push(Raw { name, kind, value, token: map });
            return;
        }
        if depth >= MAX_DEPTH {
            self.warnings.add(format!("groups nested deeper than {MAX_DEPTH} levels were skipped"));
            return;
        }
        for (key, child) in map {
            // `$root` is the token a group itself stands for (DTCG 2025.10): named after the group.
            let segment = match key.as_str() {
                "$root" => None,
                k if k.starts_with('$') => continue,
                k => Some(k.chars().take(MAX_NAME).collect::<String>()),
            };
            let mut next = path.to_vec();
            next.extend(segment);
            self.walk(child, &next, kind, depth + 1);
        }
    }

    fn finish(mut self, collection: &str, mode: &str) -> Option<(Variables, Vec<String>)> {
        let collection_id = "c:1".to_string();
        let mode_id = "m:1".to_string();
        // Token path (`a.b.c` as an alias writes it) → index, for aliases.
        let by_path: BTreeMap<String, usize> = self.raw.iter().enumerate().map(|(i, t)| (t.name.replace('/', "."), i)).collect();
        let raw = std::mem::take(&mut self.raw);
        let kinds: Vec<Option<VariableType>> = (0..raw.len()).map(|i| kind_of(&raw, &by_path, i)).collect();
        let mut variables = Vec::new();
        let mut ids: BTreeMap<usize, String> = BTreeMap::new();
        for (i, t) in raw.iter().enumerate() {
            let Some(kind) = kinds.get(i).copied().flatten() else {
                match t.kind {
                    Some(k) if COMPOSITE.contains(&k) => {
                        self.warnings.add(format!("`{k}` tokens hold several values, which a variable can't: they were skipped"))
                    }
                    Some(k) => self.warnings.add(format!("tokens of type `{k}` aren't read: they were skipped")),
                    None => self.warnings.add("tokens whose type couldn't be told were skipped"),
                }
                continue;
            };
            let value = match alias_path(t.value) {
                Some(p) => match by_path.get(p) {
                    Some(&target) if kinds.get(target).copied().flatten() == Some(kind) => VariableValue::Alias(format!("v:{target}")),
                    Some(_) => {
                        self.warnings.add("aliases to a token of another type were skipped");
                        continue;
                    }
                    None => {
                        self.warnings.add("aliases to tokens outside this file were skipped (import the file they're in first)");
                        continue;
                    }
                },
                None => match value(kind, t.kind, t.value, &mut self.warnings) {
                    Some(v) => v,
                    None => continue,
                },
            };
            let id = format!("v:{i}");
            ids.insert(i, id.clone());
            let figma = t.token.get("$extensions").and_then(|e| e.get("com.figma"));
            variables.push(Variable {
                id,
                name: t.name.clone(),
                collection: collection_id.clone(),
                kind,
                values: BTreeMap::from([(mode_id.clone(), value)]),
                description: t.token.get("$description").and_then(Value::as_str).map(|s| s.chars().take(MAX_STRING).collect()).unwrap_or_default(),
                scopes: figma
                    .and_then(|f| f.get("scopes"))
                    .and_then(Value::as_array)
                    .and_then(|a| normalize_scopes(kind, a.iter().filter_map(Value::as_str))),
                hidden_from_publishing: figma.and_then(|f| f.get("hiddenFromPublishing")).and_then(Value::as_bool).unwrap_or(false),
                extends: None,
                overrides: Default::default(),
                code_syntax: figma
                    .and_then(|f| f.get("codeSyntax"))
                    .and_then(Value::as_object)
                    .into_iter()
                    .flatten()
                    .filter(|(k, _)| CODE_PLATFORMS.contains(&k.as_str()))
                    .filter_map(|(k, x)| Some((k.clone(), x.as_str().filter(|x| !x.trim().is_empty())?.chars().take(MAX_NAME).collect())))
                    .collect(),
            });
        }
        // An alias to a token that was skipped points at nothing: drop it too (repeatedly, as
        // dropping one can strand another).
        loop {
            let present: std::collections::BTreeSet<String> = variables.iter().map(|v| v.id.clone()).collect();
            let before = variables.len();
            variables.retain(|v| v.values.values().all(|x| !matches!(x, VariableValue::Alias(a) if !present.contains(a))));
            let dropped = before - variables.len();
            if dropped == 0 {
                break;
            }
            for _ in 0..dropped {
                self.warnings.add("aliases to tokens that were skipped were skipped too");
            }
        }
        if variables.is_empty() {
            self.warnings.add("the file holds no tokens a variable can take");
        }
        let name = |s: &str, fallback: &str| {
            let s: String = s.trim().chars().take(MAX_NAME).collect();
            if s.is_empty() { fallback.to_string() } else { s }
        };
        let collections = vec![Collection {
            id: collection_id,
            name: name(collection, "Tokens"),
            modes: vec![Mode { id: mode_id, name: name(mode, "Mode 1") }],
            extends: None,
        }];
        Some((Variables { collections, variables }, self.warnings.finish()))
    }
}

/// DTCG composite types: several values in one token.
const COMPOSITE: [&str; 7] = ["shadow", "typography", "border", "gradient", "transition", "strokeStyle", "cubicBezier"];

/// The variable type of token `i`: from its `$type`, through its alias chain, or from a bare value.
fn kind_of(raw: &[Raw], by_path: &BTreeMap<String, usize>, i: usize) -> Option<VariableType> {
    let mut at = i;
    for _ in 0..MAX_ALIAS_HOPS {
        let t = raw.get(at)?;
        if let Some(k) = t.kind {
            return kind_for(k);
        }
        match alias_path(t.value) {
            Some(p) => at = *by_path.get(p)?,
            None => {
                return Some(match t.value {
                    Value::Bool(_) => VariableType::Boolean,
                    Value::Number(_) => VariableType::Number,
                    Value::String(s) if s.starts_with('#') && Color::from_hex(s).is_some() => VariableType::Color,
                    Value::String(_) => VariableType::String,
                    _ => return None,
                });
            }
        }
    }
    None
}

fn kind_for(dtcg: &str) -> Option<VariableType> {
    Some(match dtcg {
        "color" => VariableType::Color,
        "number" | "dimension" | "duration" | "fontWeight" => VariableType::Number,
        "string" | "fontFamily" => VariableType::String,
        "boolean" => VariableType::Boolean,
        _ => return None,
    })
}

/// The token path an alias value (`"{group.token}"`) points at.
fn alias_path(v: &Value) -> Option<&str> {
    v.as_str()?.trim().strip_prefix('{')?.strip_suffix('}').map(str::trim).filter(|p| !p.is_empty())
}

/// A token's own value as a variable of `kind` (`dtcg`: its DTCG type, for units and names).
fn value(kind: VariableType, dtcg: Option<&str>, v: &Value, warnings: &mut Warnings) -> Option<VariableValue> {
    let got = match kind {
        VariableType::Color => color(v, warnings).map(VariableValue::Color),
        VariableType::Number => number(dtcg, v, warnings).map(VariableValue::Number),
        VariableType::String => match v {
            Value::String(s) => Some(s.chars().take(MAX_STRING).collect()),
            // A font family stack: the first family.
            Value::Array(a) => a.first().and_then(Value::as_str).map(|s| s.chars().take(MAX_STRING).collect()),
            _ => None,
        }
        .map(VariableValue::String),
        VariableType::Boolean => v.as_bool().or_else(|| v.as_str().and_then(|s| s.parse().ok())).map(VariableValue::Boolean),
    };
    if got.is_none() {
        warnings.add("tokens whose value doesn't match their type were skipped");
    }
    got
}

/// A colour: a hex string, or a DTCG colour object (`colorSpace`, `components`, `alpha`, `hex`).
/// sRGB components are read as they are; another space falls back to its `hex`.
fn color(v: &Value, warnings: &mut Warnings) -> Option<Color> {
    if let Some(s) = v.as_str() {
        return Color::from_hex(s);
    }
    let alpha = v.get("alpha").and_then(Value::as_f64).filter(|a| a.is_finite()).unwrap_or(1.0) as f32;
    let space = v.get("colorSpace").and_then(Value::as_str);
    let components = v.get("components").and_then(Value::as_array);
    if let (Some("srgb"), Some([r, g, b])) = (space, components.map(Vec::as_slice)) {
        // `"none"` (a missing component) reads as 0, as CSS does.
        let c = |x: &Value| if x.as_str() == Some("none") { Some(0.0) } else { x.as_f64().filter(|f| f.is_finite()) };
        if let (Some(r), Some(g), Some(b)) = (c(r), c(g), c(b)) {
            return Some(Color::new(r as f32, g as f32, b as f32, alpha));
        }
    }
    let hex = v.get("hex").and_then(Value::as_str).and_then(Color::from_hex)?;
    if space.is_some_and(|s| s != "srgb") {
        warnings.add("colours in another colour space than sRGB were read from their `hex` fallback");
    }
    Some(Color { a: alpha, ..hex })
}

/// A number: plain, a `{value, unit}` object or a string with a unit (`"16px"`, `"1.5rem"`,
/// `"200ms"`), in px for dimensions and milliseconds for durations; a font weight may be a name.
fn number(dtcg: Option<&str>, v: &Value, warnings: &mut Warnings) -> Option<f64> {
    if dtcg == Some("fontWeight")
        && let Some(w) = v.as_str().and_then(font_weight)
    {
        return Some(w);
    }
    let (x, unit) = match v {
        Value::Number(n) => (n.as_f64()?, ""),
        Value::Object(o) => (o.get("value")?.as_f64()?, o.get("unit").and_then(Value::as_str).unwrap_or("")),
        Value::String(s) => {
            let s = s.trim();
            let split = s.find(|c: char| c.is_ascii_alphabetic() || c == '%').unwrap_or(s.len());
            let (n, u) = s.split_at(split);
            (n.trim().parse::<f64>().ok()?, u.trim())
        }
        _ => return None,
    };
    let x = match unit {
        "" | "px" | "ms" => x,
        "rem" | "em" => {
            warnings.add(format!("dimensions in rem were converted at 1rem = {REM_PX}px"));
            x * REM_PX
        }
        "s" => x * 1000.0,
        other => {
            warnings.add(format!("dimensions in `{other}` were skipped (px and rem are read)"));
            return None;
        }
    };
    x.is_finite().then_some(x)
}

/// A DTCG font weight name as its number.
fn font_weight(name: &str) -> Option<f64> {
    Some(match name.trim().to_ascii_lowercase().as_str() {
        "thin" | "hairline" => 100.0,
        "extra-light" | "ultra-light" => 200.0,
        "light" => 300.0,
        "normal" | "regular" | "book" => 400.0,
        "medium" => 500.0,
        "semi-bold" | "demi-bold" => 600.0,
        "bold" => 700.0,
        "extra-bold" | "ultra-bold" => 800.0,
        "black" | "heavy" => 900.0,
        "extra-black" | "ultra-black" => 950.0,
        _ => return None,
    })
}

/// The collection and mode a tokens file names (`Collection.Mode.tokens.json`, as design tools
/// export one file per mode): (collection, mode). A name without a dot is the collection.
pub fn names_from_file(file_name: &str) -> (Option<String>, Option<String>) {
    let stem = [".tokens.json", ".tokens", ".json"].iter().find_map(|ext| file_name.strip_suffix(ext)).unwrap_or(file_name);
    match stem.rsplit_once('.') {
        Some((c, m)) if !c.trim().is_empty() && !m.trim().is_empty() => (Some(c.to_string()), Some(m.to_string())),
        _ if !stem.trim().is_empty() => (Some(stem.to_string()), None),
        _ => (None, None),
    }
}

#[cfg(test)]
#[path = "dtcg_tests.rs"]
mod tests;
