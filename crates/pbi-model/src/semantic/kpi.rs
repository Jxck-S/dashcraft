//! A measure's KPI (TOM `KPI`), kept in the measure's untyped `kpi`
//! property: a TMDL `kpi` object (`targetExpression = …`,
//! `statusGraphic: …`) or TMSL JSON. [`Kpi`] reads the members DashCraft
//! edits; [`Kpi::to_prop`] writes them back into the stored value and keeps
//! everything else (annotations, extended properties, unknown members).

use serde::{Deserialize, Serialize};

use super::calc_group::json_text;
use crate::names::{tmdl_text, tmdl_text_unquote};
use crate::props::{PropValue, RawObject};

/// The members of a KPI in TOM's order (TMSL `kpi` object).
pub const KPI_MEMBERS: [&str; 10] = [
    "description",
    "targetDescription",
    "targetExpression",
    "targetFormatString",
    "statusGraphic",
    "statusDescription",
    "statusExpression",
    "trendGraphic",
    "trendDescription",
    "trendExpression",
];

/// A measure's KPI: the measure is the value; the target, status and trend
/// are DAX expressions with their display properties.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Kpi {
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_description: Option<String>,
    /// DAX of the goal (`[Sales Target]`, `1000`).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_expression: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub target_format_string: Option<String>,
    /// E.g. `Traffic Light - Single`, `Shapes`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_graphic: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_description: Option<String>,
    /// DAX returning -1 (bad), 0 (neutral) or 1 (good).
    #[serde(skip_serializing_if = "Option::is_none")]
    pub status_expression: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trend_graphic: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trend_description: Option<String>,
    /// DAX returning -1, 0 or 1.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub trend_expression: Option<String>,
}

impl Kpi {
    /// The KPI of a stored `kpi` value; `None` when it has no KPI shape.
    pub fn from_prop(value: &PropValue) -> Option<Kpi> {
        match value {
            PropValue::Object(o) => {
                let mut kpi = Kpi {
                    description: o.description.clone(),
                    ..Kpi::default()
                };
                for (key, member) in &o.properties {
                    let text = match member {
                        PropValue::Expression(e) => Some(e.clone()),
                        PropValue::Text(t) => Some(tmdl_text_unquote(t)),
                        PropValue::Json(v) => json_text(v),
                        _ => None,
                    };
                    if let Some(slot) = kpi.slot_mut(key) {
                        *slot = text;
                    }
                }
                Some(kpi)
            }
            PropValue::Json(serde_json::Value::Object(map)) => {
                let mut kpi = Kpi::default();
                for (key, member) in map {
                    if let Some(slot) = kpi.slot_mut(key) {
                        *slot = json_text(member);
                    }
                }
                Some(kpi)
            }
            PropValue::List(items) => items.first().and_then(Kpi::from_prop),
            _ => None,
        }
    }

    /// Whether the KPI has none of its members.
    pub fn is_empty(&self) -> bool {
        KPI_MEMBERS.iter().all(|k| self.get(k).is_none())
    }

    /// Member `key` (TOM spelling, see [`KPI_MEMBERS`]).
    pub fn get(&self, key: &str) -> Option<&str> {
        let value = match key {
            "description" => &self.description,
            "targetDescription" => &self.target_description,
            "targetExpression" => &self.target_expression,
            "targetFormatString" => &self.target_format_string,
            "statusGraphic" => &self.status_graphic,
            "statusDescription" => &self.status_description,
            "statusExpression" => &self.status_expression,
            "trendGraphic" => &self.trend_graphic,
            "trendDescription" => &self.trend_description,
            "trendExpression" => &self.trend_expression,
            _ => return None,
        };
        value.as_deref()
    }

    fn slot_mut(&mut self, key: &str) -> Option<&mut Option<String>> {
        Some(match key {
            "description" => &mut self.description,
            "targetDescription" => &mut self.target_description,
            "targetExpression" => &mut self.target_expression,
            "targetFormatString" => &mut self.target_format_string,
            "statusGraphic" => &mut self.status_graphic,
            "statusDescription" => &mut self.status_description,
            "statusExpression" => &mut self.status_expression,
            "trendGraphic" => &mut self.trend_graphic,
            "trendDescription" => &mut self.trend_description,
            "trendExpression" => &mut self.trend_expression,
            _ => return None,
        })
    }

    /// The stored value of this KPI. An `existing` TMDL object or TMSL
    /// JSON object is updated in place (its other members, annotations and
    /// layout kept); otherwise a TMSL-shaped JSON object is made, which the
    /// TMDL writer writes as a `kpi` block.
    pub fn to_prop(&self, existing: Option<&PropValue>) -> PropValue {
        match existing {
            Some(PropValue::Object(o)) if o.name.is_none() && o.expression.is_none() => {
                PropValue::Object(Box::new(self.update_object(o)))
            }
            Some(PropValue::Json(serde_json::Value::Object(map))) => {
                PropValue::Json(serde_json::Value::Object(self.json_members(map)))
            }
            _ => PropValue::Json(serde_json::Value::Object(
                self.json_members(&serde_json::Map::new()),
            )),
        }
    }

    fn update_object(&self, o: &RawObject) -> RawObject {
        let mut out = o.clone();
        out.description = self.description.clone();
        for key in &KPI_MEMBERS[1..] {
            match self.get(key) {
                Some(value) if key.ends_with("Expression") => {
                    out.properties
                        .insert((*key).to_owned(), PropValue::Expression(value.to_owned()));
                }
                Some(value) => {
                    out.properties
                        .insert((*key).to_owned(), PropValue::Text(tmdl_text(value)));
                }
                None => {
                    out.properties.shift_remove(*key);
                }
            }
        }
        out
    }

    /// The members in TOM's order, then `rest`'s other members as they were.
    fn json_members(
        &self,
        rest: &serde_json::Map<String, serde_json::Value>,
    ) -> serde_json::Map<String, serde_json::Value> {
        let mut map = serde_json::Map::new();
        for key in KPI_MEMBERS {
            if let Some(value) = self.get(key) {
                map.insert(key.to_owned(), json_lines(value, key));
            }
        }
        for (key, value) in rest {
            if !KPI_MEMBERS.contains(&key.as_str()) {
                map.insert(key.clone(), value.clone());
            }
        }
        map
    }
}

/// TOM JSON writes a multi-line `description` or expression as an array of
/// lines; the target, status and trend descriptions are plain strings.
fn json_lines(text: &str, key: &str) -> serde_json::Value {
    let multiline = key == "description" || key.ends_with("Expression");
    if multiline && text.contains('\n') {
        serde_json::Value::Array(
            text.split('\n')
                .map(|l| serde_json::Value::String(l.to_owned()))
                .collect(),
        )
    } else {
        serde_json::Value::String(text.to_owned())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Kpi {
        Kpi {
            target_expression: Some("[Target]".into()),
            status_graphic: Some("Traffic Light - Single".into()),
            status_expression: Some("VAR x = 1\nRETURN x".into()),
            ..Kpi::default()
        }
    }

    #[test]
    fn new_kpis_are_tom_json_with_lines() {
        let value = sample().to_prop(None);
        assert_eq!(
            value.to_json(),
            serde_json::json!({
                "targetExpression": "[Target]",
                "statusGraphic": "Traffic Light - Single",
                "statusExpression": ["VAR x = 1", "RETURN x"],
            })
        );
        assert_eq!(Kpi::from_prop(&value), Some(sample()));
        // TOM JSON has lines only for the description and expressions.
        let described = Kpi {
            description: Some("a\nb".into()),
            target_description: Some("c\nd".into()),
            ..sample()
        };
        let json = described.to_prop(None).to_json();
        assert_eq!(
            (&json["description"], &json["targetDescription"]),
            (&serde_json::json!(["a", "b"]), &serde_json::json!("c\nd"))
        );
    }

    #[test]
    fn tmdl_objects_are_updated_in_place() {
        let mut o = RawObject::default();
        o.properties
            .insert("statusGraphic".into(), PropValue::Text("\"Shapes\"".into()));
        o.properties
            .insert("annotation".into(), PropValue::Text("kept".into()));
        o.properties
            .insert("trendExpression".into(), PropValue::Expression("1".into()));
        let existing = PropValue::Object(Box::new(o));
        assert_eq!(
            Kpi::from_prop(&existing).and_then(|k| k.status_graphic),
            Some("Shapes".into())
        );
        let PropValue::Object(updated) = sample().to_prop(Some(&existing)) else {
            panic!("an object");
        };
        assert_eq!(
            updated.properties.get("statusGraphic"),
            Some(&PropValue::Text("Traffic Light - Single".into()))
        );
        assert_eq!(
            updated.properties.get("annotation"),
            Some(&PropValue::Text("kept".into()))
        );
        assert!(!updated.properties.contains_key("trendExpression"));
        assert_eq!(Kpi::from_prop(&PropValue::Object(updated)), Some(sample()));
    }

    #[test]
    fn json_objects_keep_their_other_members() {
        let existing = PropValue::Json(serde_json::json!({
            "statusGraphic": "Shapes",
            "annotations": [{"name": "A", "value": "1"}],
        }));
        let updated = sample().to_prop(Some(&existing));
        assert_eq!(
            updated.to_json()["annotations"],
            serde_json::json!([{"name": "A", "value": "1"}])
        );
        assert_eq!(Kpi::from_prop(&updated), Some(sample()));
    }
}
