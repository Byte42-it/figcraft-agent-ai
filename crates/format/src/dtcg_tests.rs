use figcraft_doc::{VariableType, VariableValue, Variables};
use serde_json::{Value, json};

use super::*;

fn read(v: Value) -> (Variables, Vec<String>) {
    read_tokens(&v, "Brand", "Light").unwrap()
}

fn get<'a>(vars: &'a Variables, name: &str) -> &'a figcraft_doc::Variable {
    vars.variables.iter().find(|v| v.name == name).unwrap_or_else(|| panic!("no `{name}` in {:?}", vars.variables))
}

fn only(v: &figcraft_doc::Variable) -> &VariableValue {
    v.values.values().next().unwrap()
}

/// A tokens file as design tools export it: colour objects, px dimensions, a plain number, an
/// alias, inherited group types and a description.
fn sample() -> Value {
    json!({
        "color": {
            "$type": "color",
            "brand": {
                "primary": {"$value": {"colorSpace": "srgb", "components": [0.2, 0.4, 0.6], "alpha": 1, "hex": "#336699"},
                            "$description": "Buttons and links"},
                "accent": {"$value": "#ff8800"}
            },
            "action": {"$value": "{color.brand.primary}"}
        },
        "space": {
            "md": {"$type": "dimension", "$value": {"value": 16, "unit": "px"}},
            "lg": {"$type": "dimension", "$value": "1.5rem"}
        },
        "opacity": {"disabled": {"$type": "number", "$value": 0.4}},
        "font": {
            "body": {"$type": "fontFamily", "$value": ["Inter", "sans-serif"]},
            "bold": {"$type": "fontWeight", "$value": "bold"}
        },
        "motion": {"fast": {"$type": "duration", "$value": {"value": 0.2, "unit": "s"}}},
        "flag": {"$type": "boolean", "$value": true}
    })
}

#[test]
fn a_tokens_file_reads_as_one_collection_and_mode() {
    let (vars, warnings) = read(sample());
    assert_eq!(vars.collections.len(), 1);
    assert_eq!(vars.collections[0].name, "Brand");
    assert_eq!(vars.collections[0].modes.len(), 1);
    assert_eq!(vars.collections[0].modes[0].name, "Light");
    assert_eq!(vars.variables.len(), 10, "{:?}", vars.variables.iter().map(|v| &v.name).collect::<Vec<_>>());
    assert!(warnings.iter().any(|w| w.contains("rem")), "{warnings:?}");

    let primary = get(&vars, "color/brand/primary");
    assert_eq!(primary.kind, VariableType::Color);
    assert_eq!(primary.description, "Buttons and links");
    let VariableValue::Color(c) = only(primary) else { panic!() };
    assert_eq!(c.to_hex(), "336699");
    let VariableValue::Color(c) = only(get(&vars, "color/brand/accent")) else { panic!() };
    assert_eq!(c.to_hex(), "FF8800");

    // The alias points at the primary token's variable.
    let action = get(&vars, "color/action");
    assert_eq!(action.kind, VariableType::Color);
    assert_eq!(only(action), &VariableValue::Alias(primary.id.clone()));

    assert_eq!(only(get(&vars, "space/md")), &VariableValue::Number(16.0));
    assert_eq!(only(get(&vars, "space/lg")), &VariableValue::Number(24.0));
    assert_eq!(only(get(&vars, "opacity/disabled")), &VariableValue::Number(0.4));
    assert_eq!(only(get(&vars, "font/body")), &VariableValue::String("Inter".into()));
    assert_eq!(only(get(&vars, "font/bold")), &VariableValue::Number(700.0));
    assert_eq!(only(get(&vars, "motion/fast")), &VariableValue::Number(200.0));
    assert_eq!(only(get(&vars, "flag")), &VariableValue::Boolean(true));
}

#[test]
fn composite_tokens_and_broken_aliases_are_skipped_with_warnings() {
    let (vars, warnings) = read(json!({
        "shadow": {"$type": "shadow", "$value": {"color": "#000", "offsetX": "0px", "offsetY": "2px", "blur": "4px", "spread": "0px"}},
        "outside": {"$type": "color", "$value": "{other.file.token}"},
        "to-shadow": {"$value": "{shadow}"},
        "chain": {"$value": "{to-shadow}"},
        "wrong": {"$type": "color", "$value": 12},
        "ok": {"$type": "color", "$value": "#fff"},
        "mismatch": {"$type": "number", "$value": "{ok}"},
        "em": {"$type": "dimension", "$value": {"value": 2, "unit": "vw"}}
    }));
    assert_eq!(vars.variables.iter().map(|v| v.name.as_str()).collect::<Vec<_>>(), ["ok"]);
    let all = warnings.join("\n");
    for expect in ["`shadow`", "outside this file", "another type", "doesn't match", "`vw`"] {
        assert!(all.contains(expect), "no warning with {expect}: {all}");
    }
}

#[test]
fn group_root_tokens_and_figma_extensions_are_read() {
    let (vars, _) = read(json!({
        "accent": {
            "$type": "color",
            "$root": {"$value": "#e43388"},
            "strong": {"$value": "#d42c7f", "$extensions": {"com.figma": {
                "scopes": ["ALL_FILLS", "NOT_A_SCOPE"], "hiddenFromPublishing": true, "codeSyntax": {"WEB": "var(--accent-strong)", "NOPE": "x"}
            }}}
        }
    }));
    let root = get(&vars, "accent");
    assert_eq!(root.kind, VariableType::Color);
    let strong = get(&vars, "accent/strong");
    assert_eq!(strong.scopes.as_deref(), Some(&["ALL_FILLS".to_string()][..]));
    assert!(strong.hidden_from_publishing);
    assert_eq!(strong.code_syntax.len(), 1);
    assert_eq!(strong.code_syntax.get("WEB").map(String::as_str), Some("var(--accent-strong)"));
}

#[test]
fn only_design_tokens_are_recognised() {
    assert!(is_tokens(&sample()));
    assert!(!is_tokens(&json!({"meta": {"variableCollections": {}, "variables": {}}})));
    assert!(!is_tokens(&json!({"name": "a file", "document": {"children": []}})));
    assert!(!is_tokens(&json!([{"$value": 1}])));
    assert!(read_tokens(&json!("text"), "C", "M").is_none());
    // Empty names fall back.
    let (vars, _) = read_tokens(&json!({"a": {"$type": "number", "$value": 1}}), "  ", "").unwrap();
    assert_eq!((vars.collections[0].name.as_str(), vars.collections[0].modes[0].name.as_str()), ("Tokens", "Mode 1"));
}

#[test]
fn junk_never_panics_and_stays_bounded() {
    // Deep nesting stops at the depth cap.
    let mut deep = json!({"$type": "number", "$value": 1});
    for _ in 0..200 {
        deep = json!({ "g": deep });
    }
    assert!(!is_tokens(&deep) || read_tokens(&deep, "C", "M").is_some());
    // Odd values of every kind.
    for value in
        [json!(null), json!([]), json!({}), json!("{}"), json!("{ }"), json!(f64::MAX), json!("NaNpx"), json!({"value": "x"}), json!("1e400px")]
    {
        for t in ["color", "number", "dimension", "duration", "fontWeight", "fontFamily", "string", "boolean", "typography", "nope"] {
            let _ = read_tokens(&json!({"t": {"$type": t, "$value": value.clone()}}), "C", "M");
        }
    }
    // A self alias and an alias cycle have no type to find.
    let (vars, _) = read(json!({"a": {"$value": "{a}"}, "b": {"$value": "{c}"}, "c": {"$value": "{b}"}}));
    assert!(vars.variables.is_empty());
}

#[test]
fn file_names_give_collection_and_mode() {
    assert_eq!(names_from_file("Brand.Dark.tokens.json"), (Some("Brand".into()), Some("Dark".into())));
    assert_eq!(names_from_file("Brand.tokens.json"), (Some("Brand".into()), None));
    assert_eq!(names_from_file("my.design.system.Light.tokens"), (Some("my.design.system".into()), Some("Light".into())));
    assert_eq!(names_from_file(".tokens.json"), (None, None));
}
