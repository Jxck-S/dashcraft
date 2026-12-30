//! The v1 command catalog, one module per category. Each command is a unit
//! struct implementing [`Command`](crate::Command); [`catalog`] registers
//! them in catalog order.

pub mod analyze;
pub mod auto_date_time;
pub mod calc_group;
pub mod canvas;
pub mod cultures;
pub mod data;
pub mod dax;
pub mod edit;
pub mod enter_data;
pub mod export;
pub mod field_parameter;
pub mod format;
pub mod functions;
pub mod group;
pub mod inspect;
pub mod kpi;
pub mod lint;
pub mod m;
pub mod merge;
pub mod meta;
pub mod model_settings;
pub mod model_view;
pub mod number_format;
pub mod pdf;
pub mod perspectives;
pub mod recovery;
pub mod render;
pub mod report_edit;
pub mod roles;
pub mod security;
pub mod synonyms;
pub mod template;
pub mod tmdl;
pub mod transform;
pub mod what_if;
pub mod workspace;

use std::sync::Arc;

use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::command::{Category, CommandMeta};
use crate::ctx::Ctx;
use crate::error::OpError;
use crate::registry::Registry;
use crate::workspace::{DocEntry, Workspace};

/// Version that introduced the v1 catalog.
pub const SINCE: &str = "0.3.0";

/// Version that added the commands registered after the v1 catalog shipped.
pub const SINCE_0_4_0: &str = "0.4.0";

/// Version that added the commands registered after 0.4.0.
pub const SINCE_0_5_0: &str = "0.5.0";

/// Version that added the commands registered after 0.5.0.
pub const SINCE_0_6_0: &str = "0.6.0";

/// Version that added the commands registered after 0.6.0.
pub const SINCE_0_7_0: &str = "0.7.0";

/// Version that added the commands registered after 0.7.0.
pub const SINCE_0_8_0: &str = "0.8.0";

/// Defaults of [`CommandMeta`]: agent-safe, read-only, quick.
pub(crate) const BASE: CommandMeta = CommandMeta {
    id: "",
    title: "",
    summary: "",
    category: Category::Meta,
    mutates_document: false,
    long_running: false,
    agent_safe: true,
    writes_files: false,
    invokes_other_commands: false,
    since: SINCE,
    examples: &[],
};

/// The v1 catalog.
#[must_use]
pub fn catalog() -> Registry {
    Registry::new()
        // meta
        .with::<meta::CommandsList>()
        .with::<meta::CommandsDescribe>()
        .with::<meta::CommandsBatch>()
        // workspace
        .with::<workspace::DocDetect>()
        .with::<workspace::DocOpen>()
        .with::<workspace::DocClose>()
        .with::<workspace::DocList>()
        .with::<workspace::DocStatus>()
        .with::<workspace::DocExternalChanges>()
        .with::<workspace::DocReload>()
        .with::<workspace::DocDiff>()
        .with::<merge::MergeFile>()
        .with::<recovery::RecoveryList>()
        .with::<recovery::RecoveryRestore>()
        .with::<recovery::RecoveryDiscard>()
        .with::<template::TemplateList>()
        .with::<template::TemplateApply>()
        // inspect
        .with::<inspect::DocInspect>()
        .with::<inspect::ModelTables>()
        .with::<inspect::ModelMeasures>()
        .with::<inspect::ModelRelationships>()
        .with::<model_view::ModelDiagram>()
        .with::<model_view::ModelExplorer>()
        .with::<inspect::ReportList>()
        .with::<inspect::ReportPages>()
        .with::<inspect::ReportBookmarks>()
        .with::<inspect::ReportVisuals>()
        .with::<inspect::ReportFilters>()
        .with::<security::SecurityRoles>()
        .with::<perspectives::ModelPerspectives>()
        .with::<cultures::ModelCultures>()
        .with::<synonyms::ModelSynonyms>()
        // edit
        .with::<edit::ModelSetMeasureExpression>()
        .with::<edit::ModelObjectRename>()
        .with::<edit::ModelObjectSetDescription>()
        .with::<edit::ModelMeasureCreate>()
        .with::<edit::ModelMeasureUpdate>()
        .with::<edit::ModelMeasureDelete>()
        .with::<edit::ModelMeasureMove>()
        .with::<kpi::ModelMeasureKpiGet>()
        .with::<kpi::ModelMeasureKpiSet>()
        .with::<number_format::ModelFormatCatalog>()
        .with::<number_format::ModelFormatDescribe>()
        .with::<edit::ModelRelationshipCreate>()
        .with::<edit::ModelRelationshipUpdate>()
        .with::<edit::ModelRelationshipDelete>()
        .with::<edit::ModelRelationshipValidate>()
        .with::<edit::ModelRelationshipDetect>()
        .with::<edit::ModelColumnCreate>()
        .with::<edit::ModelColumnUpdate>()
        .with::<edit::ModelColumnDelete>()
        .with::<edit::ModelTableCreate>()
        .with::<edit::ModelTableUpdate>()
        .with::<edit::ModelTableMarkAsDate>()
        .with::<auto_date_time::ModelAutoDateTimeGet>()
        .with::<auto_date_time::ModelAutoDateTimeSet>()
        .with::<model_settings::ModelSettingsGet>()
        .with::<model_settings::ModelSettingsUpdate>()
        .with::<edit::ModelTableDelete>()
        .with::<enter_data::ModelEnterData>()
        .with::<enter_data::ModelEnterDataUpdate>()
        .with::<enter_data::ModelEnterDataGet>()
        .with::<group::ModelGroupCreate>()
        .with::<group::ModelGroupUpdate>()
        .with::<group::ModelGroupGet>()
        .with::<calc_group::ModelCalcGroupCreate>()
        .with::<calc_group::ModelCalcGroupUpdate>()
        .with::<calc_group::ModelCalcGroupGet>()
        .with::<calc_group::ModelCalcGroupDelete>()
        .with::<calc_group::ModelCalcItemCreate>()
        .with::<calc_group::ModelCalcItemUpdate>()
        .with::<calc_group::ModelCalcItemDelete>()
        .with::<calc_group::ModelCalcItemMove>()
        .with::<field_parameter::ModelFieldParameterCreate>()
        .with::<field_parameter::ModelFieldParameterUpdate>()
        .with::<field_parameter::ModelFieldParameterGet>()
        .with::<what_if::ModelWhatIfCreate>()
        .with::<what_if::ModelWhatIfUpdate>()
        .with::<what_if::ModelWhatIfGet>()
        .with::<roles::SecurityRoleCreate>()
        .with::<roles::SecurityRoleUpdate>()
        .with::<roles::SecurityRoleDelete>()
        .with::<roles::SecurityRoleSetTablePermission>()
        .with::<roles::SecurityRoleSetObjectPermission>()
        .with::<perspectives::ModelPerspectiveCreate>()
        .with::<perspectives::ModelPerspectiveUpdate>()
        .with::<perspectives::ModelPerspectiveDelete>()
        .with::<cultures::ModelCultureCreate>()
        .with::<cultures::ModelCultureDelete>()
        .with::<cultures::ModelTranslationSet>()
        .with::<synonyms::ModelSynonymsSet>()
        .with::<functions::ModelFunctionCreate>()
        .with::<functions::ModelFunctionUpdate>()
        .with::<functions::ModelFunctionDelete>()
        .with::<edit::ModelHierarchyCreate>()
        .with::<edit::ModelHierarchyDelete>()
        .with::<edit::ModelHierarchyUpdate>()
        .with::<edit::ModelDependencies>()
        .with::<model_view::ModelDiagramUpdate>()
        .with::<edit::ReportVisualMove>()
        .with::<edit::ReportVisualResize>()
        .with::<report_edit::ReportVisualWells>()
        .with::<report_edit::ReportVisualAdd>()
        .with::<report_edit::ReportVisualDelete>()
        .with::<report_edit::ReportVisualChangeType>()
        .with::<report_edit::ReportVisualAddField>()
        .with::<report_edit::ReportVisualRemoveField>()
        .with::<report_edit::ReportVisualMoveField>()
        .with::<format::ReportVisualFormatCatalog>()
        .with::<format::ReportVisualSetProperty>()
        .with::<format::ReportVisualResetProperty>()
        .with::<report_edit::ReportPageAdd>()
        .with::<report_edit::ReportPageRename>()
        .with::<report_edit::ReportPageDelete>()
        .with::<edit::ReportStatePersist>()
        .with::<edit::DocumentApplyEdits>()
        .with::<edit::DocumentUndo>()
        .with::<edit::DocumentRedo>()
        .with::<edit::DocumentHistory>()
        .with::<edit::DocumentSave>()
        .with::<edit::DocumentSaveAs>()
        // lint
        .with::<lint::DocLint>()
        .with::<analyze::ModelAnalyze>()
        // data
        .with::<data::DataRefresh>()
        .with::<data::DataTables>()
        .with::<data::DataPage>()
        .with::<data::DataColumnStats>()
        .with::<data::DataLoadCsv>()
        .with::<data::DataInspectXlsx>()
        .with::<data::DataLoadXlsx>()
        .with::<data::DataAddDerivedColumn>()
        .with::<data::DataRemoveDerivedColumn>()
        .with::<security::SecurityViewAs>()
        // dax
        .with::<dax::DaxQuery>()
        .with::<dax::DaxEvaluateMeasure>()
        .with::<dax::MeasuresValues>()
        .with::<dax::DaxDiagnostics>()
        .with::<dax::DaxSignatureHelp>()
        .with::<dax::DaxHover>()
        .with::<dax::DaxComplete>()
        .with::<dax::DaxTokens>()
        .with::<dax::DaxReferences>()
        .with::<dax::DaxFormat>()
        // m
        .with::<m::MDiagnostics>()
        .with::<m::MHover>()
        .with::<m::MSignatureHelp>()
        .with::<m::MComplete>()
        .with::<m::MFormat>()
        .with::<m::MPreview>()
        .with::<tmdl::TmdlDiagnostics>()
        .with::<tmdl::TmdlComplete>()
        .with::<tmdl::TmdlHover>()
        .with::<tmdl::TmdlFormat>()
        // render
        .with::<render::RenderPage>()
        .with::<render::RenderVisual>()
        // canvas
        .with::<canvas::CanvasRender>()
        .with::<canvas::CanvasClick>()
        .with::<canvas::CanvasScroll>()
        .with::<canvas::CanvasSetSlicer>()
        .with::<canvas::CanvasSetRange>()
        .with::<canvas::CanvasSetRelativeDate>()
        .with::<canvas::CanvasFocus>()
        .with::<canvas::CanvasShowAsTable>()
        .with::<canvas::CanvasSetSpotlight>()
        .with::<canvas::CanvasSortVisual>()
        .with::<canvas::CanvasClearSelections>()
        .with::<canvas::CanvasApplySlicers>()
        .with::<canvas::CanvasSetSlicerSearch>()
        .with::<canvas::CanvasToggleMatrixRow>()
        .with::<canvas::CanvasClosePopups>()
        .with::<canvas::CanvasReset>()
        .with::<canvas::CanvasApplyBookmark>()
        .with::<canvas::CanvasTooltip>()
        .with::<canvas::CanvasTooltipPage>()
        .with::<canvas::CanvasContextMenu>()
        .with::<canvas::CanvasDrill>()
        .with::<canvas::CanvasDrillthroughTargets>()
        .with::<canvas::CanvasDrillthrough>()
        .with::<canvas::CanvasState>()
        // export / convert
        .with::<export::ExportTable>()
        .with::<export::ExportVisualData>()
        .with::<export::ExportModel>()
        .with::<pdf::ExportPdf>()
        .with::<export::ConvertPbip>()
        .with::<export::ConvertPbit>()
        .with::<export::ConvertPbix>()
        // transform
        .with::<transform::TextParsePeople>()
        .with::<transform::TextPreviewPeople>()
}

/// Parameters of commands that only need a document.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct DocParams {
    /// The document id returned by `doc.open` (`d1`, …).
    pub doc_id: String,
}

/// The document `id` of `ws`.
pub(crate) fn doc(ws: &Workspace, id: &str) -> Result<Arc<DocEntry>, OpError> {
    ws.get(id)
}

/// The document, its data loaded (automatic first refresh).
pub(crate) async fn loaded_doc(
    ws: &Workspace,
    id: &str,
    ctx: &Ctx,
) -> Result<Arc<DocEntry>, OpError> {
    let entry = ws.get(id)?;
    entry.ensure_loaded(ctx).await?;
    Ok(entry)
}

/// Rejects limits above `max` with a helpful message.
pub(crate) fn bounded(name: &str, value: usize, max: usize) -> Result<usize, OpError> {
    if value > max {
        Err(OpError::invalid_params(format!(
            "{name} is {value}; the maximum is {max}"
        )))
    } else {
        Ok(value)
    }
}

/// Milliseconds since `start`.
pub(crate) fn millis(start: std::time::Instant) -> u64 {
    u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX)
}
