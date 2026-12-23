//! Row-level security "View as": roles whose filters restrict the data and
//! the effective user (Power BI Desktop: Modeling → View as).
//!
//! [`Session::set_view_as`] evaluates each selected role's table filter
//! expressions (DAX, row by row; a filter that reads another table the role
//! secures sees only that table's allowed rows) and builds a
//! restricted copy of the engine ([`pbi_engine::Engine::with_row_security`]:
//! filters propagate along relationships in their security direction; the
//! rows a user sees are the union over the roles). From then on every query
//! of the session — measures, DAX queries, grid pages, SQL, exports and the
//! report visuals that read [`Session::snapshot`] — sees only those rows,
//! and `USERPRINCIPALNAME()`, `USERNAME()`, `USEROBJECTID()` and
//! `CUSTOMDATA()` return the configured user. Refreshes, CSV loads and
//! derived columns work on the unrestricted data and re-apply the view.
//! If a role filter cannot be evaluated after such a change, the view fails
//! closed (every table empty) and [`Session::view_as_error`] says why.
//!
//! A view may also name a perspective ([`ViewAs::perspective`]): front ends
//! then show only the perspective's tables, columns, measures and
//! hierarchies. Perspectives are not security (as in Analysis Services):
//! they restrict no query, so a perspective alone leaves the data as is.
//!
//! A view may name a culture too ([`ViewAs::culture`], M11.7): front ends
//! and renders then show the culture's translated captions instead of the
//! object names. Like a perspective it restricts no query.

use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, PoisonError};

use pbi_dax::EvalContext;
use pbi_engine::{Engine, RoleFilter, SecurityContext, SecurityRole, UserIdentity};
use pbi_model::names::{name_key, names_eq};
use pbi_model::{Diagnostic, Model, Role};
use serde::{Deserialize, Serialize};
use tokio_util::sync::CancellationToken;

use crate::error::SessionError;
use crate::refresh::runtime;
use crate::session::Session;

/// Diagnostic code of a view whose role filters failed.
pub const VIEW_AS_FAILED: &str = "RLS001";

/// "View as" settings.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct ViewAs {
    /// Roles whose row filters apply (model role names). Empty: no
    /// row-level security, only the effective user.
    pub roles: Vec<String>,
    /// `USERPRINCIPALNAME()` and `USERNAME()`; empty text when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_name: Option<String>,
    /// `USEROBJECTID()`; empty text when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub user_object_id: Option<String>,
    /// `CUSTOMDATA()`; BLANK when `None`.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub custom_data: Option<String>,
    /// A perspective (model name) whose objects front ends show. It filters
    /// what is listed, never the data or the queries.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub perspective: Option<String>,
    /// A culture (model culture name, e.g. `pt-PT`) whose translated
    /// captions front ends and renders show. It changes labels only, never
    /// the data or the queries.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub culture: Option<String>,
}

impl ViewAs {
    /// Roles plus an optional user name.
    pub fn roles<S: AsRef<str>>(roles: &[S], user_name: Option<String>) -> Self {
        Self {
            roles: roles.iter().map(|r| r.as_ref().to_owned()).collect(),
            user_name,
            ..Self::default()
        }
    }

    fn identity(&self) -> UserIdentity {
        UserIdentity {
            user_name: self.user_name.clone(),
            user_object_id: self.user_object_id.clone(),
            custom_data: self.custom_data.clone(),
        }
    }
}

/// The tables, columns and measures object-level security hides under a
/// view ("View as" roles whose table permissions set `metadataPermission:
/// none`), by their model names. Hidden objects do not exist for the
/// view's queries.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HiddenObjects {
    /// Hidden tables (with all their columns, measures and hierarchies).
    pub tables: Vec<String>,
    /// Hidden columns of visible tables, as `(table, column)`.
    pub columns: Vec<(String, String)>,
    /// Measures of visible tables that read a hidden table or column
    /// (directly or through other measures), as `(table, measure)`.
    pub measures: Vec<(String, String)>,
}

impl HiddenObjects {
    /// Nothing is hidden.
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.tables.is_empty() && self.columns.is_empty() && self.measures.is_empty()
    }

    /// Whether `table` is hidden.
    #[must_use]
    pub fn hides_table(&self, table: &str) -> bool {
        self.tables.iter().any(|t| names_eq(t, table))
    }

    /// Whether `table[column]` is hidden (also when its table is).
    #[must_use]
    pub fn hides_column(&self, table: &str, column: &str) -> bool {
        self.hides_table(table)
            || self
                .columns
                .iter()
                .any(|(t, c)| names_eq(t, table) && names_eq(c, column))
    }

    /// Whether measure `table[measure]` is hidden (also when its table is).
    #[must_use]
    pub fn hides_measure(&self, table: &str, measure: &str) -> bool {
        self.hides_table(table)
            || self
                .measures
                .iter()
                .any(|(t, m)| names_eq(t, table) && names_eq(m, measure))
    }

    /// `model` without the hidden objects: hidden tables, columns and
    /// measures removed, hierarchy levels on hidden columns removed (and
    /// hierarchies left without levels), relationships touching a hidden
    /// table removed. Relationships on a hidden column of a visible table
    /// stay: they keep filtering.
    #[must_use]
    pub fn restrict(&self, model: &Model) -> Model {
        let mut model = model.clone();
        model.tables.retain(|t| !self.hides_table(&t.name));
        for table in &mut model.tables {
            let name = table.name.clone();
            table.columns.retain(|c| !self.hides_column(&name, &c.name));
            table
                .measures
                .retain(|m| !self.hides_measure(&name, &m.name));
            for hierarchy in &mut table.hierarchies {
                hierarchy
                    .levels
                    .retain(|l| !self.hides_column(&name, &l.column));
            }
            table.hierarchies.retain(|h| !h.levels.is_empty());
        }
        model
            .relationships
            .retain(|r| !self.hides_table(&r.from.table) && !self.hides_table(&r.to.table));
        model
    }
}

/// Object-level security of an active view: what it hides and, built
/// lazily, the session model without it (the model its queries read).
#[derive(Debug, Default)]
pub(crate) struct ObjectView {
    pub hidden: HiddenObjects,
    /// The last restricted model and the session model it was built from.
    restricted: Mutex<Option<(Arc<Model>, Arc<Model>)>>,
}

impl ObjectView {
    fn new(hidden: HiddenObjects) -> Option<Arc<ObjectView>> {
        (!hidden.is_empty()).then(|| {
            Arc::new(ObjectView {
                hidden,
                restricted: Mutex::new(None),
            })
        })
    }

    /// `model` (the session model) without the hidden objects.
    pub fn model(&self, model: &Arc<Model>) -> Arc<Model> {
        let mut cache = self
            .restricted
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        if let Some((source, restricted)) = cache.as_ref()
            && Arc::ptr_eq(source, model)
        {
            return Arc::clone(restricted);
        }
        let restricted = Arc::new(self.hidden.restrict(model));
        *cache = Some((Arc::clone(model), Arc::clone(&restricted)));
        restricted
    }
}

/// An active view: its settings and the restricted engine built for one
/// generation of the session's (unrestricted) engine.
#[derive(Debug)]
pub(crate) struct ActiveView {
    pub view: ViewAs,
    pub engine: Engine,
    pub base_generation: u64,
    pub error: Option<String>,
    /// Object-level security, when the view hides anything.
    pub objects: Option<Arc<ObjectView>>,
}

impl ActiveView {
    /// The view for `base`; a failure fails closed (no rows) with the
    /// error kept. Object-level security that can be worked out still
    /// hides its objects then.
    pub fn build_or_deny(base: &Engine, model: &Model, view: ViewAs) -> ActiveView {
        let base_generation = base.generation();
        match secure(base, model, &view, None) {
            Ok((engine, hidden)) => ActiveView {
                view,
                engine,
                base_generation,
                error: None,
                objects: ObjectView::new(hidden),
            },
            Err(e) => {
                let hidden = hidden_objects(model, &view, false).unwrap_or_default();
                let denied = deny_all(base, &view);
                let engine = hide(&denied, &hidden).unwrap_or(denied);
                ActiveView {
                    engine,
                    view,
                    base_generation,
                    error: Some(e.to_string()),
                    objects: ObjectView::new(hidden),
                }
            }
        }
    }

    pub fn diagnostic(&self) -> Option<Diagnostic> {
        self.error.as_ref().map(|e| {
            Diagnostic::error(
                VIEW_AS_FAILED,
                format!(
                    "View as {}: {e}; every table is shown empty",
                    self.view.roles.join(", ")
                ),
            )
        })
    }
}

/// `view` after a model edit from `old` to `new`: its roles, perspective and
/// culture follow renames (matched by object ID) and deleted ones leave it.
/// `None` when the view had roles, a perspective or a culture and none is
/// left, and no user is set (it stops).
pub(crate) fn follow_roles(old: &Model, new: &Model, mut view: ViewAs) -> Option<ViewAs> {
    let had_roles = !view.roles.is_empty() || view.perspective.is_some() || view.culture.is_some();
    view.culture = view
        .culture
        .take()
        .and_then(|name| match old.culture(&name) {
            Some(was) => new
                .cultures
                .iter()
                .find(|c| c.id == was.id)
                .map(|c| c.name.clone()),
            None => Some(name),
        });
    view.perspective = view
        .perspective
        .take()
        .and_then(|name| match old.perspective(&name) {
            Some(was) => new
                .perspectives
                .iter()
                .find(|p| p.id == was.id)
                .map(|p| p.name.clone()),
            None => Some(name),
        });
    let mut roles: Vec<String> = Vec::with_capacity(view.roles.len());
    for name in &view.roles {
        let renamed = match old.role(name) {
            Some(role) => match new.roles.iter().find(|r| r.id == role.id) {
                Some(now) => now.name.clone(),
                None => continue,
            },
            None => name.clone(),
        };
        if !roles.contains(&renamed) {
            roles.push(renamed);
        }
    }
    view.roles = roles;
    let stopped = had_roles
        && view.roles.is_empty()
        && view.perspective.is_none()
        && view.culture.is_none()
        && view.user_name.is_none()
        && view.user_object_id.is_none()
        && view.custom_data.is_none();
    (!stopped).then_some(view)
}

/// `base` with every table empty (a view whose filters cannot be applied).
fn deny_all(base: &Engine, view: &ViewAs) -> Engine {
    let mut engine = base.clone();
    engine.set_security_context(Some(SecurityContext {
        roles: view.roles.clone(),
        identity: view.identity(),
    }));
    engine.with_row_security(&[]).unwrap_or(engine)
}

/// Builds the restricted engine of `view` from the unrestricted `base`.
///
/// A role filter that reads another table with a filter of the same role
/// (directly, or a table that filter reaches along relationships in their
/// security direction; `RELATED`, `LOOKUPVALUE`, `CALCULATE`, `FILTER`, a
/// measure, …) is evaluated under security: against the data restricted by
/// those filters, its own table keeping all its rows. Filters are evaluated
/// in dependency order; filters that read each other's tables in a cycle
/// fail with [`SessionError::RoleFilterCycle`]. Each role is evaluated on
/// its own (its filters see only its own security), then the rows the
/// roles allow are united.
fn secure(
    base: &Engine,
    model: &Model,
    view: &ViewAs,
    cancel: Option<&CancellationToken>,
) -> Result<(Engine, HiddenObjects), SessionError> {
    let mut engine = base.clone();
    engine.set_security_context(Some(SecurityContext {
        roles: view.roles.clone(),
        identity: view.identity(),
    }));
    if view.roles.is_empty() {
        return Ok((engine, HiddenObjects::default()));
    }
    let hidden = hidden_objects(model, view, true)?;
    let model = Arc::new(model.clone());
    let sources = engine.snapshot().security_sources();
    let mut roles = Vec::with_capacity(view.roles.len());
    for name in &view.roles {
        let role = model
            .role(name)
            .ok_or_else(|| SessionError::UnknownRole(name.clone()))?;
        roles.push(SecurityRole {
            name: role.name.clone(),
            filters: role_filters(&engine, &model, role, &sources, cancel)?,
        });
    }
    let engine = engine.with_row_security(&roles)?;
    let engine = hide(&engine, &hidden)?;
    Ok((engine, hidden))
}

/// What object-level security hides under `view`'s roles.
///
/// Documented behaviour (Microsoft Learn, "Object-level security" for
/// Analysis Services tabular models and for Power BI semantic models):
/// `metadataPermission: none` on a table or column hides it from the role's
/// users as if it did not exist; queries and measures that reference it fail
/// ("cannot be found or may not be used in this expression"); object- and
/// row-level security from different roles cannot be combined (an error at
/// query time, [`SessionError::ObjectSecurityMix`], checked when `strict`).
/// See <https://learn.microsoft.com/fabric/security/service-admin-object-level-security>
/// and <https://learn.microsoft.com/analysis-services/tabular-models/object-level-security>.
///
/// Not documented, our choice until checked against Desktop: with several
/// object-secured roles an object is hidden only when every role hides it
/// (roles grant access; a role without object security hides nothing), and
/// a measure is hidden when it reads a hidden table or column, directly or
/// through other measures.
pub(crate) fn hidden_objects(
    model: &Model,
    view: &ViewAs,
    strict: bool,
) -> Result<HiddenObjects, SessionError> {
    let mut roles: Vec<&Role> = Vec::with_capacity(view.roles.len());
    for name in &view.roles {
        roles.push(
            model
                .role(name)
                .ok_or_else(|| SessionError::UnknownRole(name.clone()))?,
        );
    }
    let secures = |role: &Role| {
        role.table_permissions
            .iter()
            .any(|p| p.hides_table() || !p.hidden_columns().is_empty())
    };
    let filters = |role: &Role| {
        role.table_permissions.iter().any(|p| {
            p.filter_expression
                .as_deref()
                .is_some_and(|e| !e.trim().is_empty())
        })
    };
    if !roles.iter().any(|r| secures(r)) {
        return Ok(HiddenObjects::default());
    }
    if strict {
        for (i, ols) in roles.iter().enumerate() {
            if !secures(ols) {
                continue;
            }
            if let Some(rls) = roles
                .iter()
                .enumerate()
                .find(|(j, r)| *j != i && filters(r))
                .map(|(_, r)| r)
            {
                return Err(SessionError::ObjectSecurityMix {
                    ols_role: ols.name.clone(),
                    rls_role: rls.name.clone(),
                });
            }
        }
    }
    let permissions = |role: &Role, table: &str| {
        role.table_permissions
            .iter()
            .find(|p| names_eq(&p.table, table))
            .cloned()
    };
    let mut hidden = HiddenObjects::default();
    for table in &model.tables {
        let per_role: Vec<_> = roles.iter().map(|r| permissions(r, &table.name)).collect();
        let hides_table = |p: &Option<pbi_model::TablePermission>| {
            p.as_ref()
                .is_some_and(pbi_model::TablePermission::hides_table)
        };
        if per_role.iter().all(hides_table) {
            hidden.tables.push(table.name.clone());
            continue;
        }
        for column in &table.columns {
            let hides = per_role.iter().all(|p| {
                hides_table(p)
                    || p.as_ref().is_some_and(|p| {
                        p.hidden_columns().iter().any(|c| names_eq(c, &column.name))
                    })
            });
            if hides {
                hidden
                    .columns
                    .push((table.name.clone(), column.name.clone()));
            }
        }
    }
    let measure_table: HashMap<String, &str> = model
        .tables
        .iter()
        .flat_map(|t| {
            t.measures
                .iter()
                .map(|m| (name_key(&m.name), t.name.as_str()))
        })
        .collect();
    let mut measures = Vec::new();
    for table in model.tables.iter().filter(|t| !hidden.hides_table(&t.name)) {
        for measure in &table.measures {
            let Ok(read) =
                pbi_dax::transitive_dependencies(model, Some(&table.name), &measure.expression)
            else {
                continue;
            };
            let reads_hidden = read.iter().any(|d| match d {
                pbi_dax::Dependency::Table(t) => hidden.hides_table(t),
                pbi_dax::Dependency::Column { table, column } => hidden.hides_column(table, column),
                pbi_dax::Dependency::Measure(m) => measure_table
                    .get(&name_key(m))
                    .is_some_and(|t| hidden.hides_table(t)),
                pbi_dax::Dependency::Function(_) => false,
            });
            if reads_hidden {
                measures.push((table.name.clone(), measure.name.clone()));
            }
        }
    }
    hidden.measures = measures;
    Ok(hidden)
}

/// `engine` without the tables and columns `hidden` hides.
fn hide(engine: &Engine, hidden: &HiddenObjects) -> Result<Engine, SessionError> {
    if hidden.tables.is_empty() && hidden.columns.is_empty() {
        return Ok(engine.clone());
    }
    let tables: Vec<&str> = hidden.tables.iter().map(String::as_str).collect();
    let columns: Vec<(&str, &str)> = hidden
        .columns
        .iter()
        .map(|(t, c)| (t.as_str(), c.as_str()))
        .collect();
    Ok(engine.with_object_security(&tables, &columns)?)
}

/// The filters of `role`, each evaluated under the role's other filters it
/// depends on (see [`secure`]).
fn role_filters(
    engine: &Engine,
    model: &Arc<Model>,
    role: &Role,
    sources: &HashMap<String, Vec<String>>,
    cancel: Option<&CancellationToken>,
) -> Result<Vec<RoleFilter>, SessionError> {
    let fail = |table: &str, message: String| SessionError::RoleFilter {
        role: role.name.clone(),
        table: table.to_owned(),
        message,
    };
    let mut items: Vec<(&str, &str)> = Vec::new();
    for permission in &role.table_permissions {
        let Some(expression) = permission
            .filter_expression
            .as_deref()
            .filter(|e| !e.trim().is_empty())
        else {
            continue;
        };
        if engine.table(&permission.table).is_err() {
            return Err(fail(
                &permission.table,
                "the table is not loaded".to_owned(),
            ));
        }
        items.push((permission.table.as_str(), expression));
    }
    let deps: Vec<Vec<usize>> = items
        .iter()
        .map(|(table, expression)| filter_dependencies(model, table, expression, &items, sources))
        .collect();
    let mut done: Vec<Option<RoleFilter>> = vec![None; items.len()];
    while done.iter().any(Option::is_none) {
        let ready: Vec<usize> = (0..items.len())
            .filter(|&i| done[i].is_none() && deps[i].iter().all(|&d| done[d].is_some()))
            .collect();
        if ready.is_empty() {
            return Err(SessionError::RoleFilterCycle {
                role: role.name.clone(),
                tables: (0..items.len())
                    .filter(|&i| done[i].is_none())
                    .map(|i| items[i].0.to_owned())
                    .collect(),
            });
        }
        for i in ready {
            let (table, expression) = items[i];
            let snapshot = if deps[i].is_empty() {
                engine.snapshot()
            } else {
                let under = SecurityRole {
                    name: role.name.clone(),
                    filters: deps[i].iter().filter_map(|&d| done[d].clone()).collect(),
                };
                engine
                    .with_row_security_except(&[under], Some(table))?
                    .snapshot()
            };
            let mut ctx = EvalContext::new(snapshot, Arc::clone(model));
            if let Some(token) = cancel {
                ctx = ctx.with_cancellation_token(token.clone());
            }
            let (rows, blank_row) =
                ctx.evaluate_row_filter(table, expression)
                    .map_err(|e| match e {
                        pbi_dax::DaxError::Cancelled => SessionError::Cancelled,
                        other => fail(table, other.to_string()),
                    })?;
            done[i] = Some(RoleFilter {
                table: table.to_owned(),
                rows,
                blank_row,
            });
        }
    }
    Ok(done.into_iter().flatten().collect())
}

/// Indexes of the `items` (the role's filters) whose security reaches a
/// table, other than its own, that the filter on `table` reads. A filter
/// that does not parse depends on nothing (its evaluation reports the
/// error).
fn filter_dependencies(
    model: &Model,
    table: &str,
    expression: &str,
    items: &[(&str, &str)],
    sources: &HashMap<String, Vec<String>>,
) -> Vec<usize> {
    let own = name_key(table);
    let Ok(read) = pbi_dax::transitive_dependencies(model, Some(table), expression) else {
        return Vec::new();
    };
    let mut reached: HashSet<String> = HashSet::new();
    for dependency in &read {
        let Some(read_table) = dependency.table().map(name_key) else {
            continue;
        };
        if read_table == own {
            continue;
        }
        match sources.get(&read_table) {
            Some(from) => reached.extend(from.iter().map(|t| name_key(t))),
            None => {
                reached.insert(read_table);
            }
        }
    }
    items
        .iter()
        .enumerate()
        .filter(|(_, (t, _))| {
            let key = name_key(t);
            key != own && reached.contains(&key)
        })
        .map(|(i, _)| i)
        .collect()
}
impl Session {
    /// Applies "View as": the rows every query sees are restricted by the
    /// row filters of `view.roles` (union over the roles; filters propagate
    /// along relationships in their security direction), and
    /// `USERPRINCIPALNAME()` & co. return `view`'s user. Replaces any
    /// previous view. Roles, the perspective and the culture are matched
    /// case-insensitively; the perspective and the culture restrict no
    /// query.
    ///
    /// # Errors
    /// [`SessionError::UnknownRole`] for a role that is not in the model,
    /// [`SessionError::UnknownPerspective`] for a perspective that is not,
    /// [`SessionError::UnknownCulture`] for a culture that is not,
    /// [`SessionError::RoleFilter`] when a role's filter expression cannot
    /// be evaluated (the previous view stays), [`SessionError::Cancelled`].
    pub async fn set_view_as(
        &self,
        view: ViewAs,
        cancel: CancellationToken,
    ) -> Result<(), SessionError> {
        let handle = runtime()?;
        let model = self.base_model();
        let mut view = view;
        for name in &mut view.roles {
            let role = model
                .role(name)
                .ok_or_else(|| SessionError::UnknownRole(name.clone()))?;
            *name = role.name.clone();
        }
        if let Some(name) = &mut view.perspective {
            let perspective = model
                .perspective(name)
                .ok_or_else(|| SessionError::UnknownPerspective(name.clone()))?;
            *name = perspective.name.clone();
        }
        if let Some(name) = &mut view.culture {
            let culture = model
                .culture(name)
                .ok_or_else(|| SessionError::UnknownCulture(name.clone()))?;
            *name = culture.name.clone();
        }
        let _guard = self.refresh_lock().lock().await;
        let (base, session_model) = self.base_engine_and_model();
        let cancel = cancel.child_token();
        let _stop_on_drop = cancel.clone().drop_guard();
        let (b, v, c) = (base.clone(), view.clone(), cancel.clone());
        let (engine, hidden) = handle
            .spawn_blocking(move || secure(&b, &session_model, &v, Some(&c)))
            .await??;
        self.set_active_view(Some(ActiveView {
            view,
            engine,
            base_generation: base.generation(),
            error: None,
            objects: ObjectView::new(hidden),
        }));
        Ok(())
    }

    /// [`Session::set_view_as`] with roles and a user name
    /// (`USERPRINCIPALNAME()`); an empty `roles` only sets the user.
    ///
    /// # Errors
    /// See [`Session::set_view_as`].
    pub async fn set_effective_roles<S: AsRef<str>>(
        &self,
        roles: &[S],
        user_name: Option<String>,
    ) -> Result<(), SessionError> {
        self.set_view_as(ViewAs::roles(roles, user_name), CancellationToken::new())
            .await
    }

    /// Stops "View as": queries see all rows again and the effective user
    /// is unset.
    pub fn clear_view_as(&self) {
        self.set_active_view(None);
    }

    /// The active "View as" settings, if any.
    #[must_use]
    pub fn view_as(&self) -> Option<ViewAs> {
        self.active_view_settings()
    }

    /// Why the active view shows no rows (its role filters failed after a
    /// refresh or a derived-column change), if it does.
    #[must_use]
    pub fn view_as_error(&self) -> Option<String> {
        self.active_view_error()
    }

    /// What the active view's object-level security hides (empty without a
    /// view or when its roles hide nothing).
    #[must_use]
    pub fn view_as_hidden_objects(&self) -> HiddenObjects {
        self.active_view_hidden()
    }
}
