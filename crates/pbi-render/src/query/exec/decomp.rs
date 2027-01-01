// Portions derived from BIcraft (https://github.com/digorpeptra/BIcraft) at 688fe948a6b41111b88e6b553aa31bd065201773,
// MIT License, Copyright (c) 2026 BIcraft contributors. See THIRD_PARTY_NOTICES.md.

//! Decomposition tree query (`decompositionTreeVisual`).
//!
//! The tree shows the analysed value (role `Analyze`) at its root, then one
//! level per pinned level of the visual's saved `expansionStates` (the
//! entry whose `roles` hold `ExplainBy`, matched to the Explain-by columns
//! by `queryRefs`). Each level is the analysed value by one Explain-by
//! column under the visual's filters and the selected member of every level
//! above (`column = member`). The selected members are the toggled children
//! of the saved tree (`root.children[…].isToggled`, `identityValues`). A
//! level naming no column of the visual ends the tree, as in Power BI.
//!
//! An AI level (`AIInformation.method`: `MaxSplit` "High value", `MinSplit`
//! "Low value") saves no field. DashCraft picks, among the Explain-by
//! columns no level above uses and no fixed level below names, the one
//! holding the highest (lowest) member value, or with
//! `analysis.aiMode = 'relative'` the highest (lowest) ratio of a member to
//! its level's mean; when the saved path does not go on, that member is
//! selected ([`DecompLevel::auto`]). Power BI's own choice may differ: the
//! data view carries a warning saying so.
//!
//! Members sort by the visual's `sortDefinition` (by member when it names
//! an Explain-by column, else by value), by value descending without one;
//! ties keep the members' order. Levels hold at most [`MAX_NODES`] members.

use pbi_dax::DaxError;
use pbi_engine::{ColumnFilter, FilterContext, Value, ValueKey};
use pbi_model::{Literal, LiteralValue, PropValue, SortDirection};
use serde_json::Value as Json;

use crate::dataview::{
    DataView, DataViewKind, DecompLevel, DecompNode, DecompSplit, DecompTree, QueryWarning,
    WarningScope,
};
use crate::query::filter::coerce_literal;

use super::{
    Exec, PlannedField, RoleKind, ValueExpr, VisualQueryError, data_type_of, level_cmp, same_field,
    sort_rows,
};

/// Levels read from the saved state (and path members).
const MAX_LEVELS: usize = 16;
/// Members of one level.
const MAX_NODES: usize = 1000;
/// Explain-by columns an AI level compares.
const MAX_CANDIDATES: usize = 32;

/// One saved level: its Explain-by field (index in the planned fields) or
/// an AI split, or both (Power BI saves the field it last chose).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct LevelSpec {
    field: Option<usize>,
    ai: Option<DecompSplit>,
}

/// The saved expansion state.
#[derive(Debug, Default, PartialEq)]
struct Spec {
    levels: Vec<LevelSpec>,
    /// The selected member of each level, from the first under the root.
    path: Vec<LiteralValue>,
}

/// Reads the saved state. `explain` holds `(field index, query ref)` of the
/// Explain-by columns.
fn read_spec(states: Option<&Json>, explain: &[(usize, String)]) -> Spec {
    let mut out = Spec::default();
    let state = states
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
        .find(|e| {
            e.get("roles").and_then(Json::as_array).is_some_and(|r| {
                r.iter().any(|x| {
                    x.as_str()
                        .is_some_and(|s| s.eq_ignore_ascii_case("ExplainBy"))
                })
            })
        });
    let Some(state) = state else {
        return out;
    };
    for l in state
        .get("levels")
        .and_then(Json::as_array)
        .into_iter()
        .flatten()
    {
        if out.levels.len() >= MAX_LEVELS {
            break;
        }
        if l.get("isPinned").and_then(Json::as_bool) != Some(true) {
            continue;
        }
        let ai = match l
            .get("AIInformation")
            .filter(|a| a.get("disabled").and_then(Json::as_bool) != Some(true))
            .and_then(|a| a.get("method"))
            .and_then(Json::as_str)
        {
            Some("MaxSplit") => Some(DecompSplit::High),
            Some("MinSplit") => Some(DecompSplit::Low),
            _ => None,
        };
        let r = l
            .get("queryRefs")
            .and_then(Json::as_array)
            .and_then(|a| a.first())
            .and_then(Json::as_str)
            .unwrap_or_default();
        let field = explain
            .iter()
            .find(|(_, q)| q == r)
            .or_else(|| explain.iter().find(|(_, q)| q.eq_ignore_ascii_case(r)))
            .map(|(i, _)| *i);
        if field.is_none() && ai.is_none() {
            // A level naming no field of the visual: neither it nor what
            // follows can be shown.
            break;
        }
        out.levels.push(LevelSpec { field, ai });
    }
    let mut node = state.get("root");
    while out.path.len() < MAX_LEVELS {
        let Some(next) = node
            .and_then(|n| n.get("children"))
            .and_then(Json::as_array)
            .and_then(|c| {
                c.iter()
                    .find(|x| x.get("isToggled").and_then(Json::as_bool) == Some(true))
            })
        else {
            break;
        };
        let member = next
            .get("identityValues")
            .and_then(Json::as_array)
            .and_then(|a| a.first())
            .and_then(identity_literal)
            .unwrap_or(LiteralValue::Null);
        out.path.push(member);
        node = Some(next);
    }
    out
}

/// A saved identity value (`{"Literal": {"Value": "'Europe'"}}`).
fn identity_literal(v: &Json) -> Option<LiteralValue> {
    let raw = v
        .get("Literal")
        .or_else(|| v.get("expr").and_then(|e| e.get("Literal")))?
        .get("Value")?
        .as_str()?;
    Literal::new(raw).value().ok()
}

/// `true` if two members are the same (BLANK and `""` are, text compares
/// case-insensitively and numbers across types).
fn same_member(a: &Value, b: &Value) -> bool {
    let empty = |v: &Value| v.is_blank() || v.as_str() == Some("");
    if empty(a) || empty(b) {
        return empty(a) && empty(b);
    }
    ValueKey::from(a) == ValueKey::from(b)
}

/// The highest (High) or lowest (Low) finite value, and the first index
/// holding it.
fn extreme(values: impl IntoIterator<Item = Option<f64>>, ai: DecompSplit) -> Option<(usize, f64)> {
    let mut best: Option<(usize, f64)> = None;
    for (i, x) in values.into_iter().enumerate() {
        let Some(x) = x.filter(|x| x.is_finite()) else {
            continue;
        };
        let better = match (best, ai) {
            (None, _) => true,
            (Some((_, b)), DecompSplit::High) => x > b,
            (Some((_, b)), DecompSplit::Low) => x < b,
        };
        if better {
            best = Some((i, x));
        }
    }
    best
}

fn measure(v: &Value) -> Option<f64> {
    v.as_f64().filter(|x| x.is_finite())
}

/// An AI split's score of a level: its extreme value, or with `relative`
/// its extreme ratio of a member's value to the level's mean (the absolute
/// score when the mean is 0 or there is no value), with the member.
fn score(values: &[Option<f64>], ai: DecompSplit, relative: bool) -> Option<(usize, f64)> {
    if !relative {
        return extreme(values.iter().copied(), ai);
    }
    let xs: Vec<f64> = values
        .iter()
        .filter_map(|x| x.filter(|x| x.is_finite()))
        .collect();
    let mean = xs.iter().sum::<f64>() / xs.len().max(1) as f64;
    if xs.is_empty() || mean == 0.0 {
        return extreme(values.iter().copied(), ai);
    }
    extreme(values.iter().map(|x| x.map(|x| x / mean)), ai)
}

/// The members of one level: `(member, value)` sorted and capped, and the
/// count before the cap.
type Members = (Vec<(Value, Value)>, usize);

/// How members sort: by member (else by value), descending.
#[derive(Debug, Clone, Copy)]
struct Order {
    by_member: bool,
    descending: bool,
}

impl Exec<'_> {
    /// The decomposition tree (see the module docs).
    pub(super) fn decomp(&mut self) -> Result<DataView, VisualQueryError> {
        let visible = self.fields.get(..self.visible).unwrap_or_default();
        let has_role = |f: &PlannedField, role: &str| {
            f.meta.roles.iter().any(|r| r.eq_ignore_ascii_case(role))
        };
        let Some(analyze) = visible
            .iter()
            .position(|f| f.kind == RoleKind::Value && has_role(f, "Analyze"))
        else {
            return Err(self.error("the decomposition tree has no value to analyze"));
        };
        let explain: Vec<(usize, String)> = visible
            .iter()
            .enumerate()
            .filter(|(_, f)| f.group().is_some() && has_role(f, "ExplainBy"))
            .map(|(i, f)| (i, f.meta.query_ref.clone()))
            .collect();
        let states = self
            .visual
            .extra
            .get("expansionStates")
            .map(PropValue::to_json);
        let spec = read_spec(states.as_ref(), &explain);
        let relative = pbi_pbir::objects::text_property(&self.visual.objects, "analysis", "aiMode")
            .is_some_and(|m| m.eq_ignore_ascii_case("relative"));
        let order = self.visual.sort.first().map_or(
            Order {
                by_member: false,
                descending: true,
            },
            |s| Order {
                by_member: explain.iter().any(|(i, _)| {
                    self.fields
                        .get(*i)
                        .is_some_and(|f| same_field(&f.field, &s.field))
                }),
                descending: s.direction == SortDirection::Descending,
            },
        );
        if self.having.is_some() {
            self.warnings.push(
                QueryWarning::new(
                    WarningScope::Visual,
                    "measure filters are not applied to the decomposition tree",
                )
                .not_applied(),
            );
        }
        let root_value = self.root_value(analyze)?;
        if let Some(f) = self.fields.get_mut(analyze)
            && f.meta.data_type.is_none()
        {
            f.meta.data_type = data_type_of(&root_value);
        }
        let mut context = self.filters.context.clone();
        let mut levels: Vec<DecompLevel> = Vec::new();
        let mut used: Vec<usize> = Vec::new();
        let mut any_ai = false;
        for (i, ls) in spec.levels.iter().enumerate() {
            if self.limits.cancel.is_cancelled() {
                return Err(self.error("the query was cancelled").cancelled());
            }
            // The fields of the fixed levels below are not AI candidates.
            let later: Vec<usize> = spec
                .levels
                .iter()
                .skip(i.saturating_add(1))
                .filter(|l| l.ai.is_none())
                .filter_map(|l| l.field)
                .collect();
            let chosen = match ls.ai {
                None => {
                    let Some(f) = ls.field.filter(|f| !used.contains(f)) else {
                        break;
                    };
                    Some((f, self.level_members(f, analyze, &context, order)?))
                }
                Some(ai) => {
                    any_ai = true;
                    let mut best: Option<(f64, usize, Members)> = None;
                    let candidates: Vec<usize> = explain
                        .iter()
                        .map(|(f, _)| *f)
                        .filter(|f| !used.contains(f) && !later.contains(f))
                        .take(MAX_CANDIDATES)
                        .collect();
                    for f in candidates {
                        let members = self.level_members(f, analyze, &context, order)?;
                        let values: Vec<Option<f64>> =
                            members.0.iter().map(|(_, v)| measure(v)).collect();
                        let Some((_, x)) = score(&values, ai, relative) else {
                            continue;
                        };
                        let better = match &best {
                            None => true,
                            Some((b, ..)) => match ai {
                                DecompSplit::High => x > *b,
                                DecompSplit::Low => x < *b,
                            },
                        };
                        if better {
                            best = Some((x, f, members));
                        }
                    }
                    best.map(|(_, f, members)| (f, members))
                }
            };
            let Some((field, (nodes, total))) = chosen else {
                break;
            };
            let Some(col) = self
                .fields
                .get(field)
                .and_then(PlannedField::group)
                .cloned()
            else {
                break;
            };
            let (selected, auto) = match spec.path.get(i) {
                Some(lit) => {
                    let want = coerce_literal(lit, Some(&col.data_type));
                    (nodes.iter().position(|(m, _)| same_member(m, &want)), false)
                }
                None => match ls.ai {
                    Some(ai) => (
                        extreme(nodes.iter().map(|(_, v)| measure(v)), ai).map(|(k, _)| k),
                        true,
                    ),
                    None => (None, false),
                },
            };
            used.push(field);
            let next = selected.and_then(|k| nodes.get(k)).map(|(m, _)| m.clone());
            let cells = nodes
                .into_iter()
                .map(|(m, v)| DecompNode {
                    member: self.cell(m, field, true),
                    value: self.cell(v, analyze, false),
                })
                .collect();
            levels.push(DecompLevel {
                field,
                ai: ls.ai,
                nodes: cells,
                total,
                selected,
                auto: auto && selected.is_some(),
            });
            let Some(member) = next else {
                break;
            };
            context.add(ColumnFilter::equals(col.table, col.column, member));
        }
        if any_ai {
            self.warnings.push(QueryWarning::new(
                WarningScope::Visual,
                "AI split levels: DashCraft picks the Explain-by field holding the highest \
                 (or lowest) value; Power BI may choose another field",
            ));
        }
        let unused = explain.len().saturating_sub(used.len());
        Ok(DataView {
            kind: DataViewKind::Table,
            decomp: Some(DecompTree {
                analyze,
                root: self.cell(root_value, analyze, false),
                levels,
                unused,
            }),
            ..DataView::default()
        })
    }

    /// The analysed value under the visual's filters.
    fn root_value(&self, analyze: usize) -> Result<Value, VisualQueryError> {
        let Some(expr) = self.fields.get(analyze).and_then(PlannedField::value) else {
            return Ok(Value::Blank);
        };
        let rows = self
            .env
            .summarize(&self.filters.context, &[], &[&expr.dax], self.limits)
            .map_err(|e| self.dax_error(e, expr))?;
        Ok(rows
            .into_iter()
            .next()
            .and_then(|r| r.into_iter().next())
            .unwrap_or_default())
    }

    /// The members of Explain-by field `field` with the analysed value in
    /// `context`, sorted and capped (see the module docs).
    fn level_members(
        &mut self,
        field: usize,
        analyze: usize,
        context: &FilterContext,
        order: Order,
    ) -> Result<Members, VisualQueryError> {
        let (Some(col), Some(expr)) = (
            self.fields.get(field).and_then(PlannedField::group),
            self.fields.get(analyze).and_then(PlannedField::value),
        ) else {
            return Ok((Vec::new(), 0));
        };
        let mut rows = self
            .env
            .summarize(context, &[col], &[&expr.dax], self.limits)
            .map_err(|e| self.dax_error(e, expr))?;
        if order.by_member {
            let sort_by = self.level_orders(&[field]).into_iter().next().flatten();
            let first = |r: &Vec<Value>| r.first().cloned().unwrap_or_default();
            rows.sort_by(|a, b| {
                let o = level_cmp(sort_by.as_ref(), &first(a), &first(b));
                if order.descending { o.reverse() } else { o }
            });
        } else {
            sort_rows(&mut rows, &[(1, order.descending)], 1);
        }
        let total = rows.len();
        let cap = MAX_NODES.min(self.limits.max_categories.max(1));
        if rows.len() > cap {
            rows.truncate(cap);
            self.truncated = true;
        }
        let members = rows
            .into_iter()
            .map(|r| {
                let mut it = r.into_iter();
                let member = it.next().unwrap_or_default();
                (member, it.next().unwrap_or_default())
            })
            .collect();
        Ok((members, total))
    }

    fn dax_error(&self, e: DaxError, expr: &ValueExpr) -> VisualQueryError {
        if matches!(e, DaxError::Cancelled) {
            return self.error("the query was cancelled").cancelled();
        }
        let unsupported = e.is_unsupported();
        let mut out = self
            .error(e.to_string())
            .with_field(expr.label.clone())
            .with_dax(expr.source_dax.clone());
        out.unsupported = unsupported;
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn explain() -> Vec<(usize, String)> {
        vec![
            (1, "S.Region".to_owned()),
            (2, "S.Category".to_owned()),
            (3, "S.Channel".to_owned()),
        ]
    }

    fn lvl(r: &str, pinned: bool, ai: Option<&str>) -> Json {
        let mut l = json!({"queryRefs": [format!("S.{r}")], "isCollapsed": true});
        if pinned {
            l["isPinned"] = json!(true);
        }
        if let Some(m) = ai {
            l["AIInformation"] = json!({"method": m, "disabled": false});
        }
        l
    }

    #[test]
    fn saved_states_are_read() {
        // no state: the root only
        assert_eq!(read_spec(None, &explain()), Spec::default());
        // Region expanded, South toggled, then "High value"
        let st = json!([{"roles": ["ExplainBy"], "levels": [
            lvl("Region", true, None), lvl("Channel", true, Some("MaxSplit")), lvl("Category", false, None)],
            "root": {"children": [{"identityValues": [{"Literal": {"Value": "'South'"}}], "isToggled": true}]}}]);
        let s = read_spec(Some(&st), &explain());
        assert_eq!(
            s.levels,
            vec![
                LevelSpec {
                    field: Some(1),
                    ai: None
                },
                LevelSpec {
                    field: Some(3),
                    ai: Some(DecompSplit::High)
                }
            ]
        );
        assert_eq!(s.path, vec![LiteralValue::Text("South".into())]);
        // a blank member and a number on the path; a level naming an
        // unknown field stops the levels
        let st = json!([{"roles": ["ExplainBy"], "levels": [
            lvl("Region", true, None), lvl("Nope", true, None), lvl("Category", true, None)],
            "root": {"children": [{"identityValues": [{"Literal": {"Value": "null"}}], "isToggled": true,
                "children": [{"identityValues": [{"Literal": {"Value": "3L"}}], "isToggled": true}]}]}}]);
        let s = read_spec(Some(&st), &explain());
        assert_eq!(s.levels.len(), 1);
        assert_eq!(s.path, vec![LiteralValue::Null, LiteralValue::Integer(3)]);
        // a disabled AI split is a plain level
        let mut l = lvl("Category", true, Some("MinSplit"));
        l["AIInformation"]["disabled"] = json!(true);
        let st = json!([{"roles": ["ExplainBy"], "levels": [l]}]);
        let s = read_spec(Some(&st), &explain());
        assert_eq!(
            s.levels,
            vec![LevelSpec {
                field: Some(2),
                ai: None
            }]
        );
    }

    #[test]
    fn hostile_states_are_bounded() {
        let mut node =
            json!({"identityValues": [{"Literal": {"Value": "'x'"}}], "isToggled": true});
        for _ in 0..500 {
            node = json!({"identityValues": [{"Literal": {"Value": "'x'"}}], "isToggled": true, "children": [node]});
        }
        let levels: Vec<Json> = (0..100)
            .map(|_| lvl("Region", true, Some("MinSplit")))
            .collect();
        let st = json!([{"roles": ["ExplainBy"], "levels": levels, "root": {"children": [node]}}]);
        let s = read_spec(Some(&st), &explain());
        assert_eq!(s.levels.len(), MAX_LEVELS);
        assert_eq!(s.path.len(), MAX_LEVELS);
        for bad in [
            json!(3),
            json!([1, 2]),
            json!([{"roles": "ExplainBy"}]),
            json!([{"roles": ["ExplainBy"], "levels": 5, "root": []}]),
            json!([{"roles": ["ExplainBy"], "levels": [{"isPinned": true, "queryRefs": [7]}]}]),
        ] {
            let s = read_spec(Some(&bad), &explain());
            assert!(s.levels.is_empty(), "{bad}");
        }
    }

    #[test]
    fn extremes_skip_blanks_and_keep_the_first() {
        let values = [
            Some(5.0),
            None,
            Some(9.0),
            Some(9.0),
            Some(1.0),
            Some(f64::NAN),
        ];
        assert_eq!(extreme(values, DecompSplit::High), Some((2, 9.0)));
        assert_eq!(extreme(values, DecompSplit::Low), Some((4, 1.0)));
        assert_eq!(extreme([], DecompSplit::Low), None);
    }

    #[test]
    fn relative_splits_compare_to_the_level_mean() {
        // a member at 1.9 times its level's mean beats one at 1.8
        let cat = [Some(116.0), Some(29.0), Some(45.6)];
        let mut prod: Vec<Option<f64>> = vec![Some(12.65); 13];
        prod.push(Some(26.2));
        let (_, c) = score(&cat, DecompSplit::High, true).unwrap_or_default();
        let (k, p) = score(&prod, DecompSplit::High, true).unwrap_or_default();
        assert!(p > c, "{p} {c}");
        assert_eq!(k, 13);
        // absolute: the category wins
        assert!(
            score(&cat, DecompSplit::High, false).unwrap_or_default().1
                > score(&prod, DecompSplit::High, false).unwrap_or_default().1
        );
        // a level of zeros has no relative score beyond its absolute one
        assert_eq!(score(&[Some(0.0)], DecompSplit::Low, true), Some((0, 0.0)));
    }

    #[test]
    fn members_compare_like_the_engine() {
        assert!(same_member(
            &Value::string("South"),
            &Value::string("south")
        ));
        assert!(same_member(&Value::Blank, &Value::string("")));
        assert!(same_member(&Value::Integer(3), &Value::Double(3.0)));
        assert!(!same_member(&Value::string("a"), &Value::string("b")));
        assert!(!same_member(&Value::Blank, &Value::Integer(0)));
    }
}
