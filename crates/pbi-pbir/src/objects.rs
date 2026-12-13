//! Read helpers for formatting `objects` / `visualContainerObjects` (kept
//! as raw JSON in the typed structs and the report AST).
//!
//! Shape: `{"<object>": [{"properties": {"<prop>": <value>}, "selector": {…}}]}`
//! where a value is usually `{"expr": {"Literal": {"Value": "…"}}}` or a
//! color (`{"solid": {"color": …}}`, see [`crate::theme::resolve_color`]).

use pbi_model::{Literal, LiteralValue};
use serde_json::Value;

/// Entries of `object` (`objects[object][]`): `(properties, selector)`.
pub fn entries<'a>(
    objects: &'a Value,
    object: &str,
) -> impl Iterator<Item = (&'a Value, Option<&'a Value>)> + 'a {
    objects
        .get(object)
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|entry| Some((entry.get("properties")?, entry.get("selector"))))
}

/// `true` for the default selector (no selector, or `{"id": "default"}`).
pub fn is_default_selector(selector: Option<&Value>) -> bool {
    match selector {
        None => true,
        Some(s) => {
            s.as_object().is_some_and(serde_json::Map::is_empty)
                || s.get("id").and_then(Value::as_str) == Some("default")
        }
    }
}

/// Raw value of `objects[object][*].properties[property]` for the default
/// selector (the first such entry that has the property).
pub fn property<'a>(objects: &'a Value, object: &str, property: &str) -> Option<&'a Value> {
    entries(objects, object)
        .filter(|(_, selector)| is_default_selector(*selector))
        .find_map(|(props, _)| props.get(property))
}

/// Literal of a property value (`{"expr": {"Literal": {"Value": "…"}}}`).
pub fn literal_of(value: &Value) -> Option<Literal> {
    let raw = value
        .get("expr")
        .unwrap_or(value)
        .get("Literal")?
        .get("Value")?
        .as_str()?;
    Some(Literal::new(raw))
}

/// Typed literal value of a default-selector property.
pub fn literal_property(objects: &Value, object: &str, prop: &str) -> Option<LiteralValue> {
    literal_of(property(objects, object, prop)?)?.value().ok()
}

/// Boolean property (`show`, `wordWrap`, …).
pub fn bool_property(objects: &Value, object: &str, prop: &str) -> Option<bool> {
    match literal_property(objects, object, prop)? {
        LiteralValue::Boolean(b) => Some(b),
        _ => None,
    }
}

/// Numeric property (`fontSize`, `transparency`, …).
pub fn number_property(objects: &Value, object: &str, prop: &str) -> Option<f64> {
    literal_property(objects, object, prop)?.as_f64()
}

/// Text property (`fontFamily`, `tileShape`, …), without quotes.
pub fn text_property(objects: &Value, object: &str, prop: &str) -> Option<String> {
    match literal_property(objects, object, prop)? {
        LiteralValue::Text(s) => Some(s),
        _ => None,
    }
}

// ---------------------------------------------------------------------------
// Writing (M19 Format pane)
// ---------------------------------------------------------------------------

/// Why an `objects` bag could not be edited. The bag is left unchanged.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ObjectsEditError {
    /// The bag is neither absent (`null`) nor a JSON object.
    #[error("the formatting objects are not a JSON object")]
    NotAnObject,
    /// `objects[object]` exists but is not an array of entries.
    #[error("formatting object `{0}` is not a list of entries")]
    NotAList(String),
    /// An entry of `objects[object]` that would be edited has `properties`
    /// that are not a JSON object.
    #[error("an entry of formatting object `{0}` has invalid properties")]
    InvalidEntry(String),
}

/// `true` if an entry with `selector` is addressed by `wanted`: the default
/// selector (absent, `{}` or `{"id": "default"}`) when `wanted` is `None`,
/// else the same selector JSON.
fn selector_matches(selector: Option<&Value>, wanted: Option<&Value>) -> bool {
    match wanted {
        None => is_default_selector(selector),
        Some(w) => selector == Some(w),
    }
}

/// Raw value of `objects[object][*].properties[property]` for the entries
/// addressed by `selector` (see [`set_property`]).
pub fn property_for<'a>(
    objects: &'a Value,
    object: &str,
    property: &str,
    selector: Option<&Value>,
) -> Option<&'a Value> {
    entries(objects, object)
        .filter(|(_, s)| selector_matches(*s, selector))
        .find_map(|(props, _)| props.get(property))
}

/// Sets `objects[object][entry].properties[property] = value` and returns
/// the value it replaced.
///
/// The entry is the first one addressed by `selector` (`None`: the default
/// selector) that already has the property, else the first one addressed
/// by `selector`, else a new entry appended to the list (with `selector`
/// when given). Every other object, entry, property and key stays as it
/// was, in its order; a `null` bag becomes `{}` first.
pub fn set_property(
    objects: &mut Value,
    object: &str,
    property: &str,
    selector: Option<&Value>,
    value: Value,
) -> Result<Option<Value>, ObjectsEditError> {
    if objects.is_null() {
        *objects = Value::Object(serde_json::Map::new());
    }
    let map = objects
        .as_object_mut()
        .ok_or(ObjectsEditError::NotAnObject)?;
    let list = map
        .entry(object.to_owned())
        .or_insert_with(|| Value::Array(Vec::new()))
        .as_array_mut()
        .ok_or_else(|| ObjectsEditError::NotAList(object.to_owned()))?;
    let addressed =
        |e: &Value| e.get("properties").is_some() && selector_matches(e.get("selector"), selector);
    let index = list
        .iter()
        .position(|e| addressed(e) && e.get("properties").and_then(|p| p.get(property)).is_some())
        .or_else(|| list.iter().position(addressed));
    let entry = match index {
        Some(i) => list.get_mut(i),
        None => {
            let mut entry = serde_json::Map::new();
            entry.insert(
                "properties".to_owned(),
                Value::Object(serde_json::Map::new()),
            );
            if let Some(s) = selector {
                entry.insert("selector".to_owned(), s.clone());
            }
            list.push(Value::Object(entry));
            list.last_mut()
        }
    };
    let props = entry
        .and_then(|e| e.get_mut("properties"))
        .and_then(Value::as_object_mut)
        .ok_or_else(|| ObjectsEditError::InvalidEntry(object.to_owned()))?;
    Ok(props.insert(property.to_owned(), value))
}

/// Removes `property` from every entry of `objects[object]` addressed by
/// `selector` (`None`: the default selector), so the theme or built-in
/// default applies again. Returns the first value removed.
///
/// An entry left with no properties and no keys besides `properties` and
/// `selector` is removed, then an empty list, then an empty bag (which
/// becomes `null`). Other content is kept as it is.
pub fn remove_property(
    objects: &mut Value,
    object: &str,
    property: &str,
    selector: Option<&Value>,
) -> Result<Option<Value>, ObjectsEditError> {
    let Some(map) = objects.as_object_mut() else {
        return if objects.is_null() {
            Ok(None)
        } else {
            Err(ObjectsEditError::NotAnObject)
        };
    };
    let Some(list_value) = map.get_mut(object) else {
        return Ok(None);
    };
    let list = list_value
        .as_array_mut()
        .ok_or_else(|| ObjectsEditError::NotAList(object.to_owned()))?;
    let mut removed = None;
    for entry in list.iter_mut() {
        if !selector_matches(entry.get("selector"), selector) {
            continue;
        }
        let Some(props) = entry.get_mut("properties").and_then(Value::as_object_mut) else {
            continue;
        };
        if let Some(old) = props.shift_remove(property) {
            removed.get_or_insert(old);
        }
    }
    if removed.is_none() {
        return Ok(None);
    }
    list.retain(|entry| {
        let Some(e) = entry.as_object() else {
            return true;
        };
        let empty = e
            .get("properties")
            .and_then(Value::as_object)
            .is_some_and(serde_json::Map::is_empty);
        let only_known = e.keys().all(|k| k == "properties" || k == "selector");
        !(empty && only_known)
    });
    if list.is_empty() {
        map.shift_remove(object);
    }
    if map.is_empty() {
        *objects = Value::Null;
    }
    Ok(removed)
}

/// `{"expr": {"Literal": {"Value": raw}}}`, the form Power BI Desktop
/// writes for formatting literals (`true`, `12D`, `2L`, `'text'`).
pub fn literal_value(raw: impl Into<String>) -> Value {
    serde_json::json!({"expr": {"Literal": {"Value": raw.into()}}})
}

/// A text literal: `'…'` with embedded quotes doubled.
pub fn text_literal(text: &str) -> String {
    format!("'{}'", text.replace('\'', "''"))
}

/// A double literal (`12D`, `0.5D`, `-3D`). `None` for non-finite numbers.
pub fn double_literal(n: f64) -> Option<String> {
    n.is_finite().then(|| format!("{}D", number_text(n)))
}

/// An integer literal (`2L`). `None` for non-finite or fractional numbers.
pub fn integer_literal(n: f64) -> Option<String> {
    (n.is_finite() && n.fract() == 0.0 && n.abs() < 9.0e15).then(|| format!("{}L", number_text(n)))
}

/// Shortest decimal text of `n` (no exponent, no trailing `.0`).
fn number_text(n: f64) -> String {
    let n = if n == 0.0 { 0.0 } else { n };
    if n.fract() == 0.0 && n.abs() < 1.0e15 {
        format!("{n:.0}")
    } else {
        format!("{n}")
    }
}

/// A fixed color as Desktop writes it:
/// `{"solid": {"color": {"expr": {"Literal": {"Value": "'#RRGGBB'"}}}}}`.
pub fn solid_color_literal(hex: &str) -> Value {
    serde_json::json!({"solid": {"color": literal_value(text_literal(hex))}})
}

/// A theme color as Desktop writes it:
/// `{"solid": {"color": {"expr": {"ThemeDataColor": {"ColorId": id, "Percent": p}}}}}`.
pub fn theme_color_value(color_id: i64, percent: f64) -> Value {
    let percent = serde_json::Number::from_f64(percent).map_or(Value::from(0), Value::Number);
    serde_json::json!({"solid": {"color": {"expr": {"ThemeDataColor": {
        "ColorId": color_id,
        "Percent": percent
    }}}}})
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn set_and_remove_keep_other_content() {
        let mut objects = json!({
            "title": [{"properties": {"text": literal_value("'A'"), "x": 1}, "selector": {"id": "default"}, "keep": true}],
            "dataPoint": [{"properties": {"fill": 1}, "selector": {"metadata": "M"}}]
        });
        let before = objects.clone();
        let old = set_property(&mut objects, "title", "show", None, literal_value("true")).unwrap();
        assert_eq!(old, None);
        assert_eq!(bool_property(&objects, "title", "show"), Some(true));
        assert_eq!(objects["title"][0]["properties"]["x"], json!(1));
        assert_eq!(objects["title"].as_array().unwrap().len(), 1);
        // Per-selector entries are separate.
        let sel = json!({"metadata": "M"});
        set_property(&mut objects, "dataPoint", "fill", Some(&sel), json!(2)).unwrap();
        assert_eq!(
            property_for(&objects, "dataPoint", "fill", Some(&sel)),
            Some(&json!(2))
        );
        assert_eq!(property(&objects, "dataPoint", "fill"), None);
        set_property(&mut objects, "dataPoint", "fill", Some(&sel), json!(1)).unwrap();
        // Removing restores the original bag (the entry keeps `keep`).
        remove_property(&mut objects, "title", "show", None).unwrap();
        assert_eq!(objects, before);
    }

    #[test]
    fn set_creates_and_remove_prunes() {
        let mut objects = Value::Null;
        set_property(&mut objects, "border", "show", None, literal_value("true")).unwrap();
        assert_eq!(
            objects,
            json!({"border": [{"properties": {"show": literal_value("true")}}]})
        );
        let sel = json!({"metadata": "Sales.Total"});
        set_property(&mut objects, "dataPoint", "fill", Some(&sel), json!(1)).unwrap();
        assert_eq!(objects["dataPoint"][0]["selector"], sel);
        assert_eq!(
            remove_property(&mut objects, "border", "show", None).unwrap(),
            Some(literal_value("true"))
        );
        assert_eq!(
            remove_property(&mut objects, "border", "show", None).unwrap(),
            None
        );
        remove_property(&mut objects, "dataPoint", "fill", Some(&sel)).unwrap();
        assert_eq!(objects, Value::Null);
    }

    #[test]
    fn invalid_bags_are_refused_unchanged() {
        let mut objects = json!({"title": "oops"});
        let before = objects.clone();
        assert_eq!(
            set_property(&mut objects, "title", "show", None, json!(1)),
            Err(ObjectsEditError::NotAList("title".into()))
        );
        assert_eq!(objects, before);
        let mut scalar = json!(3);
        assert!(set_property(&mut scalar, "a", "b", None, json!(1)).is_err());
        assert!(remove_property(&mut scalar, "a", "b", None).is_err());
    }

    #[test]
    fn literals_match_desktop_spelling() {
        assert_eq!(double_literal(12.0).as_deref(), Some("12D"));
        assert_eq!(double_literal(0.5).as_deref(), Some("0.5D"));
        assert_eq!(double_literal(-0.0).as_deref(), Some("0D"));
        assert_eq!(double_literal(f64::NAN), None);
        assert_eq!(integer_literal(2.0).as_deref(), Some("2L"));
        assert_eq!(integer_literal(2.5), None);
        assert_eq!(text_literal("it's"), "'it''s'");
        let c = solid_color_literal("#C00000");
        assert_eq!(
            crate::theme::resolve_color(&c, None).as_deref(),
            Some("#C00000")
        );
        let t = theme_color_value(2, 0.0);
        assert_eq!(
            t["solid"]["color"]["expr"]["ThemeDataColor"]["ColorId"],
            json!(2)
        );
    }

    #[test]
    fn reads_default_selector_literals() {
        let objects = json!({
            "border": [{"properties": {"show": {"expr": {"Literal": {"Value": "false"}}}}, "selector": {"id": "default"}}],
            "value": [
                {"properties": {"fontSize": {"expr": {"Literal": {"Value": "99D"}}}}, "selector": {"metadata": "x"}},
                {"properties": {"fontSize": {"expr": {"Literal": {"Value": "24D"}}},
                                "fontFamily": {"expr": {"Literal": {"Value": "'Calibri'"}}}}}
            ],
            "bad": "not an array"
        });
        assert_eq!(bool_property(&objects, "border", "show"), Some(false));
        assert_eq!(number_property(&objects, "value", "fontSize"), Some(24.0));
        assert_eq!(
            text_property(&objects, "value", "fontFamily").as_deref(),
            Some("Calibri")
        );
        assert_eq!(bool_property(&objects, "bad", "show"), None);
        assert_eq!(bool_property(&Value::Null, "border", "show"), None);
    }
}
