//! The visual formatting property catalog (M19, the Format pane) as the
//! renderer sees it.
//!
//! The descriptors live in [`pbi_pbir::format_catalog`]; this module adds
//! what needs the theme: the **effective** value of a property (the
//! visual's value, else the report theme's `visualStyles`, else the
//! built-in default, resolved exactly as the renderer resolves it) and the
//! bundled-font check of the font pickers.
//!
//! The `format_catalog` integration tests render every descriptor on the
//! Acme Outfitters example: an implemented descriptor must change the
//! render of at least one visual of each type it applies to, a planned one
//! must not change any.

pub use pbi_pbir::format_catalog::{
    BUNDLED_FONT_FAMILIES, ColorValue, DefaultValue, EnumOption, EnumValue, Family, FormatValue,
    PropertyDescriptor, Scope, SelectorKind, Status, Tab, ValueError, ValueKind, catalog, decode,
    encode, find, for_visual_type, is_supported, normalize_hex,
};

pub use pbi_pbir::objects::{ObjectsEditError, property_for, remove_property, set_property};

use crate::theme::{ObjectScope, ThemeResolver, VisualProps};

/// The theme color swatches of the color pickers: `(ThemeDataColor id,
/// #RRGGBB)` for white (0), black (1) and the theme's first data colors.
pub fn theme_swatches(theme: &ThemeResolver) -> Vec<(i64, String)> {
    (0..10)
        .filter_map(|id| {
            pbi_pbir::resolve_theme_data_color(theme.theme().json(), id, 0.0).map(|h| (id, h))
        })
        .collect()
}

/// The effective value of `desc` for a visual (its own value, else the
/// theme, else the built-in default table of [`crate::theme`]), or `None`
/// when it is automatic (derived from text classes, the visual type or the
/// data). Per-measure descriptors have no single effective value.
pub fn effective_value(props: &VisualProps<'_>, desc: &PropertyDescriptor) -> Option<FormatValue> {
    if desc.selector != SelectorKind::None {
        return None;
    }
    let lookup = props.scope(match desc.scope {
        Scope::Objects => ObjectScope::Objects,
        Scope::Container => ObjectScope::Container,
    });
    let (o, p) = (desc.object, desc.property);
    let value = match desc.kind {
        ValueKind::Bool => lookup.bool(o, p).map(FormatValue::Bool),
        ValueKind::Number { .. } | ValueKind::Integer { .. } | ValueKind::FontSize => {
            lookup.number(o, p).map(FormatValue::Number)
        }
        ValueKind::Text | ValueKind::FontFamily => lookup.text(o, p).map(FormatValue::Text),
        ValueKind::Enum(options) => {
            let numeric = options
                .iter()
                .any(|opt| matches!(opt.value, EnumValue::Number(_)));
            if numeric {
                lookup.number(o, p).map(FormatValue::Number)
            } else {
                lookup.text(o, p).map(FormatValue::Text)
            }
        }
        ValueKind::Color => lookup
            .color(o, p)
            .map(|c| FormatValue::Color(ColorValue::Hex(c.to_hex()))),
    };
    value.or_else(|| default_value(desc))
}

/// The catalog default as a value (`None` for [`DefaultValue::Auto`]).
pub fn default_value(desc: &PropertyDescriptor) -> Option<FormatValue> {
    match desc.default {
        DefaultValue::Auto => None,
        DefaultValue::Bool(b) => Some(FormatValue::Bool(b)),
        DefaultValue::Number(n) => Some(FormatValue::Number(n)),
        DefaultValue::Text(t) => Some(FormatValue::Text(t.to_owned())),
        DefaultValue::Color(c) => Some(FormatValue::Color(ColorValue::Hex(c.to_owned()))),
    }
}

/// `true` if `family` renders with a bundled font that matches it
/// ([`BUNDLED_FONT_FAMILIES`]; case-insensitive, quotes ignored). Other
/// families render with a substitute (Selawik).
pub fn is_bundled_font(family: &str) -> bool {
    let f = family.trim().trim_matches('\'').trim();
    BUNDLED_FONT_FAMILIES
        .iter()
        .any(|b| b.eq_ignore_ascii_case(f))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::theme::ThemeResolver;
    use serde_json::{Value, json};

    #[test]
    fn effective_values_follow_visual_theme_and_defaults() {
        let r = ThemeResolver::default();
        let container =
            json!({"border": [{"properties": {"show": {"expr": {"Literal": {"Value": "true"}}}}}]});
        let props = r.props("tableEx", &Value::Null, &container);
        let show = find("tableEx", "border", "show").unwrap();
        assert_eq!(effective_value(&props, show), Some(FormatValue::Bool(true)));
        let color = find("tableEx", "border", "color").unwrap();
        assert_eq!(
            effective_value(&props, color),
            Some(FormatValue::Color(ColorValue::Hex("#000000".into())))
        );
        // Built-in per-type default: tables have no title.
        let title = find("tableEx", "title", "show").unwrap();
        assert_eq!(
            effective_value(&props, title),
            Some(FormatValue::Bool(false))
        );
        let line = r.props("lineChart", &Value::Null, &Value::Null);
        assert_eq!(
            effective_value(&line, find("lineChart", "title", "show").unwrap()),
            Some(FormatValue::Bool(true))
        );
        // Automatic: derived from the theme's text classes.
        let size = find("lineChart", "legend", "fontSize").unwrap();
        assert_eq!(effective_value(&line, size), None);
    }

    #[test]
    fn bundled_fonts() {
        assert!(is_bundled_font("Segoe UI"));
        assert!(is_bundled_font("'calibri'"));
        assert!(!is_bundled_font("DIN"));
        assert!(!is_bundled_font("Arial"));
    }
}
