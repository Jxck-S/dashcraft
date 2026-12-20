//! User-defined DAX functions of the model (TOM `Function`, compatibility
//! level 1702): a named, reusable DAX function that measures, calculated
//! columns, calculated tables and queries call like a built-in one.
//!
//! The expression is the function's definition as the files store it: a
//! parameter list and a body, `(x : NUMERIC, y) => x * y`. TMDL writes each
//! as a `function Name = …` object (in `functions.tmdl`), TMSL as an entry
//! of the model's `functions` array. Properties the model does not type
//! (`sourceLineageTag`, `changedProperty`, extended properties, …) stay in
//! `extra`.

use indexmap::IndexMap;
use serde::{Deserialize, Serialize};

use super::model::Model;
use crate::ids::ObjectId;
use crate::names::names_eq;
use crate::props::{Annotation, Origin, PropertyBag};
use crate::serde_util::is_false;

/// A user-defined function of the model.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Function {
    pub id: ObjectId,
    pub name: String,
    /// The definition, `(parameters) => body`, verbatim.
    pub expression: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub is_hidden: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub lineage_tag: Option<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub annotations: Vec<Annotation>,
    #[serde(skip_serializing_if = "IndexMap::is_empty")]
    pub extra: PropertyBag,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub origin: Option<Origin>,
}

impl Function {
    /// A function named `name` with definition `expression`.
    pub fn new(name: impl Into<String>, expression: impl Into<String>) -> Self {
        Self {
            name: name.into(),
            expression: expression.into(),
            ..Self::default()
        }
    }
}

impl Model {
    /// The user-defined function named `name` (case-insensitive).
    #[must_use]
    pub fn function(&self, name: &str) -> Option<&Function> {
        self.functions.iter().find(|f| names_eq(&f.name, name))
    }
}
