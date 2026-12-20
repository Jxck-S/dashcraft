//! Compatibility levels (M11.10): the levels DashCraft knows and the lowest
//! level each modeled feature needs, used to refuse a compatibility level a
//! model's content cannot load at.
//!
//! Levels marked `verified` come from the TMDL ground truth (ADR-0029): the
//! keyword catalog recorded from Microsoft's TMDL reader at levels 1550 and
//! up (`pbi-tmdl/src/service/catalog.txt`). The others come from Microsoft's
//! public compatibility-level documentation and are not yet checked against
//! Power BI Desktop (GT-4 unverified).

use crate::names::names_eq;
use crate::props::{PropertyBag, json_extended_property};
use crate::semantic::{Model, TableKind};

/// The compatibility levels DashCraft accepts as a new level, ascending:
/// the documented Analysis Services levels and the Power BI levels the TMDL
/// ground truth probes.
pub const KNOWN_COMPATIBILITY_LEVELS: &[i64] = &[
    1100, 1103, 1200, 1400, 1500, 1550, 1600, 1601, 1603, 1604, 1605, 1606, 1700, 1701, 1702,
];

/// Whether `level` is in [`KNOWN_COMPATIBILITY_LEVELS`].
pub fn is_known_compatibility_level(level: i64) -> bool {
    KNOWN_COMPATIBILITY_LEVELS.contains(&level)
}

/// A modeled feature and the lowest compatibility level it needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CompatibilityFeature {
    /// Stable identifier (camelCase).
    pub id: &'static str,
    /// What the feature is, for messages.
    pub description: &'static str,
    /// Lowest compatibility level it loads at.
    pub min_level: i64,
    /// Whether `min_level` comes from the TMDL ground truth.
    pub verified: bool,
}

const fn feature(
    id: &'static str,
    description: &'static str,
    min_level: i64,
    verified: bool,
) -> CompatibilityFeature {
    CompatibilityFeature {
        id,
        description,
        min_level,
        verified,
    }
}

/// Every feature [`features_in_use`] detects, with its minimum level.
pub const COMPATIBILITY_FEATURES: &[CompatibilityFeature] = &[
    feature(
        "objectLevelSecurity",
        "object-level security (role table or column permissions)",
        1400,
        false,
    ),
    feature(
        "parameterMetadata",
        "field or numeric range parameters (ParameterMetadata extended property)",
        1400,
        false,
    ),
    feature("calculationGroups", "calculation groups", 1500, false),
    feature(
        "modelProperties1600",
        "model properties discourageCompositeModels, automaticAggregationOptions, maxParallelismPerRefresh, maxParallelismPerQuery or disableAutoExists",
        1600,
        true,
    ),
    feature(
        "tableProperties1600",
        "table properties systemManaged or excludeFromAutomaticAggregations",
        1600,
        true,
    ),
    feature(
        "changedProperty",
        "changedProperty on a table, column or measure",
        1600,
        true,
    ),
    feature(
        "formatStringDefinition",
        "dynamic format strings (measure formatStringDefinition)",
        1601,
        true,
    ),
    feature("directLakeBehavior", "model directLakeBehavior", 1604, true),
    feature(
        "calculationGroupSelectionExpressions",
        "calculation group multipleOrEmptySelectionExpression or noSelectionExpression",
        1605,
        true,
    ),
    feature(
        "valueFilterBehavior",
        "model valueFilterBehavior",
        1606,
        true,
    ),
    feature(
        "selectionExpressionBehavior",
        "model selectionExpressionBehavior",
        1700,
        true,
    ),
    feature("calendars", "calendars (table calendar)", 1701, true),
    feature(
        "functions",
        "DAX user-defined functions (function)",
        1702,
        true,
    ),
];

fn has_key(bag: &PropertyBag, keys: &[&str]) -> bool {
    bag.keys()
        .any(|k| keys.iter().any(|want| names_eq(k, want)))
}

/// The features of [`COMPATIBILITY_FEATURES`] the model uses, in table
/// order (ascending minimum level).
pub fn features_in_use(model: &Model) -> Vec<CompatibilityFeature> {
    let tables = &model.tables;
    let uses = |id: &str| -> bool {
        match id {
            "objectLevelSecurity" => model
                .roles
                .iter()
                .any(|r| r.table_permissions.iter().any(|p| p.has_object_security())),
            "parameterMetadata" => tables.iter().any(|t| {
                t.columns
                    .iter()
                    .any(|c| json_extended_property(&c.extra, "ParameterMetadata").is_some())
            }),
            "calculationGroups" => tables
                .iter()
                .any(|t| t.kind() == TableKind::CalculationGroup),
            "modelProperties1600" => has_key(
                &model.extra,
                &[
                    "discourageCompositeModels",
                    "automaticAggregationOptions",
                    "maxParallelismPerRefresh",
                    "maxParallelismPerQuery",
                    "disableAutoExists",
                ],
            ),
            "tableProperties1600" => tables.iter().any(|t| {
                has_key(
                    &t.extra,
                    &["systemManaged", "excludeFromAutomaticAggregations"],
                )
            }),
            "changedProperty" => tables.iter().any(|t| {
                let keys = &["changedProperty", "changedProperties"];
                has_key(&t.extra, keys)
                    || t.columns.iter().any(|c| has_key(&c.extra, keys))
                    || t.measures.iter().any(|m| has_key(&m.extra, keys))
            }),
            "formatStringDefinition" => tables.iter().any(|t| {
                t.measures
                    .iter()
                    .any(|m| m.format_string_definition().is_some())
            }),
            "directLakeBehavior" => has_key(&model.extra, &["directLakeBehavior"]),
            "calculationGroupSelectionExpressions" => tables.iter().any(|t| {
                t.calculation_group.as_ref().is_some_and(|g| {
                    g.multiple_or_empty_selection_expression.is_some()
                        || g.no_selection_expression.is_some()
                })
            }),
            "valueFilterBehavior" => has_key(&model.extra, &["valueFilterBehavior"]),
            "selectionExpressionBehavior" => {
                has_key(&model.extra, &["selectionExpressionBehavior"])
            }
            "calendars" => tables
                .iter()
                .any(|t| has_key(&t.extra, &["calendar", "calendars"])),
            "functions" => has_key(&model.extra, &["function", "functions"]),
            _ => false,
        }
    };
    COMPATIBILITY_FEATURES
        .iter()
        .filter(|f| uses(f.id))
        .copied()
        .collect()
}

/// The lowest compatibility level the model's features need, if any of
/// [`COMPATIBILITY_FEATURES`] is in use.
pub fn required_compatibility_level(model: &Model) -> Option<i64> {
    features_in_use(model).iter().map(|f| f.min_level).max()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::props::PropValue;

    #[test]
    fn levels_and_features_are_ascending() {
        assert!(KNOWN_COMPATIBILITY_LEVELS.windows(2).all(|w| w[0] < w[1]));
        assert!(
            COMPATIBILITY_FEATURES
                .windows(2)
                .all(|w| w[0].min_level <= w[1].min_level)
        );
        for f in COMPATIBILITY_FEATURES {
            assert!(is_known_compatibility_level(f.min_level), "{}", f.id);
        }
    }

    #[test]
    fn features_raise_the_required_level() {
        let mut model = crate::test_support::sample_document().model.unwrap();
        model.extra.clear();
        for t in &mut model.tables {
            t.extra.clear();
            for m in &mut t.measures {
                m.extra.clear();
            }
        }
        let base = required_compatibility_level(&model);
        assert!(base.is_none_or(|l| l < 1702), "{base:?}");
        model
            .extra
            .insert("function".into(), PropValue::Text("f".into()));
        assert_eq!(required_compatibility_level(&model), Some(1702));
        let ids: Vec<_> = features_in_use(&model).iter().map(|f| f.id).collect();
        assert!(ids.contains(&"functions"), "{ids:?}");
    }
}
