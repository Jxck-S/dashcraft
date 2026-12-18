//! The linter over a session: `pbi_core`'s rules on the current (edited)
//! document plus the ones that need the loaded data (LINT022).

use pbi_core::lint::{Finding, LintOptions, LintReport, lint, rules};
use pbi_model::{Document, Severity, dax_column_ref};

use crate::session::Session;

impl Session {
    /// Lints the document as it is now, edits included: every
    /// [`pbi_core::lint`] rule plus LINT022 (a sort-by column with more than
    /// one value for a value of the column it sorts), checked on the tables
    /// with data loaded.
    #[must_use]
    pub fn lint(&self, opts: &LintOptions) -> LintReport {
        let opened = self.opened();
        let mut report = lint(&opened, opts);
        if opts.is_enabled(rules::SORT_BY_NOT_UNIQUE) {
            report.merge(self.sort_by_findings(&opened.document), opts);
        }
        report
    }

    /// LINT022 over the loaded data.
    fn sort_by_findings(&self, doc: &Document) -> Vec<Finding> {
        let Some(model) = &doc.model else {
            return Vec::new();
        };
        let mut out = Vec::new();
        for t in &model.tables {
            for c in &t.columns {
                let Some(sort_by) = c.sort_by_column.as_deref() else {
                    continue;
                };
                let Some(by) = t.column(sort_by) else {
                    continue;
                };
                if by.id == c.id {
                    continue;
                }
                let Ok(Some(conflict)) = self.sort_by_conflict(&t.name, &c.name, &by.name) else {
                    continue;
                };
                let [first, second] = &conflict.sort_values;
                out.push(
                    Finding::new(
                        rules::SORT_BY_NOT_UNIQUE,
                        Severity::Error,
                        format!(
                            "column `{}` sorts by `{}`, which has more than one value for `{}` (`{first}` and `{second}`) in the loaded data",
                            dax_column_ref(&t.name, &c.name),
                            dax_column_ref(&t.name, &by.name),
                            conflict.value
                        ),
                    )
                    .at(c.origin.clone())
                    .on(c.id)
                    .suggest(Some(format!(
                        "sort by a column with one value per `{}` value, or remove `sortByColumn`",
                        c.name
                    ))),
                );
            }
        }
        out
    }
}
