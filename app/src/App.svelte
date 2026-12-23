<script lang="ts">
  import { onMount, tick, untrack } from 'svelte'
  import type { ExplainTarget } from './components/ai/ExplainPane.svelte'
  import CsvDialog from './components/CsvDialog.svelte'
  import Modal from './components/Modal.svelte'
  import DeleteDialog from './components/DeleteDialog.svelte'
  import DiagnosticsPanel from './components/DiagnosticsPanel.svelte'
  import DropOverlay from './components/DropOverlay.svelte'
  import Icon from './components/Icon.svelte'
  import PowerQueryDialog from './components/PowerQueryDialog.svelte'
  import PropertiesPane, { type CalcGroupPropertyEdit, type CalcItemField, type FormatPropertyEdit, type MultiPropertyEdit, type PropertyEdit, type SynonymsPropertyEdit } from './components/PropertiesPane.svelte'
  import { synonymFields, synonymsMessage, synonymsParams, type SynonymField, type SynonymObject } from './lib/synonyms'
  import RefreshPanel from './components/RefreshPanel.svelte'
  import RelationshipsDialog from './components/RelationshipsDialog.svelte'
  import DateTableDialog from './components/DateTableDialog.svelte'
  import EnterDataDialog from './components/EnterDataDialog.svelte'
  import GroupDialog from './components/GroupDialog.svelte'
  import FieldParameterDialog from './components/FieldParameterDialog.svelte'
  import NumericRangeDialog from './components/NumericRangeDialog.svelte'
  import KpiDialog from './components/KpiDialog.svelte'
  import Toasts, { type Toast } from './components/Toasts.svelte'
  import ViewAsDialog from './components/ViewAsDialog.svelte'
  import ManageRolesDialog from './components/ManageRolesDialog.svelte'
  import PerspectivesDialog from './components/PerspectivesDialog.svelte'
  import TranslationsDialog from './components/TranslationsDialog.svelte'
  import DataPane, { fieldKey, type DataTarget } from './components/panes/DataPane.svelte'
  import ModelExplorer from './components/panes/ModelExplorer.svelte'
  import BookmarksPane from './components/panes/BookmarksPane.svelte'
  import FiltersPane from './components/panes/FiltersPane.svelte'
  import SelectionPane from './components/panes/SelectionPane.svelte'
  import VisualizationsPane, { type SelectedModelField } from './components/panes/VisualizationsPane.svelte'
  import Backstage, { type BackstageSection } from './components/shell/Backstage.svelte'
  import FormulaBar from './components/shell/FormulaBar.svelte'
  import PageTabs from './components/shell/PageTabs.svelte'
  import Pane from './components/shell/Pane.svelte'
  import Ribbon from './components/shell/Ribbon.svelte'
  import StatusBar, { type DataStatus, type StatusZoom } from './components/shell/StatusBar.svelte'
  import TitleBar, { type QatAction, type SearchItem } from './components/shell/TitleBar.svelte'
  import ViewRail from './components/shell/ViewRail.svelte'
  import DaxQueryView, { newTab, type DaxTab } from './components/views/DaxQueryView.svelte'
  import ModelView from './components/views/ModelView.svelte'
  import ReportView from './components/views/ReportView.svelte'
  import TableView, { type TableInfo } from './components/views/TableView.svelte'
  import TmdlView from './components/views/TmdlView.svelte'
  import * as ai from './lib/ai'
  import * as backend from './lib/backend'
  import type {
    BlobMapDto,
    BookmarkOut,
    CanvasAction,
    ColumnDto,
    CsvLoad,
    DocumentHistory,
    Edit,
    FilterSpec,
    HierarchyDto,
    MeasureDto,
    MeasureValue,
    ObjectDetailsDto,
    PageDto,
    RecentFileDto,
    RefreshSource,
    RenderedPage,
    SecurityRoles,
    TableDto,
    TableStatus,
    TmdlViewDto,
    ViewAsResult,
  } from './lib/backend'
  import { applyProgress, applyReport, newRun, runProgress, stopRun, type RefreshRun } from './lib/data'
  import * as editing from './lib/editing'
  import * as modeling from './lib/modeling'
  import * as enterData from './lib/enterData'
  import * as tableview from './lib/tableview'
  import * as groups from './lib/groups'
  import * as calcGroups from './lib/calcGroups'
  import * as fieldParameters from './lib/fieldParameters'
  import * as whatIf from './lib/whatIf'
  import { columnDeleteBlocker, relationshipName, type DeleteKind, type DeletionCheck } from './lib/deletion'
  import { debounce, toProblems, type Problem } from './lib/problems'
  import { securedTree } from './lib/ols'
  import { perspectiveTree, viewAsLabel } from './lib/perspectives'
  import { viewTranslations } from './lib/translations'
  import * as formats from './lib/formatString'
  import { baseName, formatTimestamp, plural } from './lib/format'
  import { daxColumnRef, daxTableRef, findHierarchy, ownerTables, type LoadedDocument, type SelectedId } from './lib/model'
  import { ops, type AiPreviewParams, type AiStatusOut, type CalcGroupOut, type CreateWhatIfParams, type CultureEditOut, type DateTableValidationOut, type DependentOut, type DiagramOperation, type FieldParameterFieldParam, type FieldParameterOut, type GroupGetOut, type KpiGetOut, type KpiSetParams, type ModelCulturesOut, type ModelDiagramOut, type ModelSynonymsOut, type PerspectiveEditOut, type PerspectiveOut, type RelationshipEditParam, type RoleEditOut } from './lib/ops'
  import { buildRibbon, type FormatTarget, type RibbonSelection } from './lib/ribbon'
  import { tabButtons, type MenuItem, type ViewId, type ZoomMode } from './lib/shell'

  // ---------------------------------------------------------------------------------------------
  // State
  // ---------------------------------------------------------------------------------------------

  // DTOs are replaced wholesale, never mutated: no deep reactivity needed.
  let doc = $state.raw<LoadedDocument | null>(null)
  let activeView = $state<ViewId>('report')
  let selected = $state<SelectedId>(null)
  let lastTableId = $state<number | null>(null)
  let details = $state.raw<ObjectDetailsDto | null>(null)
  let detailsLoading = $state(false)
  let detailsError = $state<string | null>(null)
  let busy = $state(false)
  let busyLabel = $state('')
  let dragActive = $state(false)
  let diagnosticsOpen = $state(false)
  let diagnosticsTab = $state<'diagnostics' | 'problems' | 'detection'>('diagnostics')
  /** The linter's findings on the document as edited (`doc.lint` after each edit); `null` until it ran. */
  let problems = $state.raw<Problem[] | null>(null)
  let linting = $state(false)
  /** A burst of edits (typing in the formula bar, undo after undo) lints once. */
  const LINT_DELAY_MS = 400
  let version = $state('')
  let status = $state<{ message: string; isError: boolean }>({ message: 'Ready', isError: false })
  let toasts = $state<Toast[]>([])

  // Shell: ribbon, backstage (File), panes.
  let ribbonTab = $state('home')
  let ribbonCollapsed = $state(false)
  let backstage = $state<BackstageSection | null>(null)
  let recent = $state.raw<RecentFileDto[]>([])
  let panes = $state({ filters: true, bookmarks: false, selection: false, properties: false })
  let collapsed = $state({ filters: false, viz: false, data: false, bookmarks: false, selection: false, properties: false, explain: false })

  // Data session: table statuses, a version bumped on every data change, the refresh run.
  let statuses = $state.raw<TableStatus[]>([])
  let dataVersion = $state(0)
  let run = $state.raw<RefreshRun | null>(null)
  let refreshPanelOpen = $state(false)
  let blobMap = $state.raw<BlobMapDto | null>(null)
  let csvTarget = $state<{ table: string; reason: string | null } | null>(null)
  // The data shown comes from the PBIP local data cache (`.pbi/cache.abf`), loaded on open.
  let cacheNote = $state<{ asOf: string | null } | null>(null)
  // A template (PBIT) with parameters was refreshed on open with the values saved in it.
  let templateNote = $state(false)

  // Report view.
  let reportId = $state<number | null>(null)
  let pageId = $state<number | null>(null)
  let selectedVisualId = $state<number | null>(null)
  let zoomMode = $state<ZoomMode>('fitPage')
  let zoomPercent = $state(100)
  let effectiveZoom = $state(100)
  let canvasMode = $state<'wireframe' | 'outline'>('wireframe')
  let pageFilters = $state.raw<FilterSpec | null>(null)
  let measureValues = $state.raw<Map<number, string> | null>(null)
  // Interactive canvas: the last render of the current page (selections, effective filters,
  // Reset to default), a render made outside the canvas, the page navigation history (Back
  // buttons) and a web link waiting for the user (never opened automatically).
  let canvasInfo = $state.raw<RenderedPage | null>(null)
  let canvasIncoming = $state.raw<RenderedPage | null>(null)
  let canvasFilters = $state.raw<FilterSpec | null>(null)
  /** Pages left by navigation and drillthrough, for Back (a cross-report drillthrough changes the report). */
  let navHistory = $state<{ report: number; page: number }[]>([])
  let webLink = $state<string | null>(null)
  // Bookmarks pane: the report's bookmarks (loaded when the pane opens), the last one applied and
  // the slideshow's position.
  let bookmarks = $state.raw<BookmarkOut[] | null>(null)
  let bookmarksError = $state<string | null>(null)
  let bookmarksKey: string | null = null
  let activeBookmark = $state<string | null>(null)
  let slideshow = $state<number | null>(null)
  let slideshowBar = $state<HTMLDivElement | null>(null)

  // Table view.
  let tableMode = $state<'grid' | 'schema'>('grid')
  let tableInfo = $state.raw<TableInfo | null>(null)
  let parsePeopleRequest = $state<string | null>(null)

  // Model view.
  let diagram = $state.raw<ModelDiagramOut | null>(null)
  let modelZoom = $state(100)
  let modelFitToken = $state(0)

  // DAX query view (tabs survive view switches).
  let daxTabs = $state<DaxTab[]>([])
  let daxActive = $state(1)
  let daxSeq = 0
  let daxView = $state<ReturnType<typeof DaxQueryView>>()

  // TMDL view.
  let tmdl = $state.raw<TmdlViewDto | null>(null)
  let tmdlError = $state<string | null>(null)
  let tmdlLoading = $state(false)
  let tmdlPath = $state<string | null>(null)

  // Dialogs.
  let powerQuery = $state<{ initial: number | null } | null>(null)
  let relationshipsOpen = $state(false)
  /** A column dropped on a column in the Model view: the Create relationship dialog, prefilled. */
  let relationshipDraft = $state<modeling.RelationshipDraft | null>(null)
  /** The Model view's Data pane shows the tables (`tables`) or the Model explorer (`model`). */
  let dataPaneTab = $state<'tables' | 'model'>('tables')
  /** Mark as date table / Date table settings: the table's id. */
  let dateTableId = $state<number | null>(null)
  /** Enter data: the Create Table dialog, for a new table or an Enter-data table's content. */
  let enterDataDialog = $state.raw<{ key: number; tableId: number | null; name: string; grid: enterData.EnterDataGrid } | null>(null)
  let enterDataSeq = 0
  /** New group / Edit groups: the Groups dialog for a column (model.group.get) and the table's other names. */
  let groupDialog = $state.raw<{ key: number; info: GroupGetOut; taken: string[] } | null>(null)
  let groupSeq = 0
  /** Modeling → New parameter → Fields: the Parameters dialog, for a new field parameter (`info` null) or an existing one (M11.2). */
  let fieldParamDialog = $state.raw<{ key: number; info: FieldParameterOut | null } | null>(null)
  let fieldParamSeq = 0
  /** Modeling → New parameter → Numeric range: the dialog (`key` remounts it). */
  let whatIfDialog = $state.raw<{ key: number; page: { report: string; page: string; displayName: string } | null } | null>(null)
  /** The selected (or Table view) table when it is a field parameter (`model.fieldParameter.get`). */
  let fieldParameter = $state.raw<{ tableId: number; name: string } | null>(null)
  /** The KPI dialog: the measure and its KPI (`model.measure.kpi.get`). */
  let kpiDialog = $state.raw<{ measureId: number; name: string; current: KpiGetOut; measures: string[] } | null>(null)
  /** The currencies and date/time formats of the Formatting controls (`model.format.catalog`). */
  let formatCatalog = $state.raw<formats.FormatCatalog | null>(null)
  /** The measure whose formula bar shows its format string expression (Measure / Format list). */
  let formulaFormatOf = $state<number | null>(null)

  // Editing: undo / redo and unsaved edits (`doc.history`), a save in progress, and a question
  // waiting for the user (save before closing, a file changed on disk, Save as).
  type Choice = { id: string; label: string; primary?: boolean }
  let history = $state.raw<DocumentHistory | null>(null)
  let saving = $state(false)
  let question = $state.raw<{ title: string; text: string[]; choices: Choice[]; resolve: (id: string | null) => void } | null>(null)
  let stepping = false
  /** The delete confirmation waiting for the user (M10.1): the dry run's answer. */
  let deletion = $state.raw<{ check: DeletionCheck; resolve: (confirmed: boolean) => void } | null>(null)

  /** The formula bar's object: a measure, a calculated column, a calculated table or a calculation item (`id`: its group's table), or a new one not created yet. */
  type Formula = { id: number; target: 'measure' | 'column' | 'table' | 'calcItem' | 'new'; name: string; expression: string; kind: string; formatStringDefinition?: string | null }
  /** The selected calculation group (`model.calcGroup.get`) and calculation item (M11.1); items have no object id. */
  let calcGroup = $state.raw<CalcGroupOut | null>(null)
  let calcItem = $state.raw<{ tableId: number; name: string } | null>(null)
  /**
   * New column, New measure or New table: what to create, its home table (not for a table) and its
   * starting name, until the formula bar commits (`model.column.create`, `model.measure.create`,
   * `model.table.create`) or cancels.
   */
  type NewObject = { key: number; kind: 'column' | 'measure' | 'table'; table: string | null; name: string }
  const NEW_OBJECT_KINDS: Record<NewObject['kind'], string> = { column: 'Calculated column', measure: 'Measure', table: 'Calculated table' }
  let newObject = $state.raw<NewObject | null>(null)
  let newObjectSeq = 0
  /** The Data pane's multi-selection (Ctrl/Shift+click): two or more fields, edited together. */
  let multiSelected = $state.raw<number[]>([])
  /** The hierarchy or level renamed in place in the Data pane. */
  let renaming = $state<number | null>(null)
  type PropertyField = Parameters<PropertyEdit['commit']>[0]
  const FIELD_NAMES: Record<PropertyField, string> = { description: 'description', displayFolder: 'display folder', formatString: 'format string' }

  function fieldPatch(field: PropertyField, value: string): { description?: string; displayFolder?: string; formatString?: string } {
    return { [field]: value }
  }

  // Row-level security (Modeling → View as): the model's roles and the view in effect.
  let security = $state.raw<SecurityRoles | null>(null)
  let viewAsOpen = $state(false)
  let manageRolesOpen = $state(false)
  let perspectivesOpen = $state(false)
  /** The model's perspectives (`model.perspectives`), `null` until read. */
  let perspectives = $state.raw<PerspectiveOut[] | null>(null)
  let translationsOpen = $state(false)
  /** The model's cultures and translatable objects (`model.cultures`), `null` until read. */
  let cultures = $state.raw<ModelCulturesOut | null>(null)
  /** The model's Q&A synonyms per culture (`model.synonyms`), `null` until read. */
  let synonyms = $state.raw<ModelSynonymsOut | null>(null)
  let stoppingViewAs = $state(false)

  // Opt-in AI (pbi-ai; off by default): status, Options → AI, the Explain pane, Suggest a measure
  // and the consent dialog (the only place a consent is granted, after showing the request).
  let aiStatus = $state.raw<AiStatusOut | null>(null)
  let aiDemo = $state(false)
  let optionsOpen = $state(false)
  let optionsPage = $state<'ai' | 'autoRecovery' | 'dataLoad'>('ai')
  /** Unsaved edits of an earlier session that ended without saving (Document recovery). */
  let recovery = $state.raw<backend.RecoveryJournal[] | null>(null)
  /** The journal being restored or discarded. */
  let recoveryPending = $state<string | null>(null)
  /** Project files of the open PBIP project changed on disk by another program (the notification bar). */
  let external = $state.raw<{ docId: string; changes: backend.FileChange[]; key: string } | null>(null)
  /** The external changes "Keep mine" dismissed (their key); the bar comes back when others appear. */
  let externalKept = $state<string | null>(null)
  let reloading = $state(false)
  /** Compare: the document against its files on disk or another file or folder (`against`, its
   *  name shown); `diff` is `null` while it runs. */
  let compare = $state.raw<{ docId: string; against: string | null; diff: backend.DocumentDiff | null; error: string | null } | null>(null)
  let externalChecking = false
  let externalEpoch = 0
  /** A document that does not track its files (not a PBIP project folder): not polled again. */
  let externalUntracked: string | null = null
  const EXTERNAL_POLL_MS = 1500
  /** How long after a focus move an outcome goes to the status bar (`announce`). */
  const ANNOUNCE_DELAY_MS = 500
  let explainTarget = $state.raw<ExplainTarget | null>(null)
  let explainSeq = 0
  let suggestOpen = $state(false)
  let consentRequest = $state.raw<{ need: ai.ConsentNeeded; preview: AiPreviewParams; resolve: (granted: boolean) => void } | null>(null)

  // Monotonic request counters: responses for superseded requests are dropped.
  let openSeq = 0
  let detailsSeq = 0
  let toastSeq = 0
  let filterSeq = 0

  // ---------------------------------------------------------------------------------------------
  // Derived
  // ---------------------------------------------------------------------------------------------

  const owners = $derived(doc ? ownerTables(doc.tree) : new Map<number, TableDto>())
  // Under View as, the Data pane leaves out what the roles' object-level security hides (M11.5)
  // and, viewing a perspective, lists only its objects (M11.6).
  const tree = $derived(doc ? perspectiveTree(securedTree(doc.tree, security?.viewAs), security?.viewAs) : null)
  // Viewing as a culture, it shows that culture's translated captions (M11.7).
  const translations = $derived(viewTranslations(security?.viewAs))
  const dataTable = $derived(doc ? (doc.tree.tables.find((t) => t.id === lastTableId) ?? doc.tree.tables[0] ?? null) : null)
  const modelStatus = $derived(doc?.summary.modelStatus ?? null)
  const localModel = $derived(modelStatus?.availability === 'local')
  const refreshing = $derived(run?.outcome === 'running')
  const canRefresh = $derived(backend.hasBackend && !busy && localModel && (doc?.summary.counts.tables ?? 0) > 0)
  const dataLoaded = $derived(statuses.some((s) => s.loaded))
  const hasMeasures = $derived((doc?.summary.counts.measures ?? 0) > 0 && localModel)
  const runCounts = $derived(run ? runProgress(run) : null)

  const reports = $derived(doc?.reports ?? [])
  const report = $derived(reports.find((r) => r.id === reportId) ?? reports[0] ?? null)
  const page = $derived.by((): PageDto | null => {
    if (!report) return null
    return report.pages.find((p) => p.id === pageId) ?? report.pages.find((p) => p.name === report.startPage) ?? report.pages[0] ?? null
  })
  const pageIndex = $derived(report && page ? report.pages.indexOf(page) : -1)
  const selectedVisual = $derived(page?.visuals.find((v) => v.id === selectedVisualId) ?? null)
  const usedFields = $derived.by(() => {
    if (activeView !== 'report') return null
    const set = new Set<string>()
    for (const f of selectedVisual?.fields ?? []) if (f.table && f.field) set.add(fieldKey(f.table, f.field))
    return set
  })

  /** The selected model object, for the contextual tabs and the formula bar. */
  const selection = $derived.by((): RibbonSelection | null => {
    if (selected == null) return null
    const table = owners.get(selected)
    if (!table) return null
    if (table.id === selected) return { kind: 'table', table }
    const measure = table.measures.find((m) => m.id === selected)
    if (measure) return { kind: 'measure', measure, table }
    const column = table.columns.find((c) => c.id === selected)
    return column ? { kind: 'column', column, table } : null
  })

  const formula = $derived.by((): Formula | null => {
    // A calculation item is edited in the formula bar of the Model view too (Desktop).
    const item = calcItem && calcGroup?.tableId === calcItem.tableId ? calcGroup.items.find((i) => i.name === calcItem?.name) : undefined
    if (item && calcGroup && !newObject && (activeView === 'model' || activeView === 'report' || activeView === 'table')) {
      return { id: calcGroup.tableId, target: 'calcItem', name: item.name, expression: item.expression, kind: 'Calculation item' }
    }
    if (activeView !== 'report' && activeView !== 'table') return null
    // Negative ids: a new object never shares a model object's formula bar instance.
    if (newObject) return { id: -newObject.key, target: 'new', name: newObject.name, expression: '', kind: NEW_OBJECT_KINDS[newObject.kind] }
    const s = selection
    if (s?.kind === 'measure') return { id: s.measure.id, target: 'measure', name: s.measure.name, expression: s.measure.expression, kind: 'Measure', formatStringDefinition: s.measure.formatStringDefinition }
    if (s?.kind === 'column' && s.column.kind === 'calculated' && s.column.expression != null) {
      return { id: s.column.id, target: 'column', name: s.column.name, expression: s.column.expression, kind: 'Calculated column' }
    }
    if (s?.kind === 'table' && s.table.expression != null) return { id: s.table.id, target: 'table', name: s.table.name, expression: s.table.expression, kind: 'Calculated table' }
    return null
  })

  /** The formula bar shows the selected measure's format string expression (Desktop: Format in the list at its left). */
  const formulaFormat = $derived(formula?.target === 'measure' && formula.formatStringDefinition != null && formulaFormatOf === formula.id)

  /** Edits go through the registry's `model.*` / `doc.*` commands: they need a local model. */
  const canEdit = $derived(backend.hasBackend && localModel && doc !== null)

  const selectedField = $derived.by((): SelectedModelField | null => {
    const s = selection
    if (!s || s.kind === 'table') return null
    if (s.kind === 'column') {
      if (s.column.kind === 'rowNumber') return null
      return { label: s.column.name, ref: daxColumnRef(s.table.name, s.column.name), isMeasure: false }
    }
    return { label: s.measure.name, ref: daxColumnRef(s.table.name, s.measure.name), isMeasure: true }
  })

  /** The Properties pane's editable fields of the selected measure, column, hierarchy or table. */
  const propertyEdit = $derived.by((): PropertyEdit | null => {
    const s = selection
    if (canEdit && doc && selected != null && !s) {
      const found = findHierarchy(doc.tree, selected)
      return found && !found.level ? hierarchyEdit(found.table, found.hierarchy) : null
    }
    if (!canEdit || !s) return null
    if (s.kind === 'measure') {
      const m = s.measure
      const commit = (field: PropertyField, value: string) => applyEdits([{ type: 'updateMeasure', measureId: m.id, ...fieldPatch(field, value) }], `Change the ${FIELD_NAMES[field]} of measure '${m.name}'`)
      const homeTable = { value: s.table.name, options: modeling.homeTableOptions(doc?.tree.tables ?? [], s.table.name), commit: (table: string) => moveMeasure(m, table) }
      const dynamic = m.formatStringDefinition != null
      const format = formatEdit({ kind: 'measure', measure: m }, { owner: { kind: 'measure', dynamic }, controls: m.format, formatString: m.formatString })
      const formatExpression = dynamic
        ? { value: m.formatStringDefinition, commit: (text: string) => applyEdits([formats.formatExpressionEdit(m.id, text)], formats.formatLabel('measure', m.name, true)) }
        : undefined
      const kpi = { has: m.hasKpi, open: () => void openKpi(m) }
      const synonyms = synonymsEdit({ table: s.table.name, measure: m.name })
      return { id: m.id, description: m.description, displayFolder: m.displayFolder, formatString: dynamic ? undefined : m.formatString, commit, homeTable, format, formatExpression, kpi, synonyms }
    }
    if (s.kind === 'column') {
      const c = s.column
      if (c.kind === 'rowNumber') return null
      const commit = (field: PropertyField, value: string) => applyEdits([{ type: 'updateColumn', columnId: c.id, ...fieldPatch(field, value) }], `Change the ${FIELD_NAMES[field]} of column '${c.name}'`)
      const values = { dataType: c.dataType, isHidden: String(c.hidden), sortByColumn: c.sortByColumn ?? '', summarizeBy: modeling.summarizeByValue(c.summarizeBy), dataCategory: modeling.dataCategoryValue(c.dataCategory), isKey: String(c.isKey) }
      const column = {
        values,
        dataTypeOptions: modeling.withCurrent(modeling.DATA_TYPES, values.dataType),
        dataTypeDisabledReason: modeling.dataTypeBlocker(c),
        sortByOptions: modeling.withCurrent(modeling.sortByOptions(s.table, c), values.sortByColumn),
        summarizeByOptions: modeling.withCurrent(modeling.SUMMARIZE_BY, values.summarizeBy),
        dataCategoryOptions: modeling.withCurrent(modeling.DATA_CATEGORIES, values.dataCategory),
        commit: (field: modeling.ColumnField, value: string) => applyEdits([modeling.columnPatch(c.id, field, value)], `Change the ${modeling.COLUMN_FIELD_NAMES[field]} of column '${c.name}'`),
      }
      const format = formatEdit({ kind: 'column', column: c }, { owner: { kind: 'column', dataType: c.dataType }, controls: c.format, formatString: c.formatString })
      const synonyms = synonymsEdit({ table: s.table.name, column: c.name })
      return { id: c.id, description: c.description, displayFolder: c.displayFolder, formatString: c.formatString, commit, column, format, synonyms }
    }
    const t = s.table
    const commit = (_field: PropertyField, value: string) => applyEdits([{ type: 'updateTable', tableId: t.id, description: value }], `Change the description of table '${t.name}'`)
    const group = t.kind === 'calculationGroup' && calcGroup?.tableId === t.id ? calcGroupEdit(calcGroup) : undefined
    return { id: t.id, description: t.description, commit, calcGroup: group, synonyms: synonymsEdit({ table: t.name }) }
  })

  /** Applies a hierarchy action as one undo step (`null`: nothing to change). */
  function applyHierarchyChange(change: modeling.HierarchyChange | null): Promise<string | null> {
    return change ? applyEdits([change.edit], change.label) : Promise.resolve(null)
  }

  /** The Properties pane's hierarchy editor: name, description, display folder, hidden and levels (`model.hierarchy.update`). */
  function hierarchyEdit(table: TableDto, h: HierarchyDto): PropertyEdit {
    const commit = (field: PropertyField, value: string) => {
      if (field === 'formatString') return Promise.resolve('A hierarchy has no format string.')
      const patch = field === 'description' ? { description: value } : { displayFolder: value }
      return applyEdits([{ type: 'updateHierarchy', hierarchyId: h.id, ...patch }], `Change the ${FIELD_NAMES[field]} of hierarchy '${h.name}'`)
    }
    const named = (name: string, run: () => Promise<string | null>) => (name.trim() === '' ? Promise.resolve('Enter a name.') : run())
    return {
      id: h.id,
      description: h.description ?? null,
      displayFolder: h.displayFolder ?? null,
      commit,
      hierarchy: {
        name: h.name,
        hidden: h.hidden,
        levels: h.levels.map((l) => ({ id: l.id, name: l.name, column: l.column })),
        columnOptions: modeling.levelColumnOptions(table, h),
        rename: (name) => named(name, () => applyHierarchyChange(modeling.renameHierarchyChange(h, name))),
        setHidden: (hidden) => (hidden === h.hidden ? Promise.resolve(null) : applyEdits([{ type: 'updateHierarchy', hierarchyId: h.id, isHidden: hidden }], `${hidden ? 'Hide' : 'Unhide'} hierarchy '${h.name}'`)),
        renameLevel: (levelId, name) => named(name, () => applyHierarchyChange(modeling.renameLevelChange(h, levelId, name))),
        moveLevel: (levelId, delta) => applyHierarchyChange(modeling.moveLevelChange(h, levelId, delta)),
        removeLevel: (levelId) => applyHierarchyChange(modeling.removeLevelChange(h, levelId)),
        addLevel: (column) => (column === '' ? Promise.resolve(null) : applyHierarchyChange(modeling.addLevelChange(h, column))),
      },
    }
  }

  /** The Properties pane for a multi-selection: the shared properties, each edit one undo step. */
  const multiEdit = $derived.by((): MultiPropertyEdit | null => {
    if (!canEdit || !doc || multiSelected.length < 2) return null
    const targets = modeling.multiTargets(doc.tree.tables, multiSelected)
    if (targets.length < 2) return null
    const fields: modeling.MultiField[] = ['description', 'displayFolder', 'formatString', 'isHidden']
    return {
      summary: modeling.multiSummary(targets),
      values: Object.fromEntries(fields.map((f) => [f, modeling.sharedValue(targets, f)])) as Record<modeling.MultiField, string | null>,
      formatString: modeling.multiFieldApplies(targets, 'formatString'),
      commit: (field, value) => {
        const edits = modeling.multiEdits(targets, field, value)
        return edits.length === 0 ? Promise.resolve(null) : applyEdits(edits, modeling.multiLabel(targets, field, value))
      },
    }
  })

  const isMac = typeof navigator !== 'undefined' && navigator.userAgent.includes('Mac')

  /** The Quick Access Toolbar: Save, Undo and Redo with the step they act on. */
  const qat = $derived.by((): { save: QatAction; undo: QatAction; redo: QatAction } => {
    const titles = editing.historyTitles(history, isMac)
    return {
      save: { enabled: canEdit && !saving, title: `Save (${isMac ? '⌘S' : 'Ctrl+S'})`, run: () => void saveDocument() },
      undo: { enabled: canEdit && !saving && (history?.canUndo ?? false), title: titles.undo, run: () => void stepHistory('undo') },
      redo: { enabled: canEdit && !saving && (history?.canRedo ?? false), title: titles.redo, run: () => void stepHistory('redo') },
    }
  })

  const aiAvailability = $derived(ai.availability(aiStatus))

  /** "Explain with AI" for a measure: enabled once AI is on with a provider and the model is local. */
  function explainAction(measure: MeasureDto, table: TableDto): { enabled: boolean; title: string; run: () => void } {
    const enabled = aiAvailability.ready && localModel
    const title = !aiAvailability.ready ? (aiAvailability.reason ?? ai.AI_OFF_TITLE) : localModel ? `Explain ${measure.name} with AI` : 'Needs a document with a local model'
    return { enabled, title, run: () => explainMeasure(measure, table) }
  }

  const measureExplain = $derived(selection?.kind === 'measure' ? explainAction(selection.measure, selection.table) : null)


  const viewing = $derived(security?.viewAs.active ? security.viewAs : null)

  const csvTables = $derived(statuses.filter((s) => s.canLoadCsv).map((s) => s.name))
  const tableStatus = $derived(dataTable ? (statuses.find((s) => s.name === dataTable.name) ?? null) : null)

  const ribbonTabs = $derived(
    buildRibbon({
      view: activeView,
      hasDoc: doc !== null,
      hasBackend: backend.hasBackend,
      localModel,
      canEdit,
      canRefresh,
      refreshing,
      blobMap,
      csvTables,
      hasParameters: (doc?.tree.expressions ?? []).some((e) => e.isParameter),
      hasReport: report !== null && page !== null,
      theme: report?.theme ?? null,
      zoomMode,
      panes,
      canvasMode,
      canReset: canvasInfo !== null && !canvasInfo.isDefault,
      selection,
      tables: doc?.tree.tables ?? [],
      table: activeView === 'table' ? dataTable : null,
      tableCanLoadCsv: tableStatus?.canLoadCsv ?? false,
      tableMode,
      column: tableInfo?.column
        ? { name: tableInfo.column.name, dataType: tableInfo.column.dataType, derived: tableInfo.column.kind === 'derived', formatString: tableInfo.column.formatString }
        : null,
      ai: aiAvailability,
      formatCatalog,
      security: { roles: security ? security.roles.length : null, perspectives: perspectives ? perspectives.length : null, cultures: cultures ? cultures.cultures.length : null, active: viewing !== null, label: viewing ? viewAsLabel(viewing) : '' },
      fieldParameter,
      act: {
        refresh: () => void startRefresh(null),
        transformData: () => (powerQuery = { initial: null }),
        editParameters: () => (powerQuery = { initial: doc?.tree.expressions.find((e) => e.isParameter)?.id ?? null }),
        chooseBlobMap: () => void chooseBlobMap(),
        clearBlobMap: () => void clearBlobMap(),
        loadCsv: (table) => (csvTarget = { table, reason: reasonOf(table) }),
        manageRelationships: () => (relationshipsOpen = true),
        setZoomMode: (m) => (zoomMode = m),
        togglePane: (p) => {
          panes = { ...panes, [p]: !panes[p] }
          if (panes[p]) collapsed = { ...collapsed, [p]: false }
        },
        setCanvasMode: (m) => (canvasMode = m),
        resetToDefault: () => void resetCanvas(),
        daxComment: (add) => daxView?.comment(add),
        refreshTable: (name) => void startRefresh([name]),
        setTableMode: (m) => (tableMode = m),
        columnStats: (name) => {
          const id = dataTable?.columns.find((c) => c.name === name)?.id
          if (id != null) void select(id)
        },
        parsePeople: (name) => (parsePeopleRequest = name),
        about: () => (backstage = 'about'),
        suggestMeasure: () => (suggestOpen = true),
        explainMeasure: (m, t) => explainMeasure(m, t),
        aiOptions: () => openAiOptions(),
        viewAs: () => (viewAsOpen = true),
        manageRoles: () => (manageRolesOpen = true),
        perspectives: () => (perspectivesOpen = true),
        translations: () => (translationsOpen = true),
        newColumn: (t) => startNewColumn(t),
        newMeasure: (t) => startNewMeasure(t),
        newTable: () => startNewTable(),
        newCalcGroup: () => void newCalcGroup(),
        newFieldParameter: () => void openFieldParameter(null),
        newWhatIf: openWhatIf,
        editFieldParameter: (tableId) => void openFieldParameter(tableId),
        enterData: () => startEnterData(),
        moveMeasure: (m, table) =>
          void moveMeasure(m, table).then((error) => {
            if (error) fail(error)
          }),
        markDateTable: (t) => openDateTable(t),
        editColumn: (c, field, value) => {
          const { edit, label } = tableview.columnToolsEdit(c, field, value)
          void applyEdits([edit], label).then((error) => {
            if (error) fail(error)
          })
        },
        rename: (id, name, newName) =>
          void renameObject(id, name, newName).then((error) => {
            if (error) fail(error)
          }),
        dataGroups: (t, c) => void openGroups(t, c),
        applyFormat: (target, change) =>
          void applyFormat(target, change).then((error) => {
            if (error) fail(error)
          }),
        openKpi: (m) => void openKpi(m),
      },
    }),
  )

  // Keep the ribbon on an existing tab when the view or the selection changes.
  $effect(() => {
    const ids = ribbonTabs.map((t) => t.id)
    if (!ids.includes(untrack(() => ribbonTab))) ribbonTab = 'home'
  })

  const windowTitle = $derived(editing.windowTitle(doc?.summary.fileName ?? null, history?.dirty ?? false))
  $effect(() => {
    void backend.setWindowTitle(windowTitle)
  })

  // External changes: poll the open project's files (a cheap stat scan in the backend) while the
  // window is visible, so a change by Git, an editor or Desktop shows within two seconds.
  $effect(() => {
    const docId = doc?.summary.docId
    if (!docId || !backend.hasBackend) return
    const timer = setInterval(() => {
      if (!document.hidden) void checkExternal(docId)
    }, EXTERNAL_POLL_MS)
    return () => clearInterval(timer)
  })
  // A save rewrites the files and the baseline: drop checks that started before it changed.
  $effect(() => {
    void saving
    externalEpoch += 1
  })
  const externalBar = $derived(external && external.docId === doc?.summary.docId && external.key !== externalKept ? external : null)

  const searchItems = $derived.by((): SearchItem[] => {
    const items: SearchItem[] = [
      { kind: 'command', label: 'Open…', detail: 'File', icon: 'open', enabled: backend.hasBackend, run: () => void pickAndOpen('file') },
      { kind: 'command', label: 'Open folder…', detail: 'File', icon: 'folder', enabled: backend.hasBackend, run: () => void pickAndOpen('folder') },
      { kind: 'command', label: 'Save', detail: 'File', icon: 'save', enabled: canEdit && !saving, run: () => void saveDocument() },
      { kind: 'command', label: 'Save as…', detail: 'File', icon: 'save', enabled: canEdit && !saving, run: () => void saveAsProject() },
      { kind: 'command', label: 'Report view', detail: 'Views', icon: 'report', enabled: true, run: () => setView('report') },
      { kind: 'command', label: 'Table view', detail: 'Views', icon: 'data', enabled: doc !== null, run: () => setView('table') },
      { kind: 'command', label: 'Model view', detail: 'Views', icon: 'model', enabled: doc !== null, run: () => setView('model') },
      { kind: 'command', label: 'DAX query view', detail: 'Views', icon: 'document', enabled: doc !== null, run: () => setView('dax') },
      { kind: 'command', label: 'TMDL view', detail: 'Views', icon: 'document', enabled: doc !== null, run: () => setView('tmdl') },
    ]
    const seen = new Set<string>()
    for (const tab of ribbonTabs) {
      for (const b of tabButtons(tab)) {
        if (seen.has(b.label)) continue
        seen.add(b.label)
        items.push({ kind: 'command', label: b.label, detail: tab.label, icon: b.icon, enabled: b.enabled && !!(b.onclick ?? b.menu), run: () => (b.onclick ? b.onclick() : (ribbonTab = tab.id)) })
      }
    }
    for (const t of doc?.tree.tables ?? []) {
      items.push({ kind: 'field', label: t.name, detail: 'Table', icon: 'table', enabled: true, run: () => void select(t.id) })
      for (const m of t.measures) items.push({ kind: 'field', label: m.name, detail: `Measure · ${t.name}`, icon: 'measure', enabled: true, run: () => void select(m.id) })
      for (const c of t.columns) {
        if (c.kind !== 'rowNumber') items.push({ kind: 'field', label: c.name, detail: `Column · ${t.name}`, icon: c.kind === 'calculated' ? 'calcColumn' : 'column', enabled: true, run: () => void select(c.id) })
      }
    }
    return items
  })

  const statusText = $derived.by(() => {
    if (!doc) return ''
    switch (activeView) {
      case 'report':
        return report && page ? `Page ${pageIndex + 1} of ${report.pages.length}` : ''
      case 'table': {
        if (!dataTable) return ''
        if (!tableInfo) return `Table: ${dataTable.name}`
        return tableview.tableStatusText({
          table: dataTable.name,
          rows: tableInfo.totalRows,
          tableRows: tableStatus?.loaded ? tableStatus.rows : null,
          filtered: tableInfo.filtered,
          column: tableInfo.column?.name ?? null,
          distinct: tableInfo.distinct,
        })
      }
      case 'model':
        return `${plural(doc.summary.counts.tables, 'table')}, ${plural(doc.summary.counts.relationships, 'relationship')}`
      case 'dax': {
        const t = daxTabs.find((x) => x.id === daxActive)
        if (!t) return ''
        if (t.running) return `${t.name}: running…`
        if (t.error) return `${t.name}: error`
        if (t.cancelled) return `${t.name}: cancelled`
        const r = t.result?.tables[t.resultIndex] ?? t.result?.tables[0]
        return r && t.result ? `${t.name}: ${plural(r.totalRows, 'row')} in ${t.result.durationMs.toLocaleString()} ms` : t.name
      }
      case 'tmdl':
        return tmdlPath ?? ''
    }
  })

  const statusZoom = $derived.by((): StatusZoom | null => {
    if (activeView === 'report' && page && canvasMode === 'wireframe') {
      return {
        percent: effectiveZoom,
        onzoom: (p) => {
          zoomPercent = p
          zoomMode = 'custom'
        },
        onfit: () => (zoomMode = 'fitPage'),
        fitTitle: 'Fit to page',
      }
    }
    if (activeView === 'model' && localModel) {
      return { percent: modelZoom, onzoom: (p) => (modelZoom = p), onfit: () => (modelFitToken += 1), fitTitle: 'Fit to screen' }
    }
    return null
  })

  const dataStatus = $derived.by((): DataStatus | null => {
    if (!doc || !localModel) return null
    if (run && refreshing) {
      return { label: `Refreshing ${runCounts?.done ?? 0}/${runCounts?.total || '…'}`, title: 'Refresh in progress: show the details', tone: 'warn', onclick: () => (refreshPanelOpen = true) }
    }
    if (run && (run.outcome === 'failed' || run.outcome === 'error')) {
      const failed = run.entries.filter((e) => e.state === 'error' || e.state === 'partial').length
      return { label: `Refresh: ${plural(failed || 1, 'error')}`, title: 'The last refresh had errors: show them', tone: 'error', onclick: () => (refreshPanelOpen = true) }
    }
    if (cacheNote) return { label: 'Cached data', title: `Loaded from .pbi/cache.abf${cacheNote.asOf ? ` (as of ${cacheNote.asOf})` : ''}`, tone: 'warn' }
    if (dataLoaded) {
      const loaded = statuses.filter((s) => s.loaded)
      return { label: 'Data loaded', title: loaded.map((s) => `${s.name}: ${s.rows.toLocaleString()} rows`).join('\n'), tone: 'ok' }
    }
    return { label: 'No data loaded', title: 'Use Home → Refresh to load the data offline', tone: 'none' }
  })

  // ---------------------------------------------------------------------------------------------
  // Documents
  // ---------------------------------------------------------------------------------------------

  function toast(kind: Toast['kind'], message: string) {
    const id = ++toastSeq
    toasts = [...toasts, { id, kind, message }]
    setTimeout(() => dismiss(id), kind === 'error' ? 10_000 : 6_000)
  }

  function dismiss(id: number) {
    toasts = toasts.filter((t) => t.id !== id)
  }

  function fail(message: string) {
    status = { message, isError: true }
    toast('error', message)
  }

  function defaultQuery(): string {
    const t = doc?.tree.tables.find((x) => x.measures.length > 0) ?? null
    const m = t?.measures[0]
    const first = doc?.tree.tables[0]
    const body = m ? `ROW("${m.name.replaceAll('"', '""')}", [${m.name.replaceAll(']', ']]')}])` : first ? `ROW("Rows", COUNTROWS(${daxTableRef(first.name)}))` : '{ 1 }'
    return `// Write a DAX query and press Run (F5 or Ctrl+Enter). Right-click a table, column or measure\n// in the Data pane for quick queries. Queries are read-only.\nEVALUATE\n\t${body}\n`
  }

  function resetViews() {
    selected = null
    newObject = null
    calcItem = null
    calcGroup = null
    multiSelected = []
    renaming = null
    lastTableId = null
    details = null
    detailsError = null
    reportId = null
    pageId = null
    selectedVisualId = null
    pageFilters = null
    measureValues = null
    canvasInfo = null
    canvasIncoming = null
    canvasFilters = null
    navHistory = []
    webLink = null
    tableInfo = null
    diagram = null
    tmdl = null
    tmdlError = null
    tmdlPath = null
    daxSeq = 1
    daxTabs = [newTab(1, defaultQuery())]
    daxActive = 1
    powerQuery = null
    relationshipsOpen = false
    dateTableId = null
    enterDataDialog = null
    groupDialog = null
    fieldParamDialog = null
    whatIfDialog = null
    fieldParameter = null
    viewAsOpen = false
    manageRolesOpen = false
    perspectivesOpen = false
    translationsOpen = false
    explainTarget = null
    suggestOpen = false
  }

  /** Shows an opened document; the previously shown one is closed in the backend. */
  function showDocument(views: LoadedDocument) {
    const summary = views.summary
    const previous = doc?.summary.docId
    backend.setCurrent(views)
    doc = views
    // The user already chose to save or discard the previous document's edits (`confirmDiscard`).
    if (previous && previous !== summary.docId) void backend.closeDocument(previous, true)
    resetViews()
    clearExternal()
    externalUntracked = null
    compare = null
    history = null
    void refreshHistory()
    run = null
    refreshPanelOpen = false
    csvTarget = null
    cacheNote = null
    templateNote = false
    backstage = null
    statuses = []
    security = null
    perspectives = null
    cultures = null
    synonyms = null
    dataVersion += 1
    clearProblems()
    lintSoon.schedule()
    void loadStatuses(summary.docId)
    void loadSecurity(summary.docId)
    void loadDiagram(summary.docId)
    void refreshRecent()
    const c = summary.counts
    status = {
      message: `Opened ${summary.fileName}: ${plural(c.tables, 'table')}, ${plural(c.measures, 'measure')}, ${plural(c.reports, 'report')}`,
      isError: false,
    }
    if (summary.diagnostics.errors > 0) {
      toast('warning', `${plural(summary.diagnostics.errors, 'error')} while reading ${summary.fileName}. See the diagnostics panel.`)
    }
    if (c.reports === 0 && activeView === 'report') activeView = 'model'
    // Load what Power BI Desktop shows on open: a PBIX's saved data and a PBIP's local data cache
    // (no M), or a template's refresh (a PBIT saves no data). A PBIP without a cache stays empty.
    if (backend.hasBackend && summary.onOpen !== 'none') {
      templateNote = summary.onOpen === 'query' && views.tree.expressions.some((e) => e.isParameter)
      void startRefresh(null, summary.onOpen === 'query' ? 'query' : 'cache')
    }
  }

  /** Opens `path`; asks first about unsaved edits unless the caller did (`confirmed`). */
  async function openPath(path: string, confirmed = false) {
    if (!confirmed && !(await confirmDiscard())) return
    const seq = ++openSeq
    busy = true
    busyLabel = `Opening ${baseName(path)}…`
    status = { message: busyLabel, isError: false }
    try {
      const opened = await backend.openDocument(path)
      if (seq !== openSeq) {
        // A newer open (or a close) superseded this one: drop its document.
        if (opened.ok) void backend.closeDocument(opened.value.summary.docId)
        return
      }
      if (!opened.ok) {
        fail(opened.error)
        return
      }
      showDocument(opened.value)
    } finally {
      if (seq === openSeq) busy = false
    }
  }

  async function closeDocument() {
    if (!(await confirmDiscard())) return
    ++openSeq
    busy = false
    backstage = null
    await backend.closeDocument(undefined, true)
    doc = null
    history = null
    resetViews()
    clearExternal()
    compare = null
    diagnosticsOpen = false
    clearProblems()
    statuses = []
    security = null
    perspectives = null
    cultures = null
    synonyms = null
    run = null
    refreshPanelOpen = false
    csvTarget = null
    cacheNote = null
    templateNote = false
    status = { message: 'Ready', isError: false }
  }

  async function refreshRecent() {
    recent = await backend.recentFiles()
  }

  async function removeRecent(path: string | null) {
    recent = await backend.removeRecentFile(path)
  }

  async function loadStatuses(docId = doc?.summary.docId) {
    const result = await backend.tableStatus()
    if (docId !== doc?.summary.docId) return
    if (result.ok) statuses = result.value
  }

  /** The model's roles, perspectives, cultures, synonyms and the "View as" state (`security.roles`, `model.perspectives`, `model.cultures`, `model.synonyms`; no data needed). */
  async function loadSecurity(docId = doc?.summary.docId) {
    if (!docId || !backend.hasBackend || doc?.summary.modelStatus.availability !== 'local') return
    const [result, list, translated, terms] = await Promise.all([backend.securityRoles(), backend.perspectives(), backend.cultures(), backend.synonyms()])
    if (docId !== doc?.summary.docId) return
    security = result.ok ? result.value : null
    perspectives = list.ok ? list.value : null
    cultures = translated.ok ? translated.value : null
    synonyms = terms.ok ? terms.value : null
  }

  /** The Properties pane's Synonyms fields of a table, column or measure (`model.synonyms.set`, one undo step each). */
  function synonymsEdit(o: SynonymObject): SynonymsPropertyEdit | undefined {
    const fields = synonymFields(synonyms, o)
    if (fields.length === 0) return undefined
    return { fields, commit: (field, text) => setSynonyms(o, field, text) }
  }

  async function setSynonyms(o: SynonymObject, field: SynonymField, text: string): Promise<string | null> {
    if (!canEdit || !doc) return 'This document cannot be edited: it has no local model.'
    const params = synonymsParams(doc.summary.docId, field, o, text)
    const result = await ops.modelSynonymsSet(params)
    if (!result.ok) return result.error
    status = { message: synonymsMessage(o, result.value.culture?.name ?? field.culture, result.value.synonyms.length), isError: false }
    await afterEdit()
    return null
  }

  async function loadDiagram(docId: string) {
    const result = await ops.modelDiagram({ docId }, { latest: 'model-diagram' })
    if (docId === doc?.summary.docId && result.ok) diagram = result.value
  }

  /** Applies Model view layout edits (`model.diagram.update`) as one undo step. */
  async function updateDiagram(operations: DiagramOperation[], label: string): Promise<ModelDiagramOut | null> {
    if (!canEdit || !doc) return null
    const docId = doc.summary.docId
    const result = await ops.modelDiagramUpdate({ docId, operations, label })
    if (docId !== doc?.summary.docId) return null
    if (!result.ok) {
      fail(result.error)
      return null
    }
    diagram = result.value.diagram
    status = { message: label, isError: false }
    await refreshHistory()
    return result.value.diagram
  }

  async function loadTmdl() {
    if (!doc || tmdl || tmdlLoading) return
    const docId = doc.summary.docId
    tmdlLoading = true
    const result = await backend.tmdlView()
    tmdlLoading = false
    if (docId !== doc?.summary.docId) return
    if (result.ok) {
      tmdl = result.value
      tmdlError = null
      const table = owners.get(selected ?? -1)
      tmdlPath = (table && result.value.files.find((f) => f.table === table.name)?.path) ?? tmdlPath
    } else tmdlError = result.error
  }

  /** Table data changed (refresh, CSV load, derived column, View as): reload statuses and views. */
  async function dataChanged() {
    dataVersion += 1
    // A refresh re-applies an active view; it may now fail closed (`viewAs.error`).
    if (security?.viewAs.active) void loadSecurity()
    lintSoon.schedule()
    await loadStatuses()
  }

  // ---------------------------------------------------------------------------------------------
  // Linter after edits (M10.11): `doc.lint` of the document as edited, in the backend (off the UI
  // thread), debounced and cancellable (a newer run supersedes an older one); the findings show
  // in the diagnostics panel's Problems tab and the status bar.
  // ---------------------------------------------------------------------------------------------

  const lintSoon = debounce(() => void lintDocument(), LINT_DELAY_MS)
  let lintSeq = 0

  async function lintDocument() {
    const docId = doc?.summary.docId
    if (!docId || !backend.hasBackend) return
    const seq = ++lintSeq
    linting = true
    const result = await ops.docLint({ docId }, { latest: 'lint' })
    // A newer run (or a close) superseded this one: its answer is dropped.
    if (seq !== lintSeq || docId !== doc?.summary.docId) return
    linting = false
    // A lint that fails keeps the last findings; the status bar is for the user's own actions.
    if (result.ok) problems = toProblems(result.value.findings)
  }

  function clearProblems() {
    lintSoon.cancel()
    ++lintSeq
    problems = null
    linting = false
  }

  // ---------------------------------------------------------------------------------------------
  // Editing: formula bar, Properties pane, undo / redo, File → Save / Save as
  // ---------------------------------------------------------------------------------------------

  async function refreshHistory() {
    const docId = doc?.summary.docId
    if (!docId || !backend.hasBackend) return
    const result = await backend.history()
    if (docId === doc?.summary.docId) history = result.ok ? result.value : null
  }

  /** The document changed (edit, undo, redo, Save as): reload its views and keep the selection. */
  async function afterEdit() {
    if (!doc) return
    const docId = doc.summary.docId
    // A selected model object the edit removed (a deleted hierarchy, a removed level) is unselected.
    const selectedModelObject = selected != null && owners.has(selected)
    const views = await backend.loadViews(docId)
    if (docId !== doc?.summary.docId) return
    if (!views.ok) {
      fail(views.error)
      return
    }
    backend.setCurrent(views.value)
    doc = views.value
    tmdl = null
    tmdlError = null
    if (activeView === 'tmdl') void loadTmdl()
    void loadDiagram(docId)
    void loadSecurity(docId)
    if (selected != null && selectedModelObject && !owners.has(selected)) {
      selected = null
      details = null
      detailsError = null
      ++detailsSeq
    } else if (selected != null) void select(selected)
    await Promise.all([refreshHistory(), dataChanged()])
  }

  /** Options → CURRENT FILE (Auto date/time) changed the document as one undo step. */
  async function fileOptionChanged(message: string) {
    status = { message, isError: false }
    await afterEdit()
  }

  /** Applies `edits` as one undo step; resolves an error message, or `null` once the views show it. */
  async function applyEdits(edits: Edit[], label: string): Promise<string | null> {
    if (!canEdit) return 'This document cannot be edited: it has no local model.'
    const result = await backend.applyEdits(edits, label)
    if (!result.ok) return result.error
    const warnings = [...(result.value.warnings ?? [])]
    if (edits.some((edit) => edit.type === 'updateColumn' && edit.dataType != null)) {
      warnings.push(...modeling.conversionWarnings(result.value.recalculated ?? []))
    }
    status = { message: label, isError: false }
    if (warnings.length > 0) toast('warning', `${label}.${warnings.map((w) => ` Note: ${w}.`).join('')}`)
    await afterEdit()
    return null
  }

  /**
   * Rename (Table view column menu, Column tools and Table tools → Name): `model.object.rename`,
   * one undo step; DAX, M and report fields that use the object follow. Resolves an error or `null`.
   */
  async function renameObject(objectId: number, name: string, newName: string): Promise<string | null> {
    if (!canEdit || !doc) return 'This document cannot be edited: it has no local model.'
    const result = await ops.modelObjectRename({ docId: doc.summary.docId, objectId, newName })
    if (!result.ok) return result.error
    const out = result.value
    const rewritten = out.rewrites.length + (out.mRewrites?.length ?? 0)
    status = { message: `Renamed '${name}' to '${out.newName}'${rewritten > 0 ? ` (${plural(rewritten, 'expression')} updated)` : ''}`, isError: false }
    if (out.warnings.length > 0) toast('warning', `Renamed '${name}'.${out.warnings.map((w) => ` Note: ${w}.`).join('')}`)
    await afterEdit()
    return null
  }

  /**
   * Delete (the Data pane's "Delete from model", the Table view's column menu, the Model view's
   * Delete key, the Properties pane; M10.1): the dry run of `model.<kind>.delete` says what refers
   * to the object and breaks and what goes with it, the shared delete confirmation lists them
   * grouped by kind, and Delete applies it as one undo step (a column's relationships, hierarchy
   * levels and sort orders go with it: `cascade`). The backend's refusal (a data column) shows in
   * the status bar.
   */
  async function deleteObject(kind: DeleteKind, id: number) {
    if (!canEdit || !doc) {
      fail('This document cannot be edited: it has no local model.')
      return
    }
    const docId = doc.summary.docId
    const check = await checkDelete(docId, kind, id)
    if (typeof check === 'string') {
      fail(check)
      return
    }
    if (docId !== doc?.summary.docId || !(await confirmDelete(check)) || docId !== doc?.summary.docId) return
    const error = await applyDelete(docId, check)
    if (error) {
      fail(error)
      return
    }
    if (selected === check.id) {
      selected = null
      details = null
      detailsError = null
      ++detailsSeq
    }
    status = { message: check.kind === 'relationship' ? `Deleted the relationship ${check.name}` : `Deleted ${check.kind} '${check.name}'`, isError: false }
    await afterEdit()
  }

  /** The dry run of a delete: what refers to the object and what goes with it, or an error message. */
  async function checkDelete(docId: string, kind: DeleteKind, id: number): Promise<DeletionCheck | string> {
    if (kind === 'measure') {
      const r = await ops.modelMeasureDelete({ docId, measureId: id, dryRun: true })
      if (!r.ok) return r.error
      return { kind, id, name: r.value.name, table: r.value.table, dependents: r.value.dependents ?? [], removed: [], warnings: r.value.warnings, cascade: false }
    }
    if (kind === 'relationship') {
      const r = await ops.modelRelationshipDelete({ docId, relationshipId: id, dryRun: true })
      if (!r.ok) return r.error
      return { kind, id, name: relationshipName(r.value.from, r.value.to), table: null, dependents: r.value.dependents ?? [], removed: [], warnings: r.value.warnings, cascade: false }
    }
    const r =
      kind === 'table'
        ? await ops.modelTableDelete({ docId, tableId: id, dryRun: true })
        : kind === 'column'
          ? await ops.modelColumnDelete({ docId, columnId: id, dryRun: true })
          : await ops.modelHierarchyDelete({ docId, hierarchyId: id, dryRun: true })
    if (!r.ok) return r.error
    const v = r.value
    return { kind, id, name: v.name, table: kind === 'table' ? null : v.table, dependents: v.dependents, removed: v.removed, warnings: v.warnings, cascade: v.requiresCascade }
  }

  /** The delete itself, one undo step; resolves an error message, or `null`. */
  async function applyDelete(docId: string, check: DeletionCheck): Promise<string | null> {
    const id = check.id
    const r =
      check.kind === 'table'
        ? await ops.modelTableDelete({ docId, tableId: id })
        : check.kind === 'column'
          ? await ops.modelColumnDelete({ docId, columnId: id, cascade: check.cascade })
          : check.kind === 'measure'
            ? await ops.modelMeasureDelete({ docId, measureId: id })
            : check.kind === 'hierarchy'
              ? await ops.modelHierarchyDelete({ docId, hierarchyId: id })
              : await ops.modelRelationshipDelete({ docId, relationshipId: id })
    return r.ok ? null : r.error
  }

  /** Shows the delete confirmation; resolves `true` for Delete, `false` for Cancel or Esc. */
  function confirmDelete(check: DeletionCheck): Promise<boolean> {
    backstage = null
    return new Promise((resolve) => {
      deletion?.resolve(false)
      deletion = { check, resolve }
    })
  }

  function answerDelete(confirmed: boolean) {
    const d = deletion
    deletion = null
    d?.resolve(confirmed)
  }

  /** What the app can delete: a table, column, measure, hierarchy or relationship, with its name. */
  function deleteTargetOf(id: number): { kind: DeleteKind; name: string; blocker: string | null } | null {
    if (!doc) return null
    const relationship = doc.tree.relationships.find((r) => r.id === id)
    if (relationship) {
      const name = relationshipName({ table: relationship.fromTable, column: relationship.fromColumn }, { table: relationship.toTable, column: relationship.toColumn })
      return { kind: 'relationship', name, blocker: null }
    }
    const table = owners.get(id)
    if (!table) return null
    if (table.id === id) return { kind: 'table', name: table.name, blocker: null }
    const column = table.columns.find((c) => c.id === id)
    if (column) return { kind: 'column', name: column.name, blocker: columnDeleteBlocker(column) }
    const measure = table.measures.find((m) => m.id === id)
    if (measure) return { kind: 'measure', name: measure.name, blocker: null }
    const hierarchy = table.hierarchies.find((h) => h.id === id)
    return hierarchy ? { kind: 'hierarchy', name: hierarchy.name, blocker: null } : null
  }

  /** "Delete from model" of the Data pane's context menu and the Properties pane. */
  function deleteAction(id: number): { id: number; enabled: boolean; title: string; run: () => void } | null {
    const target = deleteTargetOf(id)
    if (!target) return null
    const blocker = canEdit ? target.blocker : 'Needs a document with a local model'
    const what = target.kind === 'relationship' ? `the relationship ${target.name}` : `the ${target.kind} '${target.name}'`
    return { id, enabled: blocker === null, title: blocker ?? `Delete ${what} from the model`, run: () => void deleteObject(target.kind, id) }
  }

  function deleteItem(id: number): MenuItem[] {
    const action = deleteAction(id)
    return action ? [{ label: 'Delete from model', icon: 'close', enabled: action.enabled, title: action.title, onclick: action.run }] : []
  }

  /** Manage relationships: `model.relationship.validate` of a change before it is applied. */
  async function validateRelationship(check: RelationshipEditParam): Promise<modeling.Validation | string> {
    if (!canEdit || !doc) return 'This document cannot be edited: it has no local model.'
    const result = await ops.modelRelationshipValidate({ docId: doc.summary.docId, edit: check })
    if (!result.ok) return result.error
    return {
      errors: result.value.errors.map((i) => i.message),
      warnings: result.value.warnings.map((i) => i.message),
      suggested: modeling.suggestionOf(result.value.suggested),
    }
  }

  /** Manage relationships → Delete: what uses the relationship (`model.relationship.delete` dry run). */
  async function relationshipDependents(relationshipId: number): Promise<DependentOut[] | string> {
    if (!canEdit || !doc) return 'This document cannot be edited: it has no local model.'
    const result = await ops.modelRelationshipDelete({ docId: doc.summary.docId, relationshipId, dryRun: true })
    return result.ok ? (result.value.dependents ?? []) : result.error
  }

  /** Manage relationships → Autodetect: `model.relationship.detect` creates what it finds, one undo step. */
  async function detectRelationships(): Promise<string> {
    if (!canEdit || !doc) return 'This document cannot be edited: it has no local model.'
    const docId = doc.summary.docId
    const result = await ops.modelRelationshipDetect({ docId, apply: true })
    if (!result.ok) return result.error
    const found = result.value.relationships.length
    const message = modeling.detectMessage(found)
    const unloaded = result.value.unloaded.length > 0 ? ` Not looked at (no data loaded; refresh first): ${result.value.unloaded.join(', ')}.` : ''
    if (docId !== doc?.summary.docId) return message
    if (result.value.applied) {
      status = { message: `Autodetect: ${message}`, isError: false }
      await afterEdit()
    }
    return `${message}${unloaded}`
  }

  /** The formula bar's `Name = expression`: a rename and the new expression as one undo step. */
  async function commitFormula(text: string): Promise<string | null> {
    const f = formula
    if (!f) return 'Select a measure, calculated column or calculated table first.'
    if (f.target === 'new') return commitNewObject(text)
    if (f.target === 'calcItem') return commitCalcItemFormula(f, text)
    const parsed = editing.parseFormula(text)
    if (!parsed.ok) return parsed.error
    const before = editing.parseFormula(editing.formulaText(f.name, f.expression))
    const renamed = parsed.name !== f.name
    const edits: Edit[] = renamed ? [{ type: 'renameObject', objectId: f.id, newName: parsed.name }] : []
    if (!before.ok || before.expression !== parsed.expression) {
      const expression = parsed.expression
      edits.push(
        f.target === 'measure'
          ? { type: 'updateMeasure', measureId: f.id, expression }
          : f.target === 'column'
            ? { type: 'updateColumn', columnId: f.id, expression }
            : { type: 'updateTable', tableId: f.id, expression },
      )
    }
    if (edits.length === 0) return null
    const what = f.kind.toLowerCase()
    return applyEdits(edits, renamed && edits.length === 1 ? `Rename ${what} '${f.name}'` : `Edit ${what} '${f.name}'`)
  }

  /**
   * New column (Modeling, Table tools, Column tools, Data pane): the formula bar opens on
   * `Column = ` for `table`, in the Table view unless the Report view shows it. Nothing is created
   * until the formula commits.
   */
  function startNewColumn(table: TableDto) {
    const blocker = modeling.newColumnBlocker(table, canEdit)
    if (blocker) {
      status = { message: blocker, isError: true }
      return
    }
    if (activeView !== 'report' && activeView !== 'table') setView('table')
    void select(table.id)
    newObject = { key: ++newObjectSeq, kind: 'column', table: table.name, name: modeling.newColumnName(table) }
  }

  /**
   * New measure (Home, Modeling, Table tools, Measure tools, Data pane): the formula bar opens on
   * `Measure = ` for `preferred` (else the first visible table that can hold measures), in the
   * Report view unless the Table view shows. Nothing is created until the formula commits.
   */
  function startNewMeasure(preferred: TableDto | null) {
    const tables = doc?.tree.tables ?? []
    const table = modeling.newMeasureTable(tables, preferred)
    const blocker = modeling.newMeasureBlocker(table, canEdit)
    if (blocker || !table) {
      status = { message: blocker ?? 'The model has no table to hold a measure', isError: true }
      return
    }
    if (activeView !== 'report' && activeView !== 'table') setView(report ? 'report' : 'table')
    void select(table.id)
    newObject = { key: ++newObjectSeq, kind: 'measure', table: table.name, name: modeling.newMeasureName(tables, table) }
  }

  /** New table (Home, Modeling, Table tools): the formula bar opens on `Table = `; nothing is created until it commits. */
  function startNewTable() {
    const blocker = modeling.newTableBlocker(canEdit)
    if (blocker) {
      status = { message: blocker, isError: true }
      return
    }
    if (activeView !== 'report' && activeView !== 'table') setView('table')
    newObject = { key: ++newObjectSeq, kind: 'table', table: null, name: modeling.newTableName(doc?.tree.tables ?? [], doc?.tree.expressions ?? []) }
  }

  /** Creates the formula bar's new column, measure or table (`model.*.create`, one undo step) and selects it. */
  async function commitNewObject(text: string): Promise<string | null> {
    const pending = newObject
    if (!pending || !doc) return 'Choose New column, New measure or New table again: the object to create is gone.'
    if (!canEdit) return 'This document cannot be edited: it has no local model.'
    const parsed = editing.parseFormula(text)
    if (!parsed.ok) return parsed.error
    const docId = doc.summary.docId
    const { name, expression } = parsed
    let created: { id: number; label: string; warnings: string[] }
    if (pending.kind === 'column') {
      const result = await ops.modelColumnCreate({ docId, table: pending.table ?? '', name, expression })
      if (!result.ok) return modeling.newColumnError(result.error)
      created = { id: result.value.columnId, label: `Create column '${result.value.name}'`, warnings: modeling.conversionWarnings(result.value.recalculated ?? []) }
    } else if (pending.kind === 'measure') {
      const result = await ops.modelMeasureCreate({ docId, table: pending.table ?? '', name, expression })
      if (!result.ok) return result.error
      created = { id: result.value.measureId, label: `Create measure '${result.value.name}'`, warnings: [] }
    } else {
      const result = await ops.modelTableCreate({ docId, name, expression })
      if (!result.ok) return result.error
      created = { id: result.value.tableId, label: `Create table '${result.value.name}'`, warnings: modeling.conversionWarnings(result.value.recalculated ?? []) }
    }
    if (docId !== doc?.summary.docId) return null
    status = { message: created.label, isError: false }
    if (created.warnings.length > 0) toast('warning', `${created.label}.${created.warnings.map((w) => ` Note: ${w}.`).join('')}`)
    // Selected away while it was being created: keep that selection.
    if (newObject?.key !== pending.key) {
      await afterEdit()
      return null
    }
    // `afterEdit` selects it once the views list it: the formula bar goes from the pending
    // object to the created one without closing in between.
    selected = created.id
    await afterEdit()
    if (newObject?.key === pending.key) newObject = null
    return null
  }

  /**
   * Measure tools / Column tools → Formatting and the Properties pane: a format change as one undo
   * step. Format → Dynamic gives the measure a format string expression (its static format string
   * as DAX text) and shows it in the formula bar. Resolves an error message, or `null`.
   */
  async function applyFormat(target: FormatTarget, change: formats.FormatChange): Promise<string | null> {
    if (change === null) return null
    if ('error' in change) return change.error
    if (target.kind === 'column') {
      if (!('spec' in change)) return 'A column format cannot be dynamic'
      return applyEdits([formats.columnFormatEdit(target.column.id, change.spec)], formats.formatLabel('column', target.column.name))
    }
    const m = target.measure
    if ('dynamic' in change) {
      const error = await applyEdits([formats.dynamicEdit(m.id, m.formatString)], formats.formatLabel('measure', m.name, true))
      if (!error) formulaFormatOf = m.id
      return error
    }
    return applyEdits([formats.measureFormatEdit(m.id, change.spec, m.formatStringDefinition != null)], formats.formatLabel('measure', m.name))
  }

  /** The Formatting controls' currencies and date/time formats (`model.format.catalog`; no document needed). */
  async function loadFormatCatalog() {
    if (!backend.hasBackend || formatCatalog) return
    const result = await ops.modelFormatCatalog({})
    if (result.ok) formatCatalog = { currencies: result.value.currencies, dateTimeFormats: result.value.dateTimeFormats }
  }

  /** The Properties pane's Formatting fields of a measure or column. */
  function formatEdit(target: FormatTarget, state: formats.FormatState): FormatPropertyEdit {
    return {
      fields: formats.formatFields(state, formatCatalog),
      commit: (control, value) => applyFormat(target, formats.formatChange(state, control, value, formatCatalog)),
    }
  }

  /** The formula bar's Format mode: the measure's format string expression as one undo step (empty: a static format again). */
  function commitFormatExpression(text: string): Promise<string | null> {
    const f = formula
    if (!f || f.target !== 'measure') return Promise.resolve('Select a measure first.')
    return applyEdits([formats.formatExpressionEdit(f.id, text)], formats.formatLabel('measure', f.name, true))
  }

  /** Measure tools → KPI and the Properties pane: the KPI dialog with the measure's KPI. */
  async function openKpi(measure: MeasureDto) {
    if (!canEdit || !doc) {
      fail('This document cannot be edited: it has no local model.')
      return
    }
    const docId = doc.summary.docId
    const result = await ops.modelMeasureKpiGet({ docId, measureId: measure.id })
    if (!result.ok) {
      fail(result.error)
      return
    }
    if (docId !== doc?.summary.docId) return
    const measures = doc.tree.tables.flatMap((t) => t.measures.map((m) => m.name)).filter((n) => n !== measure.name)
    kpiDialog = { measureId: measure.id, name: measure.name, current: result.value, measures }
  }

  /** The KPI dialog's OK or Remove KPI: `model.measure.kpi.set` as one undo step. */
  async function applyKpi(measureId: number, name: string, params: Omit<KpiSetParams, 'docId' | 'measureId'>): Promise<string | null> {
    if (!canEdit || !doc) return 'This document cannot be edited: it has no local model.'
    const result = await ops.modelMeasureKpiSet({ ...params, docId: doc.summary.docId, measureId })
    if (!result.ok) return result.error
    const label = params.remove ? `Remove the KPI of measure '${name}'` : `Change the KPI of measure '${name}'`
    status = { message: label, isError: false }
    if (result.value.warnings.length > 0) toast('warning', `${label}.${result.value.warnings.map((w) => ` Note: ${w}.`).join('')}`)
    await afterEdit()
    return null
  }

  /** Measure tools and the Properties pane's Home table: moves `measure` to `homeTable` (one undo step). */
  function moveMeasure(measure: MeasureDto, homeTable: string): Promise<string | null> {
    return applyEdits([{ type: 'moveMeasure', measureId: measure.id, homeTable }], `Change the home table of measure '${measure.name}'`)
  }

  /** Mark as date table / Date table settings (Table tools → Calendars, the Data pane's table menu). */
  function openDateTable(table: TableDto) {
    const blocker = modeling.dateTableBlocker(table, canEdit)
    if (blocker) {
      status = { message: blocker, isError: true }
      return
    }
    dateTableId = table.id
  }

  /** The dialog's check of a date column: `model.table.markAsDate` with `dryRun`. */
  async function validateDateTable(tableId: number, dateColumn: string): Promise<DateTableValidationOut | string> {
    if (!canEdit || !doc) return 'This document cannot be edited: it has no local model.'
    const result = await ops.modelTableMarkAsDate({ docId: doc.summary.docId, tableId, dateColumn, dryRun: true })
    if (!result.ok) return result.error
    return result.value.validation ?? 'The date column could not be validated.'
  }

  /** Marks (`dateColumn`) or unmarks (`null`) a date table as one undo step; resolves an error message, or `null`. */
  async function applyDateTable(tableId: number, dateColumn: string | null, label: string): Promise<string | null> {
    if (!canEdit || !doc) return 'This document cannot be edited: it has no local model.'
    const result = await ops.modelTableMarkAsDate({ docId: doc.summary.docId, tableId, dateColumn })
    if (!result.ok) return result.error
    if (!result.value.changed) return null
    status = { message: label, isError: false }
    await afterEdit()
    return null
  }

  /** Home → Enter data: the Create Table dialog for a new table named "Table" (or the first free "Table N"). */
  function startEnterData() {
    const blocker = modeling.enterDataBlocker(canEdit)
    if (blocker) {
      status = { message: blocker, isError: true }
      return
    }
    const name = modeling.newTableName(doc?.tree.tables ?? [], doc?.tree.expressions ?? [])
    enterDataDialog = { key: ++enterDataSeq, tableId: null, name, grid: enterData.emptyGrid() }
  }

  /** The Data pane's Edit data: the Create Table dialog with an Enter-data table's content (`model.enterData.get`). */
  async function editData(table: TableDto) {
    if (!doc || !canEdit) return
    const docId = doc.summary.docId
    const result = await ops.modelEnterDataGet({ docId, tableId: table.id })
    if (docId !== doc?.summary.docId) return
    if (!result.ok) {
      fail(result.error)
      return
    }
    if (!result.value.enterData) {
      fail(`'${table.name}' is not an Enter data table: its query does not hold typed-in rows.`)
      return
    }
    enterDataDialog = { key: ++enterDataSeq, tableId: table.id, name: result.value.name, grid: enterData.gridOf(result.value) }
  }

  /**
   * Load in the Create Table dialog: creates the table (`model.enterData`) or replaces an Enter-data
   * table's content (`model.enterData.update`) as one undo step, then selects the table.
   */
  async function loadEnterData(tableId: number | null, name: string, content: ReturnType<typeof enterData.enterDataParams>): Promise<string | null> {
    if (!doc || !canEdit) return 'This document cannot be edited: it has no local model.'
    const docId = doc.summary.docId
    const result = tableId === null ? await ops.modelEnterData({ docId, name, ...content }) : await ops.modelEnterDataUpdate({ docId, tableId, ...content })
    if (!result.ok) return result.error
    if (docId !== doc?.summary.docId) return null
    status = { message: tableId === null ? `Create table '${result.value.name}'` : `Edit data of '${result.value.name}'`, isError: false }
    selected = result.value.tableId
    newObject = null
    await afterEdit()
    return null
  }

  /** New group / Edit groups of a column (Data pane, Table view, Column tools): the Groups dialog with `model.group.get`. */
  async function openGroups(table: TableDto, column: ColumnDto) {
    if (!doc) return
    const blocker = groups.groupBlocker(table, column, canEdit)
    if (blocker) {
      fail(blocker)
      return
    }
    const docId = doc.summary.docId
    const result = await ops.modelGroupGet({ docId, columnId: column.id })
    if (docId !== doc?.summary.docId) return
    if (!result.ok) {
      fail(result.error)
      return
    }
    const own = result.value.isGroup ? result.value.name.toLowerCase() : null
    const taken = [...table.columns.map((c) => c.name), ...table.measures.map((m) => m.name)].filter((n) => n.toLowerCase() !== own)
    groupDialog = { key: ++groupSeq, info: result.value, taken }
  }

  /** OK in the Groups dialog: creates the group column (`model.group.create`) or redefines it (`model.group.update`), then selects it. */
  async function applyGroup(info: GroupGetOut, params: groups.GroupDefinitionParams): Promise<string | null> {
    if (!doc || !canEdit) return 'This document cannot be edited: it has no local model.'
    const docId = doc.summary.docId
    const request = { docId, columnId: info.columnId, ...params }
    const result = info.isGroup ? await ops.modelGroupUpdate(request) : await ops.modelGroupCreate(request)
    if (!result.ok) return result.error
    if (docId !== doc?.summary.docId) return null
    status = { message: info.isGroup ? `Edit group '${result.value.name}'` : `New group '${result.value.name}'`, isError: false }
    selected = result.value.columnId
    newObject = null
    await afterEdit()
    return null
  }

  // Whether the selected table (the shown one in the Table view) is a field parameter
  // (`model.fieldParameter.get`), again after every edit, undo and redo.
  const fieldParamCandidate = $derived.by(() => {
    const t = activeView === 'table' ? dataTable : (selection?.table ?? null)
    return t && t.kind === 'calculatedTable' ? t.id : null
  })
  $effect(() => {
    const tableId = fieldParamCandidate
    const docId = doc?.summary.docId
    void history?.revision
    if (tableId == null || !docId || !localModel) {
      fieldParameter = null
      return
    }
    let stale = false
    void ops.modelFieldParameterGet({ docId, tableId }, { latest: 'field-parameter' }).then((result) => {
      if (!stale) fieldParameter = result.ok ? { tableId: result.value.tableId, name: result.value.name } : null
    })
    return () => {
      stale = true
    }
  })

  /** Modeling → New parameter → Fields (`tableId` null) or Edit fields: the Parameters dialog. */
  async function openFieldParameter(tableId: number | null) {
    const blocker = fieldParameters.fieldParameterBlocker(canEdit)
    if (blocker || !doc) {
      fail(blocker ?? 'Open a document first.')
      return
    }
    if (tableId === null) {
      fieldParamDialog = { key: ++fieldParamSeq, info: null }
      return
    }
    const docId = doc.summary.docId
    const result = await ops.modelFieldParameterGet({ docId, tableId })
    if (docId !== doc?.summary.docId) return
    if (!result.ok) {
      fail(result.error)
      return
    }
    fieldParamDialog = { key: ++fieldParamSeq, info: result.value }
  }

  /** OK in the Parameters dialog: creates the field parameter or redefines it (one undo step), then selects its table. */
  async function applyFieldParameter(info: FieldParameterOut | null, name: string, fields: FieldParameterFieldParam[]): Promise<string | null> {
    if (!doc || !canEdit) return 'This document cannot be edited: it has no local model.'
    const docId = doc.summary.docId
    const result = info === null ? await ops.modelFieldParameterCreate({ docId, name, fields }) : await ops.modelFieldParameterUpdate({ docId, tableId: info.tableId, fields })
    if (!result.ok) return result.error
    if (docId !== doc?.summary.docId) return null
    const p = result.value.parameter
    status = { message: info === null ? `New field parameter '${p.name}'` : `Edit field parameter '${p.name}'`, isError: false }
    newObject = null
    await afterEdit()
    await select(p.tableId)
    return null
  }

  /** Modeling → New parameter → Numeric range: the Parameters dialog; in the Report view it can add a slider to the page shown. */
  function openWhatIf() {
    const blocker = whatIf.whatIfBlocker(canEdit)
    if (blocker || !doc) {
      fail(blocker ?? 'Open a document first.')
      return
    }
    const target = activeView === 'report' && report && page ? { report: report.name, page: page.name, displayName: page.displayName } : null
    whatIfDialog = { key: ++fieldParamSeq, page: target }
  }

  /** Create in the numeric range dialog: the table, measure and slider in one undo step, then selects the table. */
  async function applyWhatIf(target: { report: string; page: string } | null, params: Omit<CreateWhatIfParams, 'docId'>): Promise<string | null> {
    if (!doc || !canEdit) return 'This document cannot be edited: it has no local model.'
    const docId = doc.summary.docId
    const addSlicer = params.addSlicer === true && target !== null
    const result = await ops.modelWhatIfCreate({ ...params, docId, addSlicer, report: addSlicer ? target?.report : null, page: addSlicer ? target?.page : null })
    if (!result.ok) return result.error
    if (docId !== doc?.summary.docId) return null
    const p = result.value.parameter
    const warning = result.value.warnings?.[0]
    status = { message: warning ? `New what-if parameter '${p.name}': ${warning}` : `New what-if parameter '${p.name}'`, isError: false }
    newObject = null
    await afterEdit()
    await select(p.tableId)
    return null
  }

  // The selected calculation group's items and expressions (`model.calcGroup.get`), again after
  // every edit, undo and redo; an item selection that no longer exists is dropped.
  const calcGroupTableId = $derived(selection?.kind === 'table' && selection.table.kind === 'calculationGroup' ? selection.table.id : null)
  $effect(() => {
    const tableId = calcGroupTableId
    const docId = doc?.summary.docId
    void history?.revision
    if (tableId == null || !docId || !localModel) {
      calcGroup = null
      return
    }
    let stale = false
    void ops.modelCalcGroupGet({ docId, tableId }, { latest: 'calc-group' }).then((result) => {
      if (stale) return
      calcGroup = result.ok ? result.value : null
      const item = calcItem
      if (item && (!calcGroup || calcGroup.tableId !== item.tableId || !calcGroup.items.some((i) => i.name === item.name))) calcItem = null
    })
    return () => {
      stale = true
    }
  })

  /** Selects a calculation item (Model explorer, Properties pane): its group's properties, its expression in the formula bar. */
  async function selectCalcItem(tableId: number, name: string) {
    newObject = null
    if (selected !== tableId) await select(tableId)
    calcItem = { tableId, name }
  }

  type CalcEditResult = Awaited<ReturnType<typeof ops.modelCalcItemUpdate>>

  /**
   * Runs one calculation group or item edit (one undo step), shows the group it returns and its
   * warnings; `item` selects that item afterwards (`null` none, `undefined` keeps the selection).
   */
  async function calcEdit(label: string, run: (docId: string) => Promise<CalcEditResult>, item?: string | null): Promise<string | null> {
    if (!canEdit || !doc) return 'This document cannot be edited: it has no local model.'
    const docId = doc.summary.docId
    const result = await run(docId)
    if (!result.ok) return result.error
    if (docId !== doc?.summary.docId) return null
    const group = result.value.group
    calcGroup = group
    if (item !== undefined) calcItem = item === null ? null : { tableId: group.tableId, name: item }
    status = { message: label, isError: false }
    const warnings = result.value.warnings ?? []
    if (warnings.length > 0) toast('warning', `${label}.${warnings.map((w) => ` Note: ${w}.`).join('')}`)
    await afterEdit()
    return null
  }

  const CALC_ITEM_FIELDS: Record<CalcItemField, string> = { name: 'name', expression: 'expression', description: 'description', formatStringDefinition: 'format string expression' }

  /** The Properties pane's calculation group editor: precedence, selection expressions and items. */
  function calcGroupEdit(g: CalcGroupOut): CalcGroupPropertyEdit {
    const target = { tableId: g.tableId }
    const done = Promise.resolve(null)
    return {
      group: g,
      selectedItem: calcItem?.tableId === g.tableId ? calcItem.name : null,
      selectItem: (name) => (calcItem = name === null ? null : { tableId: g.tableId, name }),
      setPrecedence: (text) => {
        const parsed = calcGroups.parsePrecedence(text)
        if (!parsed.ok) return Promise.resolve(parsed.error)
        if (parsed.value === g.precedence) return done
        return calcEdit(calcGroups.groupLabel(g, 'precedence'), (docId) => ops.modelCalcGroupUpdate({ docId, ...target, precedence: parsed.value }))
      },
      setSelection: (kind, field, text) => {
        const change = calcGroups.selectionChange(g[kind], field, text)
        if (!change.ok) return Promise.resolve(change.error)
        const what = calcGroups.SELECTION_LABELS[kind].toLowerCase()
        return calcEdit(calcGroups.groupLabel(g, field === 'expression' ? what : `${what}'s format string`), (docId) => ops.modelCalcGroupUpdate({ docId, ...target, [kind]: change.value }))
      },
      newItem: () => {
        const name = calcGroups.nextItemName(g.items)
        return calcEdit(`New calculation item '${name}'`, (docId) => ops.modelCalcItemCreate({ docId, ...target, name, expression: calcGroups.NEW_ITEM_EXPRESSION }), name)
      },
      updateItem: (item, field, value) => {
        if (field === 'name' && value.trim() === '') return Promise.resolve('Enter a name.')
        if (field === 'expression' && value.trim() === '') return Promise.resolve('Write the DAX expression.')
        const next = field === 'name' ? value.trim() : value
        const label = field === 'name' ? `Rename calculation item '${item}'` : `Change the ${CALC_ITEM_FIELDS[field]} of calculation item '${item}'`
        const keep = field === 'name' && calcItem?.name === item ? next : undefined
        return calcEdit(label, (docId) => ops.modelCalcItemUpdate({ docId, ...target, item, [field]: next }), keep)
      },
      moveItem: (item, delta) => {
        const index = calcGroups.moveIndex(g.items, item, delta)
        return index === null ? done : calcEdit(`Move calculation item '${item}'`, (docId) => ops.modelCalcItemMove({ docId, ...target, item, index }))
      },
      deleteItem: (item) => calcEdit(`Delete calculation item '${item}'`, (docId) => ops.modelCalcItemDelete({ docId, ...target, item }), calcItem?.name === item ? null : undefined),
    }
  }

  /** The formula bar of a calculation item: `Name = expression` renames it and sets its DAX as one undo step. */
  function commitCalcItemFormula(f: Formula, text: string): Promise<string | null> {
    const parsed = editing.parseFormula(text)
    if (!parsed.ok) return Promise.resolve(parsed.error)
    const before = editing.parseFormula(editing.formulaText(f.name, f.expression))
    const patch = calcGroups.itemFormulaPatch({ name: f.name, expression: before.ok ? before.expression : f.expression }, parsed.name, parsed.expression)
    if (patch.name === undefined && patch.expression === undefined) return Promise.resolve(null)
    const keep = patch.name ?? f.name
    return calcEdit(calcGroups.itemFormulaLabel(f.name, patch), (docId) => ops.modelCalcItemUpdate({ docId, tableId: f.id, item: f.name, ...patch }), keep)
  }

  /** Modeling → Calculation group: creates one (one undo step), then shows it in the Model view with its first item in the formula bar. */
  async function newCalcGroup() {
    const blocker = calcGroups.calcGroupBlocker(canEdit)
    if (blocker || !doc) {
      fail(blocker ?? 'Open a document first.')
      return
    }
    const docId = doc.summary.docId
    const result = await ops.modelCalcGroupCreate({ docId })
    if (!result.ok) {
      fail(result.error)
      return
    }
    if (docId !== doc?.summary.docId) return
    const g = result.value.group
    status = { message: `New calculation group '${g.name}'`, isError: false }
    calcGroup = g
    newObject = null
    await afterEdit()
    setView('model')
    dataPaneTab = 'model'
    await select(g.tableId)
    const first = g.items[0]
    calcItem = first ? { tableId: g.tableId, name: first.name } : null
  }

  /** The New group / Edit groups menu item of a column (`null` for columns that cannot be grouped). */
  function groupItem(table: TableDto, column: ColumnDto): MenuItem | null {
    if (column.kind === 'rowNumber') return null
    const blocker = groups.groupBlocker(table, column, canEdit)
    const label = groups.groupMenuLabel(column)
    return {
      label,
      icon: 'dataGroups',
      enabled: blocker === null,
      title: blocker ?? (column.isGroup ? `Edit the groups of '${column.name}'` : `Group the values of '${column.name}' into a new column (lists or bins)`),
      onclick: () => void openGroups(table, column),
    }
  }

  async function reportEdited(opts?: { selectVisual?: string }) {
    await afterEdit()
    if (opts?.selectVisual) selectVisualByName(opts.selectVisual)
  }

  function findVisualById(visualId: number) {
    return page?.visuals.find((v) => v.id === visualId) ?? null
  }

  async function moveVisual(visualId: number, x: number, y: number) {
    const v = findVisualById(visualId)
    if (!canEdit || !doc || !report || !page || !v) return
    const r = await ops.reportVisualMove({ docId: doc.summary.docId, report: report.name, page: page.name, visual: v.name, x, y })
    if (!r.ok) {
      fail(r.error)
      return
    }
    status = { message: 'Moved visual', isError: false }
    await afterEdit()
  }

  async function resizeVisual(visualId: number, x: number, y: number, width: number, height: number) {
    const v = findVisualById(visualId)
    if (!canEdit || !doc || !report || !page || !v) return
    const docId = doc.summary.docId
    const moved = x !== v.position.x || y !== v.position.y
    const resized = width !== v.position.width || height !== v.position.height
    if (!moved && !resized) return
    // One command, so a resize from the left or top edge is a single undo step.
    const rr = await ops.reportVisualResize({
      docId,
      report: report.name,
      page: page.name,
      visual: v.name,
      width,
      height,
      ...(moved ? { x, y } : {}),
    })
    if (!rr.ok) {
      fail(rr.error)
      return
    }
    status = { message: 'Resized visual', isError: false }
    await afterEdit()
  }

  async function deleteVisual(visualId: number) {
    const v = findVisualById(visualId)
    if (!canEdit || !doc || !report || !page || !v) return
    const r = await ops.reportVisualDelete({ docId: doc.summary.docId, report: report.name, page: page.name, visual: v.name })
    if (!r.ok) {
      fail(r.error)
      return
    }
    if (selectedVisualId === visualId) selectedVisualId = null
    status = { message: 'Deleted visual', isError: false }
    await afterEdit()
  }

  async function addPage() {
    if (!canEdit || !doc || !report) return
    const r = await ops.reportPageAdd({ docId: doc.summary.docId, report: report.name })
    if (!r.ok) {
      fail(r.error)
      return
    }
    status = { message: `Added ${r.value.displayName}`, isError: false }
    await afterEdit()
    const created = report?.pages.find((p) => p.name === r.value.page)
    if (created) selectPage(created.id)
  }

  async function renamePage(pageName: string, displayName: string) {
    if (!canEdit || !doc || !report) return
    const r = await ops.reportPageRename({ docId: doc.summary.docId, report: report.name, page: pageName, displayName })
    if (!r.ok) {
      fail(r.error)
      return
    }
    status = { message: `Renamed page to ${r.value.displayName}`, isError: false }
    await afterEdit()
  }

  async function deletePage(pageName: string) {
    if (!canEdit || !doc || !report) return
    const r = await ops.reportPageDelete({ docId: doc.summary.docId, report: report.name, page: pageName })
    if (!r.ok) {
      fail(r.error)
      return
    }
    status = { message: 'Deleted page', isError: false }
    await afterEdit()
  }

  /** Undo / Redo (Quick Access Toolbar, Ctrl+Z, Ctrl+Y) of the newest step. */
  async function stepHistory(direction: 'undo' | 'redo') {
    const h = history
    if (!canEdit || saving || stepping || !(direction === 'undo' ? h?.canUndo : h?.canRedo)) return
    stepping = true
    const label = (direction === 'undo' ? h?.undoLabel : h?.redoLabel) ?? 'the last edit'
    const result = direction === 'undo' ? await backend.undo() : await backend.redo()
    if (result.ok) {
      status = { message: `${direction === 'undo' ? 'Undid' : 'Redid'} ${label}`, isError: false }
      await afterEdit()
    } else fail(result.error)
    stepping = false
  }

  /** Shows a question dialog; resolves the chosen id, or `null` when it is dismissed (Esc, ✕). */
  function ask(title: string, text: string[], choices: Choice[]): Promise<string | null> {
    backstage = null
    return new Promise((resolve) => {
      question?.resolve(null)
      question = { title, text, choices, resolve }
    })
  }

  function answer(id: string | null) {
    const q = question
    question = null
    q?.resolve(id)
  }

  /**
   * Before unsaved edits would be lost (close, open another file, quit) asks Save, Don't save or
   * Cancel, as Desktop does. Resolves `true` to go on: saved, or the edits are to be discarded.
   */
  async function confirmDiscard(): Promise<boolean> {
    if (!doc || !backend.hasBackend) return true
    const docId = doc.summary.docId
    const result = await backend.history()
    if (!result.ok || !result.value.dirty || docId !== doc?.summary.docId) return true
    history = result.value
    const choice = await ask('Unsaved changes', [`Do you want to save your changes to ${doc.summary.fileName}?`, "Don't save discards every edit since the last save."], [
      { id: 'save', label: 'Save', primary: true },
      { id: 'discard', label: "Don't save" },
      { id: 'cancel', label: 'Cancel' },
    ])
    if (choice === 'save') return saveDocument()
    return choice === 'discard'
  }

  /** Edits were written to disk: the TMDL view shows the files again, the title loses its `*`. */
  async function documentSaved() {
    clearExternal()
    tmdl = null
    tmdlError = null
    if (activeView === 'tmdl') void loadTmdl()
    await refreshHistory()
  }

  /**
   * File → Save (Ctrl+S): writes the edits into the opened PBIP project; any other format is saved
   * as a new project (Save as) after saying so. Resolves `true` once saved.
   */
  async function saveDocument(): Promise<boolean> {
    if (!doc || !canEdit || saving) return false
    if (!editing.canSaveInPlace(doc.summary.format)) return saveAsProject(true)
    const fileName = doc.summary.fileName
    saving = true
    status = { message: `Saving ${fileName}…`, isError: false }
    // Like Desktop, the file keeps the slicer and filter state it is saved with.
    const state = await backend.persistState()
    if (!state.ok) {
      saving = false
      fail(state.error)
      return false
    }
    let result = await backend.save()
    if (!result.ok && result.kind === 'conflict') {
      const choice = await ask(
        'Files changed on disk',
        [result.error, 'Overwrite replaces them with this document. Cancel keeps them; your edits stay unsaved here.'],
        [
          { id: 'overwrite', label: 'Overwrite' },
          { id: 'cancel', label: 'Cancel', primary: true },
        ],
      )
      if (choice !== 'overwrite') {
        saving = false
        status = { message: 'Save cancelled', isError: false }
        return false
      }
      result = await backend.save(true)
    }
    saving = false
    if (!result.ok) {
      if (editing.needsSaveAs(result)) return saveAsProject(true)
      fail(result.error)
      return false
    }
    const saved = result.value
    const deleted = saved.deleted.length > 0 ? `, ${plural(saved.deleted.length, 'file')} deleted` : ''
    status = { message: `Saved ${fileName}: ${plural(saved.written.length, 'file')} written${deleted}`, isError: false }
    await documentSaved()
    return true
  }

  /**
   * File → Save as (Ctrl+Shift+S): the document, edits included, as a new PBIP project, which it
   * then is. With `explain`, says first why (File → Save of a PBIX, PBIT, BIM, …).
   */
  async function saveAsProject(explain = false): Promise<boolean> {
    if (!doc || !canEdit || saving) return false
    const summary = doc.summary
    if (explain) {
      const choice = await ask(
        'Save as a Power BI project',
        [
          `DashCraft saves edits as a Power BI project (PBIP) folder; ${summary.fileName} stays unchanged.`,
          'Data imported into the file is not carried over: refresh the project to load it.',
        ],
        [
          { id: 'saveAs', label: 'Save as project…', primary: true },
          { id: 'cancel', label: 'Cancel' },
        ],
      )
      if (choice !== 'saveAs') return false
    }
    let folder: string | null
    try {
      folder = await backend.pickFolder('Save as a Power BI project: choose an empty folder')
    } catch (e) {
      fail(`Folder dialog failed: ${String(e)}`)
      return false
    }
    if (!folder) return false
    saving = true
    status = { message: `Saving as a project in ${folder}…`, isError: false }
    const state = await backend.persistState()
    if (!state.ok) {
      saving = false
      fail(state.error)
      return false
    }
    let result = await backend.saveAs(folder)
    if (!result.ok && editing.folderNotEmpty(result)) {
      const choice = await ask(
        'Folder not empty',
        [`${folder} is not empty.`, 'Saving into it replaces the files the project writes and keeps the other files.'],
        [
          { id: 'overwrite', label: 'Save into it' },
          { id: 'cancel', label: 'Cancel', primary: true },
        ],
      )
      if (choice !== 'overwrite') {
        saving = false
        status = { message: 'Save cancelled', isError: false }
        return false
      }
      result = await backend.saveAs(folder, true)
    }
    saving = false
    if (!result.ok) {
      fail(result.error)
      return false
    }
    const saved = result.value
    clearExternal()
    externalUntracked = null
    await afterEdit()
    void refreshRecent()
    status = { message: `Saved as ${saved.pbipFile} in ${saved.projectDir}`, isError: false }
    toast(saved.warnings.length > 0 ? 'warning' : 'info', `Saved as ${saved.pbipFile}.${saved.warnings.map((w) => ` Note: ${w}.`).join('')}`)
    return true
  }

  // ---------------------------------------------------------------------------------------------
  // Row-level security: View as
  // ---------------------------------------------------------------------------------------------

  /** A view was applied or stopped: every view re-queries (canvas, grid, measures, Data pane). */
  function viewAsApplied(result: ViewAsResult) {
    viewAsOpen = false
    if (security) security = { ...security, viewAs: result.viewAs }
    const view = result.viewAs
    status = { message: view.active ? `Now viewing as ${viewAsLabel(view)}` : 'Stopped viewing as: all rows and objects are shown again', isError: false }
    toast('info', status.message)
    void dataChanged()
  }

  /** Modeling → Manage roles applied a role edit (one undo step): an active view follows it at once. */
  async function rolesChanged(result: RoleEditOut, message: string) {
    status = { message, isError: false }
    if (security) security = { ...security, viewAs: result.viewAs }
    await afterEdit()
  }

  /** Modeling → Perspectives applied a perspective edit (one undo step): a view of it follows at once. */
  async function perspectivesChanged(result: PerspectiveEditOut, message: string) {
    status = { message, isError: false }
    if (security) security = { ...security, viewAs: result.viewAs }
    await afterEdit()
  }

  /** Model explorer → Functions applied a function edit (one undo step). */
  async function functionsChanged(message: string) {
    status = { message, isError: false }
    await afterEdit()
  }

  /** Modeling → Translations applied a culture or translation edit (one undo step): a view of the culture follows at once. */
  async function translationsChanged(result: CultureEditOut, message: string) {
    status = { message, isError: false }
    if (security) security = { ...security, viewAs: result.viewAs }
    await afterEdit()
  }

  async function stopViewAs() {
    if (stoppingViewAs) return
    stoppingViewAs = true
    const result = await backend.viewAs([], null)
    stoppingViewAs = false
    if (result.ok) viewAsApplied(result.value)
    else fail(result.error)
  }

  function reasonOf(table: string): string | null {
    const s = statuses.find((x) => x.name === table)?.lastRefresh?.status
    return s && s.state === 'error' ? (s.message ?? null) : null
  }

  // ---------------------------------------------------------------------------------------------
  // Refresh, blob map, CSV
  // ---------------------------------------------------------------------------------------------

  async function startRefresh(tables: string[] | null, source: RefreshSource = 'query') {
    if (!doc || refreshing) return
    const docId = doc.summary.docId
    const fromCache = source === 'cache'
    // `cache` without a PBIP cache is the data saved in a PBIX: Desktop shows it without a note.
    const pbipCache = fromCache && doc.summary.cache !== null
    const asOf = formatTimestamp(doc.summary.cache?.modified)
    run = newRun(docId, tables)
    // Loading saved data is quick and quiet: the panel opens only if something fails.
    refreshPanelOpen = !fromCache
    status = {
      message: pbipCache ? 'Loading cached data…' : fromCache ? 'Loading data…' : tables ? `Refreshing ${tables.join(', ')}…` : 'Refreshing all tables…',
      isError: false,
    }
    const result = await backend.refresh(tables, source, (event) => {
      if (run && run.outcome === 'running' && run.docId === docId) run = applyProgress(run, event)
    })
    if (!run || run.docId !== docId || doc?.summary.docId !== docId) return
    if (result.ok) {
      const report = result.value
      run = applyReport(run, report)
      const failed = report.tables.filter((t) => t.status.state !== 'ok' || t.columns.some((c) => c.status.state !== 'ok')).length
      const seconds = (report.durationMs / 1000).toFixed(1)
      if (pbipCache) cacheNote = { asOf }
      else if (report.ok && tables === null) cacheNote = null
      const done = pbipCache
        ? `Loaded cached data${asOf ? ` (as of ${asOf})` : ''}: ${plural(report.tables.length, 'table')} in ${seconds} s`
        : fromCache
          ? `Loaded ${plural(report.tables.length, 'table')} in ${seconds} s`
          : `Refreshed ${plural(report.tables.length, 'table')} in ${seconds} s`
      if (report.ok) {
        status = { message: done, isError: false }
        refreshPanelOpen = false
        toast('info', status.message)
      } else {
        status = {
          message: `${pbipCache ? 'Cached data loaded' : fromCache ? 'Data loaded' : 'Refresh finished'} in ${seconds} s: ${plural(failed, 'table')} with errors`,
          isError: true,
        }
        refreshPanelOpen = true
      }
    } else if (result.kind === 'cancelled') {
      run = stopRun(run, 'cancelled')
      status = { message: 'Refresh cancelled — the previous data is kept', isError: false }
    } else {
      run = stopRun(run, 'error', result.error)
      fail(result.error)
    }
    await dataChanged()
  }

  async function cancelRefresh() {
    if (!run || run.outcome !== 'running') return
    run = { ...run, cancelling: true }
    const result = await backend.cancelRefresh()
    if (!result.ok) fail(result.error)
  }

  async function chooseBlobMap() {
    try {
      const path = await backend.pickFile('Choose a blob map (blob-map.json)', [{ name: 'Blob map', extensions: ['json'] }])
      if (!path) return
      const result = await backend.setBlobMap(path)
      if (!result.ok) {
        fail(result.error)
        return
      }
      blobMap = result.value
      toast('info', `Blob map ${baseName(path)} will be used by the next refresh.`)
    } catch (e) {
      fail(`Open dialog failed: ${String(e)}`)
    }
  }

  async function clearBlobMap() {
    const result = await backend.setBlobMap(null)
    if (result.ok) {
      blobMap = result.value
      toast('info', 'Blob map cleared: blob sources are offline.')
    } else fail(result.error)
  }

  function csvLoaded(table: string, result: CsvLoad) {
    csvTarget = null
    if (run) run = applyReport(run, result.report, false)
    const warnings = result.report.diagnostics.filter((d) => d.severity !== 'info')
    const message = `Loaded ${plural(result.rows, 'row')} into ${table} from CSV`
    status = { message, isError: false }
    toast(warnings.length > 0 ? 'warning' : 'info', `${message}${warnings.length > 0 ? ` (${plural(warnings.length, 'warning')}: ${warnings[0].message})` : ''}.`)
    void dataChanged()
  }

  // ---------------------------------------------------------------------------------------------
  // Selection and navigation
  // ---------------------------------------------------------------------------------------------

  function setView(view: ViewId) {
    activeView = view
    backstage = null
    // Only the Report and Table views have the formula bar.
    if (view !== 'report' && view !== 'table') newObject = null
    if (view === 'tmdl') void loadTmdl()
  }

  function showTable(name: string) {
    const table = doc?.tree.tables.find((t) => t.name === name)
    if (!table) return
    setView('table')
    void select(table.id)
  }

  async function select(id: number) {
    selected = id
    if (calcItem && calcItem.tableId !== id) calcItem = null
    multiSelected = []
    // Selecting another object drops a new column, measure or table that was not committed.
    newObject = null
    const owner = owners.get(id)
    if (owner) {
      lastTableId = owner.id
      if (activeView === 'tmdl' && tmdl) tmdlPath = tmdl.files.find((f) => f.table === owner.name)?.path ?? tmdlPath
    }
    const seq = ++detailsSeq
    detailsLoading = true
    detailsError = null
    const result = await backend.objectDetails(id)
    if (seq !== detailsSeq) return
    detailsLoading = false
    if (result.ok) {
      details = result.value
    } else {
      details = null
      detailsError = result.error
    }
  }

  function selectVisual(id: number | null) {
    selectedVisualId = id
    if (id != null) void select(id)
  }

  /** Data pane Ctrl/Shift+click: two or more fields are edited together in the Properties pane. */
  function selectMany(ids: number[]) {
    if (ids.length === 1) {
      void select(ids[0])
      return
    }
    ++detailsSeq
    selected = null
    details = null
    detailsError = null
    detailsLoading = false
    newObject = null
    multiSelected = ids
    if (ids.length > 0) {
      const owner = owners.get(ids[ids.length - 1])
      if (owner) lastTableId = owner.id
    }
  }

  /** The Data pane's in-place rename of a hierarchy or level (Enter or leaving the field). */
  async function commitRename(name: string | null) {
    const id = renaming
    renaming = null
    if (id == null || name == null || !doc) return
    const found = findHierarchy(doc.tree, id)
    if (!found) return
    if (name.trim() === '') {
      fail('Enter a name.')
      return
    }
    const change = found.level ? modeling.renameLevelChange(found.hierarchy, found.level.id, name) : modeling.renameHierarchyChange(found.hierarchy, name)
    const error = await applyHierarchyChange(change)
    if (error) fail(error)
  }

  /** Shows a page of the current report; the page left is pushed on the Back history. */
  function selectPage(id: number, remember = true) {
    showPage(report?.id ?? null, id, remember)
  }

  /** Shows page `id` of report `toReport` (another report after a cross-report drillthrough). */
  function showPage(toReport: number | null, id: number, remember = true) {
    const current = report && page ? { report: report.id, page: page.id } : null
    if (remember && current && (current.page !== id || current.report !== toReport)) navHistory = [...navHistory.slice(-49), current]
    if (toReport != null) reportId = toReport
    pageId = id
    selectedVisualId = null
  }

  function selectReport(id: number) {
    reportId = id
    pageId = null
    selectedVisualId = null
    navHistory = []
  }

  // ---------------------------------------------------------------------------------------------
  // Interactive canvas
  // ---------------------------------------------------------------------------------------------

  // A new page starts without canvas state until its first render.
  $effect(() => {
    void page?.id
    void report?.id
    untrack(() => {
      canvasInfo = null
      canvasIncoming = null
      canvasFilters = null
    })
  })

  function canvasRendered(dto: RenderedPage) {
    if (dto.report !== report?.name || dto.page !== page?.name) return
    if (!canvasInfo && dto.warnings.length > 0) toast('warning', `Saved slicer selection not applied: ${dto.warnings[0]}`)
    canvasInfo = dto
    // Only a changed filter context re-evaluates the Measures panel (not every scroll).
    if (JSON.stringify(dto.effectiveFilters) !== JSON.stringify(canvasFilters)) canvasFilters = dto.effectiveFilters
  }

  function canvasAction(action: CanvasAction) {
    switch (action.kind) {
      case 'back': {
        const previous = navHistory.at(-1)
        if (previous == null || !reports.some((r) => r.id === previous.report && r.pages.some((p) => p.id === previous.page))) {
          toast('info', 'There is no previous page to go back to.')
          return
        }
        navHistory = navHistory.slice(0, -1)
        showPage(previous.report, previous.page, false)
        break
      }
      case 'navigate': {
        const target = report ? backend.pageIdOf(report.id, action.page) : null
        if (target != null) selectPage(target)
        else toast('info', `The page ${action.displayName} is not in this report.`)
        break
      }
      case 'webUrl':
        webLink = action.url
        break
      case 'bookmark': {
        // The backend has already applied the bookmark's slicer and cross-filter state.
        if (action.page != null && action.page !== page?.name) {
          const target = report ? backend.pageIdOf(report.id, action.page) : null
          if (target != null) selectPage(target)
        }
        activeBookmark = action.name
        status = { message: bookmarkMessage(action.displayName, action.notApplied ?? []), isError: false }
        break
      }
      case 'drillthrough': {
        // The backend has already filtered the drillthrough page; Back returns to this one.
        const toReport = action.report ? backend.reportIdOf(action.report) : (report?.id ?? null)
        const target = toReport != null ? backend.pageIdOf(toReport, action.page) : null
        if (toReport == null || target == null) {
          toast('info', `The page ${action.displayName} is not in ${action.report ? `the report ${action.report}` : 'this report'}.`)
          break
        }
        showPage(toReport, target)
        const skipped = action.notApplied ?? []
        status = {
          message: `Drilled through to ${action.displayName}${skipped.length > 0 ? `; filters not kept: ${skipped.join(', ')}` : ''}`,
          isError: false,
        }
        break
      }
      case 'notAvailable':
        toast('info', action.message)
        break
    }
  }

  function bookmarkMessage(name: string, skipped: string[]): string {
    return `Bookmark ${name} applied${skipped.length > 0 ? `; not applied yet: ${skipped.join(', ')}` : ''}`
  }

  // The Bookmarks pane lists the current report's bookmarks; they are read when it opens.
  $effect(() => {
    const key = doc && report ? `${doc.summary.docId}:${report.id}` : null
    const open = panes.bookmarks
    untrack(() => {
      if (key !== bookmarksKey) {
        bookmarksKey = key
        bookmarks = null
        bookmarksError = null
        activeBookmark = null
        slideshow = null
      }
      if (key != null && open && bookmarks == null && bookmarksError == null && report) void loadBookmarks(report.id, key)
    })
  })

  async function loadBookmarks(reportId: number, key: string) {
    const result = await backend.reportBookmarks(reportId)
    if (key !== bookmarksKey || bookmarks != null) return
    if (result.ok) bookmarks = result.value
    else if (result.kind !== 'cancelled') bookmarksError = result.error
  }

  /** Applies a bookmark from the Bookmarks pane or the slideshow (as a bookmark button does). */
  async function applyBookmark(name: string) {
    if (!report || !page) return
    const result = await backend.applyBookmark(report.id, page.id, name)
    if (!result.ok) {
      if (result.kind !== 'cancelled') fail(result.error)
      return
    }
    const out = result.value
    activeBookmark = out.bookmark
    const target = out.navigated ? backend.pageIdOf(report.id, out.rendered.page) : null
    // A new page renders itself with the bookmark's state; the current one takes the render.
    if (target != null) selectPage(target)
    else canvasIncoming = out.rendered
    status = { message: bookmarkMessage(out.displayName, out.notApplied), isError: false }
  }

  /** View: shows the bookmarks one after the other from the first, with a bar to step through them. */
  async function startSlideshow() {
    if (!bookmarks || bookmarks.length === 0) return
    slideshow = 0
    await applyBookmark(bookmarks[0].name)
    await tick()
    slideshowBar?.querySelector<HTMLButtonElement>('button.next:not(:disabled), button.exit')?.focus()
  }

  async function stepSlideshow(delta: number) {
    if (slideshow == null || !bookmarks) return
    const next = slideshow + delta
    if (next < 0 || next >= bookmarks.length) return
    slideshow = next
    await tick()
    // At the first or last bookmark the pressed button turns disabled: keep the focus in the bar.
    const focused = document.activeElement
    if (slideshowBar && (!slideshowBar.contains(focused) || (focused as HTMLButtonElement).disabled)) slideshowBar.querySelector<HTMLButtonElement>('button:not(:disabled)')?.focus()
    await applyBookmark(bookmarks[next].name)
  }

  function exitSlideshow() {
    slideshow = null
    status = { message: 'Bookmark slideshow closed', isError: false }
    document.querySelector<HTMLButtonElement>('.bookmarks button.view')?.focus()
  }

  function slideshowKey(event: KeyboardEvent) {
    if (event.key === 'Escape') {
      event.stopPropagation()
      event.preventDefault()
      exitSlideshow()
    }
  }

  async function resetCanvas() {
    if (!report || !page) return
    const result = await backend.resetPage(report.id, page.id)
    if (result.ok) {
      canvasIncoming = result.value
      status = { message: 'Reset to default: the report’s saved slicer selections', isError: false }
    } else if (result.kind !== 'cancelled') fail(result.error)
  }

  async function clearCanvasSelection(visual: string) {
    if (!report || !page) return
    const result = await backend.clearSelections(report.id, page.id, visual)
    if (result.ok) canvasIncoming = result.value
    else if (result.kind !== 'cancelled') fail(result.error)
  }

  function selectVisualByName(name: string) {
    const v = page?.visuals.find((x) => x.name === name)
    if (v) selectVisual(v.id)
  }

  async function copyLink(url: string) {
    try {
      await navigator.clipboard.writeText(url)
      toast('info', 'Link copied.')
    } catch {
      toast('warning', 'The link could not be copied; select it and copy it manually.')
    }
  }

  /** A field chip of the Visualizations pane: select the model object it refers to. */
  function selectField(table: string | null, field: string | null) {
    if (!table || !field) return
    const t = doc?.tree.tables.find((x) => x.name.toLowerCase() === table.toLowerCase())
    const item = t?.measures.find((m) => m.name.toLowerCase() === field.toLowerCase()) ?? t?.columns.find((c) => c.name.toLowerCase() === field.toLowerCase())
    if (item) void select(item.id)
  }

  // The page's filter state (report + page filters) for the canvas (renderer slot).
  $effect(() => {
    const r = report?.id ?? null
    const p = page?.id ?? null
    const mine = ++filterSeq
    pageFilters = null
    if (r == null || !localModel || !backend.hasBackend) return
    void backend.reportFilters(r, p).then((result) => {
      if (mine === filterSeq && result.ok) pageFilters = result.value
    })
  })

  // The page's own Page view setting is the default zoom mode.
  $effect(() => {
    const option = page?.displayOption ?? ''
    untrack(() => {
      if (zoomMode === 'custom') return
      zoomMode = option === 'FitToWidth' ? 'fitWidth' : option === 'ActualSize' ? 'actual' : 'fitPage'
    })
  })

  function onMeasures(values: MeasureValue[]) {
    measureValues = new Map(values.filter((m) => m.id != null && m.error == null).map((m) => [m.id as number, m.formatted ?? '']))
  }

  function quickQuery(text: string) {
    if (activeView !== 'dax') setView('dax')
    queueMicrotask(() => daxView?.addQuery(text, true))
  }

  function dataContext(target: DataTarget): MenuItem[] {
    const items: MenuItem[] = []
    if (target.kind === 'table') {
      const t = target.table
      const s = statuses.find((x) => x.name === t.name)
      items.push(
        ...properties(t.id),
        newMeasureItem(t),
        newColumnItem(t),
        ...modeling.dateTableMenu(t, canEdit, openDateTable),
        ...(enterData.isEnterDataTable(t)
          ? [
              {
                label: 'Edit data',
                icon: 'enterData' as const,
                enabled: canEdit,
                title: canEdit ? `Edit the rows of '${t.name}' in the Create Table dialog` : 'Edit data needs a document with a local model',
                onclick: () => void editData(t),
              },
            ]
          : []),
        ...deleteItem(t.id),
        { separator: true, label: '' },
        { label: 'Refresh data', icon: 'refresh', enabled: canRefresh && !refreshing && t.kind !== 'remote', onclick: () => void startRefresh([t.name]) },
        { label: 'Load CSV manually…', icon: 'csv', enabled: (s?.canLoadCsv ?? false) && backend.hasBackend && !refreshing, onclick: () => (csvTarget = { table: t.name, reason: reasonOf(t.name) }) },
        { label: 'View data', icon: 'data', onclick: () => showTable(t.name) },
        { separator: true, label: '' },
        { header: true, label: 'Quick queries' },
        { label: 'Show top 100 rows', icon: 'play', enabled: localModel, onclick: () => quickQuery(`EVALUATE\n\tTOPN(100, ${daxTableRef(t.name)})\n`) },
      )
    } else if (target.kind === 'level') {
      const { hierarchy: h, level } = target
      const index = h.levels.findIndex((l) => l.id === level.id)
      const hierarchyAction = (change: modeling.HierarchyChange | null) => () => void applyHierarchyChange(change).then((error) => error && fail(error))
      items.push(
        ...properties(h.id),
        { label: 'Rename', enabled: canEdit, title: canEdit ? `Rename level '${level.name}'` : 'Needs a document with a local model', onclick: () => (renaming = level.id) },
        { label: 'Remove from hierarchy', icon: 'close', enabled: canEdit, title: h.levels.length === 1 ? `Deletes '${h.name}': it has no other level` : `Remove '${level.name}' from '${h.name}'`, onclick: hierarchyAction(modeling.removeLevelChange(h, level.id)) },
        { separator: true, label: '' },
        { label: 'Move up', icon: 'chevronUp', enabled: canEdit && index > 0, onclick: hierarchyAction(modeling.moveLevelChange(h, level.id, -1)) },
        { label: 'Move down', icon: 'chevronDown', enabled: canEdit && index >= 0 && index < h.levels.length - 1, onclick: hierarchyAction(modeling.moveLevelChange(h, level.id, 1)) },
      )
    } else if (target.field.kind === 'measure') {
      const m = target.field.item
      const name = m.name.replaceAll(']', ']]')
      const explain = explainAction(m, target.table)
      items.push(
        ...properties(m.id),
        newMeasureItem(target.table),
        newColumnItem(target.table),
        ...deleteItem(m.id),
        { separator: true, label: '' },
        { label: 'Explain with AI', icon: 'ai', enabled: explain.enabled, title: explain.title, onclick: explain.run },
        { separator: true, label: '' },
        { header: true, label: 'Quick queries' },
        { label: 'Evaluate', icon: 'play', enabled: localModel, onclick: () => quickQuery(`EVALUATE\n\tROW("${m.name.replaceAll('"', '""')}", [${name}])\n`) },
        {
          label: 'Define and evaluate',
          icon: 'play',
          enabled: localModel,
          onclick: () => quickQuery(`DEFINE\n\tMEASURE ${daxColumnRef(target.table.name, m.name)} =\n\t\t${m.expression.trim().replaceAll('\n', '\n\t\t')}\n\nEVALUATE\n\tROW("${m.name.replaceAll('"', '""')}", [${name}])\n`),
        },
      )
    } else if (target.field.kind === 'column') {
      const c = target.field.item
      const table = target.table
      const group = groupItem(table, c)
      items.push(
        ...properties(c.id),
        newMeasureItem(table),
        newColumnItem(table),
        ...(group ? [group] : []),
        { label: 'View data', icon: 'data', onclick: () => showTable(table.name) },
        ...deleteItem(c.id),
        { separator: true, label: '' },
        {
          label: 'Create hierarchy',
          icon: 'hierarchy',
          enabled: canEdit && c.kind !== 'rowNumber',
          title: canEdit ? `A new hierarchy of '${table.name}' with '${c.name}' as its level` : 'Needs a document with a local model',
          onclick: () => void createHierarchy(table, c.name),
        },
      )
      if (table.hierarchies.length > 0) {
        items.push({ header: true, label: 'Add to hierarchy' })
        for (const h of table.hierarchies) {
          const blocker = modeling.addLevelBlocker(h, c.name)
          items.push({
            label: h.name,
            icon: 'hierarchy',
            enabled: canEdit && blocker === null,
            title: blocker ?? `Add '${c.name}' to '${h.name}' as its bottom level`,
            onclick: () => void applyHierarchyChange(modeling.addLevelChange(h, c.name)).then((error) => error && fail(error)),
          })
        }
      }
      items.push(
        { separator: true, label: '' },
        { header: true, label: 'Quick queries' },
        { label: 'Show data preview', icon: 'play', enabled: localModel, onclick: () => quickQuery(`EVALUATE\n\tTOPN(100, DISTINCT(${daxColumnRef(table.name, c.name)}))\n`) },
      )
    } else {
      const h = target.field.item
      items.push(
        ...properties(h.id),
        { label: 'Rename', enabled: canEdit, title: canEdit ? `Rename hierarchy '${h.name}'` : 'Needs a document with a local model', onclick: () => (renaming = h.id) },
        ...deleteItem(h.id),
      )
    }
    return items
  }

  /** "New measure" of the Data pane context menu: a measure whose home table is `table`. */
  function newMeasureItem(table: TableDto): MenuItem {
    const blocker = modeling.newMeasureBlocker(table, canEdit)
    return { label: 'New measure', icon: 'newMeasure', enabled: blocker === null, title: blocker ?? `Add a measure to '${table.name}'`, onclick: () => startNewMeasure(table) }
  }

  /** Column → Create hierarchy: "<column> Hierarchy" with the column as its level, then selected. */
  async function createHierarchy(table: TableDto, column: string) {
    const change = modeling.createHierarchyChange(table, column)
    const error = await applyEdits([change.edit], change.label)
    if (error) {
      fail(error)
      return
    }
    const created = doc?.tree.tables.find((t) => t.name === table.name)?.hierarchies.find((h) => h.name === change.name)
    if (created) void select(created.id)
  }


  /** "New column" of the Data pane context menu: a calculated column of `table`. */
  function newColumnItem(table: TableDto): MenuItem {
    const blocker = modeling.newColumnBlocker(table, canEdit)
    return { label: 'New column', icon: 'newColumn', enabled: blocker === null, title: blocker ?? `Add a calculated column to '${table.name}'`, onclick: () => startNewColumn(table) }
  }

  /** "Properties" for the Data pane context menu (the Model view always shows the pane). */
  function properties(id: number): MenuItem[] {
    if (activeView === 'model') return []
    return [
      {
        label: 'Properties',
        icon: 'settings',
        onclick: () => {
          void select(id)
          panes = { ...panes, properties: true }
          collapsed = { ...collapsed, properties: false }
        },
      },
      { separator: true, label: '' },
    ]
  }

  // ---------------------------------------------------------------------------------------------
  // AI (opt-in)
  // ---------------------------------------------------------------------------------------------

  async function refreshAi() {
    aiStatus = await ai.loadStatus()
  }

  function openAiOptions() {
    backstage = null
    optionsPage = 'ai'
    optionsOpen = true
  }

  // ---------------------------------------------------------------------------------------------
  // Document recovery (Auto recovery journals of a session that ended without saving)
  // ---------------------------------------------------------------------------------------------

  /** Shows Document recovery when an earlier session left unsaved edits; hides it when none are left. */
  async function checkRecovery() {
    if (!backend.hasBackend) return
    const listed = await backend.recoverableEdits()
    recovery = listed.ok && listed.value.journals.length > 0 ? listed.value.journals : null
  }

  async function restoreRecovery(id: string) {
    if (!(await confirmDiscard())) return
    const seq = ++openSeq
    recoveryPending = id
    let done: string | null = null
    busy = true
    busyLabel = 'Restoring unsaved edits…'
    status = { message: busyLabel, isError: false }
    try {
      const restored = await backend.restoreRecovery(id)
      if (seq !== openSeq) {
        if (restored.ok) void backend.closeDocument(restored.value.views.summary.docId, true)
        return
      }
      if (!restored.ok) {
        fail(restored.error)
        return
      }
      const { views, failed, replayed, edits } = restored.value
      showDocument(views)
      const name = views.summary.fileName
      if (failed) {
        toast('warning', `Restored ${replayed} of ${plural(edits, 'edit')} of ${name}: ${failed.command} failed (${failed.message}). Its recovery file is kept until you discard it.`)
      } else {
        done = `Restored ${plural(edits, 'unsaved edit')} of ${name}: save to keep them`
      }
    } finally {
      recoveryPending = null
      if (seq === openSeq) busy = false
      await checkRecovery()
    }
    // Said once Document recovery has closed and the focus has moved.
    if (done && seq === openSeq) {
      await focusAfterBar()
      void announce(done)
    }
  }

  async function discardRecovery(journal: backend.RecoveryJournal) {
    const name = journal.path ? baseName(journal.path) : 'this file'
    const choice = await ask('Discard unsaved edits', [`Delete the ${plural(journal.edits, 'unsaved edit')} of ${name}?`, 'They cannot be restored afterwards.'], [
      { id: 'discard', label: 'Discard', primary: true },
      { id: 'cancel', label: 'Cancel' },
    ])
    if (choice !== 'discard') return
    recoveryPending = journal.recoveryId
    try {
      const discarded = await backend.discardRecovery(journal.recoveryId)
      if (!discarded.ok) fail(discarded.error)
    } finally {
      recoveryPending = null
      await checkRecovery()
    }
  }

  // ---------------------------------------------------------------------------------------------
  // External changes (another program changed the open project's files): Reload, Keep mine, Compare
  // ---------------------------------------------------------------------------------------------

  function clearExternal() {
    external = null
    externalKept = null
    externalEpoch += 1
  }

  /** Checks the open project's files for external changes and shows or hides the notification bar. */
  async function checkExternal(docId: string) {
    if (externalChecking || saving || reloading || externalUntracked === docId || docId !== doc?.summary.docId) return
    externalChecking = true
    const epoch = externalEpoch
    try {
      const result = await backend.externalChanges(docId)
      if (epoch !== externalEpoch || docId !== doc?.summary.docId || !result.ok) return
      if (result.value === null) {
        externalUntracked = docId
        return
      }
      const changes = result.value
      if (changes.length === 0) {
        if (external) clearExternal()
        return
      }
      const key = changes.map((c) => `${c.change}:${c.path}`).join('\n')
      if (external?.key !== key) {
        external = { docId, changes, key }
        // The bar's own status role is not announced when it appears with its text: the status
        // bar's live region says it, once the bar is in place (NVDA may drop a live-region change
        // made in the same frame as the bar's insertion).
        const what = changes.length === 1 ? `${changes[0].path} was` : `${changes.length} project files were`
        const message = `Files changed on disk: ${what} changed by another program. Reload, Keep mine or Compare in the bar below the ribbon.`
        void (async () => {
          await new Promise((resolve) => setTimeout(resolve, ANNOUNCE_DELAY_MS))
          if (external?.key === key) status = { message, isError: false }
        })()
      }
    } finally {
      externalChecking = false
    }
  }

  /** Reload: rereads the project from disk (asking first when unsaved edits would be discarded). */
  async function reloadFromDisk() {
    if (!doc || reloading || saving) return
    const docId = doc.summary.docId
    const fileName = doc.summary.fileName
    compare = null
    const h = await backend.history()
    if (docId !== doc?.summary.docId) return
    const dirty = h.ok && h.value.dirty
    if (dirty) {
      const choice = await ask(
        'Reload from disk',
        [`Reloading rereads ${fileName} from disk and discards your unsaved edits.`, 'Keep mine keeps them instead; Save then asks before overwriting the files on disk.'],
        [
          { id: 'reload', label: 'Reload and discard edits' },
          { id: 'cancel', label: 'Cancel', primary: true },
        ],
      )
      if (choice !== 'reload' || docId !== doc?.summary.docId) return
    }
    const seq = ++openSeq
    reloading = true
    externalEpoch += 1
    busy = true
    busyLabel = `Reloading ${fileName}…`
    status = { message: busyLabel, isError: false }
    try {
      const result = await backend.reloadDocument(dirty)
      if (seq !== openSeq) return
      if (!result.ok) {
        fail(result.error)
        return
      }
      showDocument(result.value)
      await focusAfterBar()
      if (seq === openSeq) void announce(`Reloaded ${fileName} from disk`)
    } finally {
      reloading = false
      if (seq === openSeq) busy = false
    }
  }

  /** Keep mine: hides the bar for these changes; Save asks before overwriting them. */
  function keepMine() {
    compare = null
    externalKept = external?.key ?? null
    status = { message: 'Kept your version: Save asks before overwriting the files changed on disk', isError: false }
    void focusAfterBar()
  }

  /**
   * The bar or a dialog left with the focused button: focus goes to the ribbon tab (before the
   * bar), not the page.
   */
  async function focusAfterBar() {
    await new Promise((resolve) => setTimeout(resolve))
    const now = document.activeElement
    if (now && now !== document.body && now.isConnected) return
    document.querySelector<HTMLElement>('.ribbon [role="tab"][aria-selected="true"]')?.focus()
  }

  /**
   * Shows an outcome in the status bar once a focus move has been spoken: VoiceOver and Orca drop
   * a live-region change made just before the focus moves.
   */
  async function announce(message: string) {
    await new Promise((resolve) => setTimeout(resolve, ANNOUNCE_DELAY_MS))
    status = { message, isError: false }
  }

  /** Compare: the document, unsaved edits included, object by object with its files on disk. */
  async function compareWithDisk() {
    if (!doc) return
    backstage = null
    const request = { docId: doc.summary.docId, against: null, diff: null, error: null }
    compare = request
    const result = await backend.diffWithDisk()
    if (compare !== request) return
    compare = result.ok ? { ...request, diff: result.value } : { ...request, error: result.error }
  }

  /** File > Compare: the document, unsaved edits included, with another file or folder the user picks. */
  async function compareWithPath(kind: 'file' | 'folder') {
    if (!doc) return
    const docId = doc.summary.docId
    let path: string | null
    try {
      path = await backend.pickPath(kind, kind === 'folder' ? 'Compare with a PBIP or TMDL folder' : 'Compare with a Power BI file')
    } catch (e) {
      fail(`Open dialog failed: ${String(e)}`)
      return
    }
    if (!path || docId !== doc?.summary.docId) return
    backstage = null
    // The other side's label: its name, with its folder when it is named as this document.
    const parts = path.split(/[\\/]/).filter((s) => s)
    const base = parts.at(-1) ?? path
    const name = base === doc.summary.fileName && parts.length > 1 ? `${parts.at(-2)}/${base}` : base
    const request = { docId, against: name, diff: null, error: null }
    compare = request
    const result = await backend.diffWithPath(path)
    if (compare !== request) return
    compare = result.ok ? { ...request, diff: result.value } : { ...request, error: result.error }
  }

  /** Opens the Explain with AI pane for `measure` (a new request each time). */
  function explainMeasure(measure: MeasureDto, table: TableDto) {
    if (!doc) return
    explainTarget = { docId: doc.summary.docId, table: table.name, measure: measure.name, expression: measure.expression, seq: ++explainSeq }
    collapsed = { ...collapsed, explain: false }
  }

  /** Shows the consent dialog; resolves `true` only after "Allow and send" recorded the consent. */
  const askConsent: ai.AskConsent = (need, preview) =>
    new Promise<boolean>((resolve) => {
      consentRequest?.resolve(false)
      consentRequest = { need, preview, resolve }
    })

  function consentDone(granted: boolean) {
    const request = consentRequest
    consentRequest = null
    request?.resolve(granted)
    if (granted) void refreshAi()
  }

  /** File → Export: the document as a PBIP project or a PBIT template (`convert.*`). */
  async function exportDocument(kind: 'pbip' | 'pbit') {
    if (!doc) return
    const stem = doc.summary.fileName.replace(/\.[^.]+$/, '')
    try {
      if (kind === 'pbip') {
        const folder = await backend.pickFolder('Export as a Power BI project: choose an empty folder')
        if (!folder) return
        const result = await backend.exportPbip(folder)
        if (result.ok) toast('info', `Exported ${plural(result.value.files.length, 'file')} to ${folder}.`)
        else fail(result.error)
      } else {
        const path = await backend.pickSavePath('Export as a Power BI template', `${stem}.pbit`, [{ name: 'Power BI template', extensions: ['pbit'] }])
        if (!path) return
        const result = await backend.exportPbit(path, report?.id ?? null)
        if (result.ok) toast('info', `Exported the template of ${result.value.report} to ${baseName(path)}.`)
        else fail(result.error)
      }
      backstage = null
    } catch (e) {
      fail(`Export failed: ${String(e)}`)
    }
  }

  async function pickAndOpen(kind: 'file' | 'folder') {
    if (!(await confirmDiscard())) return
    try {
      const path = await backend.pickPath(kind)
      if (path) await openPath(path, true)
    } catch (e) {
      fail(`Open dialog failed: ${String(e)}`)
    }
  }

  function openBackstage(section: BackstageSection = doc ? 'open' : 'home') {
    backstage = section
    void refreshRecent()
  }

  /** Delete deletes the selected model object from the Model view and the Data pane, not from a text field or a dialog. */
  function deleteKeyTarget(target: EventTarget | null): boolean {
    if (!canEdit || question || deletion || !(target instanceof Element)) return false
    if (target instanceof HTMLElement && (target.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName))) return false
    if (target.closest('[aria-modal="true"]') || document.querySelector('[aria-modal="true"]')) return false
    return activeView === 'model' || target.closest('[role="tree"]') !== null
  }

  function handleKeydown(event: KeyboardEvent) {
    const mod = event.metaKey || event.ctrlKey
    const shortcut = editing.editShortcut(event)
    if (shortcut) {
      // Ctrl+S never reaches the webview; Ctrl+Z / Ctrl+Y stay with a text field (`editShortcut`).
      if (shortcut === 'save' || shortcut === 'saveAs' || canEdit) event.preventDefault()
      if (!canEdit || question || deletion) return
      if (shortcut === 'save') void saveDocument()
      else if (shortcut === 'saveAs') void saveAsProject()
      else void stepHistory(shortcut)
    } else if (mod && !event.altKey && event.key.toLowerCase() === 'o') {
      event.preventDefault()
      if (backend.hasBackend) void pickAndOpen(event.shiftKey ? 'folder' : 'file')
    } else if (event.ctrlKey && event.key === 'F1') {
      event.preventDefault()
      ribbonCollapsed = !ribbonCollapsed
    } else if (mod && (event.key === 'PageDown' || event.key === 'PageUp') && activeView === 'report' && report && pageIndex >= 0) {
      event.preventDefault()
      const next = report.pages[pageIndex + (event.key === 'PageDown' ? 1 : -1)]
      if (next) selectPage(next.id)
    } else if (event.key === 'F5' && activeView === 'dax') {
      event.preventDefault()
      void daxView?.run()
    } else if (event.key === 'Delete' && !mod && !event.altKey && !event.shiftKey && !event.defaultPrevented && selected != null && deleteKeyTarget(event.target)) {
      // Delete on the Model view or the Data pane: the selected table, field or relationship.
      const action = deleteAction(selected)
      if (action?.enabled) {
        event.preventDefault()
        action.run()
      }
    } else if (event.key === 'Escape') {
      if (backstage) backstage = null
      else if (diagnosticsOpen) diagnosticsOpen = false
    }
  }

  onMount(() => {
    let disposed = false
    let unlisten: (() => void) | undefined
    let unlistenOpen: (() => void) | undefined
    let unlistenClose: (() => void) | undefined
    daxTabs = [newTab(1, defaultQuery())]
    daxSeq = 1

    void (async () => {
      try {
        version = await backend.appVersion()
        aiDemo = await ai.demoMode()
        void refreshAi()
        void loadFormatCatalog()
        const stopOpen = await backend.onOpenFileRequested((path) => void openPath(path))
        if (disposed) stopOpen()
        else unlistenOpen = stopOpen
        // Closing the window (✕, Alt+F4) asks about unsaved edits first.
        const stopClose = await backend.onCloseRequested(() => confirmDiscard())
        if (disposed) stopClose()
        else unlistenClose = stopClose
        blobMap = await backend.blobMap()
        if (blobMap?.error) toast('warning', `Blob map not used: ${blobMap.error}`)
        if (!backend.hasBackend) {
          status = { message: 'Browser preview: start with `npm run tauri dev` to open files.', isError: false }
        }
        void refreshRecent()
        const fn = await backend.onFileDrop({
          hover: (active) => (dragActive = active),
          drop: (paths) => {
            // One document at a time: take the first dropped path.
            if (paths.length > 0) void openPath(paths[0])
          },
        })
        if (disposed) fn()
        else unlisten = fn
        // After a webview reload the backend workspace still holds the document: show it
        // without reparsing.
        const current = await backend.currentDocument()
        if (disposed) return
        if (current) {
          ++openSeq
          showDocument(current)
        } else {
          const startup = await backend.startupPath()
          if (startup && !disposed) await openPath(startup)
        }
        // Unsaved edits left by a session that ended without saving (Auto recovery).
        if (!disposed) await checkRecovery()
      } catch (e) {
        fail(`Startup failed: ${String(e)}`)
      }
    })()

    return () => {
      disposed = true
      unlisten?.()
      unlistenOpen?.()
      unlistenClose?.()
    }
  })
</script>

<svelte:window onkeydown={handleKeydown} />

{#snippet propertiesPane(closable: boolean)}
  <Pane
    title="Properties"
    icon="settings"
    collapsed={collapsed.properties}
    ontogglecollapse={() => (collapsed = { ...collapsed, properties: !collapsed.properties })}
    onclose={closable ? () => (panes = { ...panes, properties: false }) : undefined}
    width={280}
  >
    <PropertiesPane {details} loading={detailsLoading} error={detailsError} explain={measureExplain} remove={details ? deleteAction(details.id) : null} edit={propertyEdit} multi={multiEdit} />
  </Pane>
{/snippet}

{#snippet explainPane()}
  {#if explainTarget}
    <Pane
      title="Explain with AI"
      icon="ai"
      collapsed={collapsed.explain}
      ontogglecollapse={() => (collapsed = { ...collapsed, explain: !collapsed.explain })}
      onclose={() => (explainTarget = null)}
      width={340}
    >
      <!-- The AI UI is a separate chunk, loaded on first use. -->
      {#await import('./components/ai/ExplainPane.svelte') then { default: ExplainPane }}
        <ExplainPane target={explainTarget} ask={askConsent} onoptions={openAiOptions} />
      {/await}
    </Pane>
  {/if}
{/snippet}

{#snippet dataPaneTabs()}
  <div class="pane-tabs" role="tablist" aria-label="Data pane">
    <button role="tab" aria-selected={dataPaneTab === 'tables'} class:active={dataPaneTab === 'tables'} onclick={() => (dataPaneTab = 'tables')}>Tables</button>
    <button role="tab" aria-selected={dataPaneTab === 'model'} class:active={dataPaneTab === 'model'} onclick={() => (dataPaneTab = 'model')}>Model</button>
  </div>
{/snippet}

{#snippet dataPane(initialShowHidden: boolean)}
  <Pane
    title="Data"
    icon="getData"
    collapsed={collapsed.data}
    ontogglecollapse={() => (collapsed = { ...collapsed, data: !collapsed.data })}
    header={activeView === 'model' ? dataPaneTabs : undefined}
  >
    {#if activeView === 'model' && dataPaneTab === 'model' && doc}
      <ModelExplorer docId={doc.summary.docId} version={history?.revision ?? 0} {selected} onselect={(id) => void select(id)} selectedItem={calcItem} onselectitem={(tableId, name) => void selectCalcItem(tableId, name)}
        onfunctionschanged={(_, message) => void functionsChanged(message)}
      />
    {:else}
    {#key doc?.summary.docId}
      <DataPane
        {tree}
        {translations}
        {selected}
        onselect={(id) => void select(id)}
        multi={multiSelected}
        onselectmany={selectMany}
        {renaming}
        onrename={(name) => void commitRename(name)}
        {statuses}
        used={usedFields}
        values={measureValues}
        current={activeView === 'table' ? (dataTable?.name ?? null) : null}
        contextItems={dataContext}
        {initialShowHidden}
      />
    {/key}
    {/if}
  </Pane>
{/snippet}

<div class="shell">
  <TitleBar title={windowTitle} items={searchItems} {qat} />
  <Ribbon tabs={ribbonTabs} active={ribbonTab} collapsed={ribbonCollapsed} onselect={(id) => (ribbonTab = id)} onfile={() => openBackstage()} ontogglecollapse={() => (ribbonCollapsed = !ribbonCollapsed)} />

  {#if externalBar && doc}
    <div class="bar external" role="status" aria-label="Files changed on disk">
      <Icon name="warning" />
      <span>
        <strong>Files changed on disk.</strong>
        {externalBar.changes.length === 1 ? `${externalBar.changes[0].path} was` : `${externalBar.changes.length} project files were`} changed by another program since {history?.dirty ? 'the last save; you also have unsaved edits' : 'you opened or saved the project'}.
      </span>
      <button class="bar-action" onclick={() => void reloadFromDisk()} disabled={reloading || saving} title={history?.dirty ? 'Reread the project from disk (asks first: your unsaved edits are discarded)' : 'Reread the project from disk'}>
        <Icon name="refresh" size={14} />
        Reload
      </button>
      <button class="bar-action plain" onclick={keepMine} disabled={reloading} title="Keep this version; Save asks before overwriting the files changed on disk">Keep mine</button>
      <button class="bar-action plain" onclick={() => void compareWithDisk()} disabled={reloading} title="Compare this document with the files on disk, object by object">Compare</button>
    </div>
  {/if}
  {#if viewing && doc}
    <div
      class="bar view-as"
      role="status"
      title={viewing.roles.length > 0 || viewing.userName
        ? 'Every visual, table, measure and DAX query shows only the rows these roles allow (row-level security). Nothing is saved.'
        : viewing.perspective
          ? "The Data pane lists only the perspective's objects. Queries still see the whole model: a perspective is not security. Nothing is saved."
          : "The Data pane and the visuals show the culture's translated captions. Every row is shown. Nothing is saved."}
    >
      <Icon name="viewAs" />
      <span>
        <strong>Now viewing as: {viewing.roles.length > 0 ? viewing.roles.join(', ') : (viewing.userName ?? (viewing.perspective ? `perspective '${viewing.perspective}'` : viewing.culture ? `culture '${viewing.culture}'` : 'no role'))}</strong>
        {#if viewing.perspective && (viewing.roles.length > 0 || viewing.userName)}<span class="view-as-user">Perspective: {viewing.perspective}</span>{/if}
        {#if viewing.culture && (viewing.roles.length > 0 || viewing.userName || viewing.perspective)}<span class="view-as-user">Culture: {viewing.culture}</span>{/if}
        {#if viewing.userName && viewing.roles.length > 0}<span class="view-as-user">Other user: <code>{viewing.userName}</code></span>{/if}
        {#if viewing.error}<span class="view-as-error">The role filters could not be applied, so every table is shown empty: {viewing.error}</span>{/if}
      </span>
      <button class="bar-action" onclick={() => (viewAsOpen = true)} disabled={stoppingViewAs} title="Change the roles, the user, the perspective or the culture">
        <Icon name="viewAs" size={14} />
        View as…
      </button>
      <button class="bar-action plain" onclick={() => void stopViewAs()} disabled={stoppingViewAs} title="Show all rows again">Stop viewing</button>
    </div>
  {/if}

  {#if modelStatus?.availability === 'remote'}
    <div class="bar" role="note" title={modelStatus.description ?? ''}>
      <Icon name="remote" />
      <span>
        <strong>Remote model — not available offline.</strong>
        The report is bound to a semantic model in the Power BI service (<code>byConnection</code>). Pages, visuals and fields are shown; data and the model need a local model.
      </span>
    </div>
  {:else if modelStatus?.availability === 'missing' && (doc?.summary.counts.reports ?? 0) > 0}
    <div class="bar" role="note">
      <Icon name="info" />
      <span>No semantic model was found next to this report; only the report layout is available.</span>
    </div>
  {/if}
  {#if cacheNote && doc}
    <div class="bar" role="note" title={doc.summary.cache?.entry ?? ''}>
      <Icon name="info" />
      <span>
        <strong>Loaded cached data{cacheNote.asOf ? ` (as of ${cacheNote.asOf})` : ''}.</strong>
        These are the values of Power BI Desktop's last refresh, stored in <code>.pbi/cache.abf</code>; no queries were run.
      </span>
      <button class="bar-action" onclick={() => startRefresh(null, 'query')} disabled={!canRefresh || refreshing} title="Run the M queries offline (through the blob map) and recompute the calculated columns and tables">
        <Icon name="refresh" size={14} />
        Refresh from source
      </button>
      <button class="bar-close" onclick={() => (cacheNote = null)} title="Hide this note" aria-label="Hide this note">
        <Icon name="close" size={12} />
      </button>
    </div>
  {/if}

  {#if templateNote && doc}
    <div class="bar" role="note">
      <Icon name="info" />
      <span>
        <strong>Loaded with the template's saved parameter values.</strong>
        Power BI Desktop asks for them when it opens a template; DashCraft does not edit parameters yet.
      </span>
      <button class="bar-action" onclick={() => (powerQuery = { initial: doc?.tree.expressions.find((e) => e.isParameter)?.id ?? null })} title="Show the parameters and their values">
        View parameters
      </button>
      <button class="bar-close" onclick={() => (templateNote = false)} title="Hide this note" aria-label="Hide this note">
        <Icon name="close" size={12} />
      </button>
    </div>
  {/if}

  {#if formula}
    {#key `${formula.target}/${formula.id}/${formula.target === 'calcItem' ? formula.name : ''}`}
      <FormulaBar
        name={formula.name}
        expression={formulaFormat ? (formula.formatStringDefinition ?? '') : formula.expression}
        kind={formula.kind}
        explain={formula.kind === 'Measure' && !formulaFormat ? measureExplain : null}
        oncommit={canEdit ? (formulaFormat ? commitFormatExpression : commitFormula) : null}
        mode={formula.target === 'measure' && formula.formatStringDefinition != null
          ? { value: formulaFormat ? 'format' : 'measure', onchange: (value) => (formulaFormatOf = value === 'format' ? formula.id : null) }
          : null}
        service={canEdit ? backend.daxService : null}
        pending={formula.target === 'new'}
        oncancel={() => (newObject = null)}
      />
    {/key}
  {/if}

  <div class="workspace" aria-busy={busy}>
    <ViewRail active={activeView} onselect={setView} disabled={doc ? [] : ['table', 'model', 'dax', 'tmdl']} />

    <main class="center">
      {#if !doc}
        <div class="welcome">
          <div class="welcome-card">
            <h2>Open a Power BI file</h2>
            <p class="muted">PBIX, PBIT, PBIP, BIM and TMDL files or a PBIP / TMDL folder — read offline, nothing leaves this computer.</p>
            <div class="welcome-actions">
              <button onclick={() => pickAndOpen('file')} disabled={!backend.hasBackend} title="Ctrl+O"><Icon name="open" size={28} /><span>Open file</span></button>
              <button onclick={() => pickAndOpen('folder')} disabled={!backend.hasBackend} title="Ctrl+Shift+O"><Icon name="folder" size={28} /><span>Open folder</span></button>
              <button onclick={() => openBackstage('home')}><Icon name="recent" size={28} /><span>Recent files</span></button>
            </div>
            <p class="muted small">Or drop a file on the window, or start with <code>dashcraft-app &lt;path&gt;</code>.</p>
          </div>
        </div>
      {:else}
        {#key doc.summary.docId}
          {#if activeView === 'report'}
            <ReportView
              {report}
              {page}
              {selectedVisualId}
              onselectvisual={selectVisual}
              onselect={(id) => void select(id)}
              {zoomMode}
              {zoomPercent}
              onzoom={(p) => (effectiveZoom = p)}
              onzoomrequest={(p) => {
                zoomPercent = p
                zoomMode = 'custom'
              }}
              {canvasMode}
              filters={pageFilters}
              {dataVersion}
              {dataLoaded}
              {hasMeasures}
              onmeasures={onMeasures}
              {canvasIncoming}
              {canvasFilters}
              oncanvasrendered={canvasRendered}
              oncanvasaction={canvasAction}
              oncanvaserror={fail}
              {canEdit}
              onmovevisual={(id, x, y) => void moveVisual(id, x, y)}
              onresizevisual={(id, x, y, w, h) => void resizeVisual(id, x, y, w, h)}
              ondeletevisual={(id) => void deleteVisual(id)}
            />
          {:else if activeView === 'table'}
            <TableView
              tables={doc.tree.tables}
              table={dataTable}
              {statuses}
              version={dataVersion}
              {refreshing}
              {selected}
              mode={tableMode}
              {canEdit}
              {canRefresh}
              onselect={(id) => void select(id)}
              onloadcsv={(table, reason) => (csvTarget = { table, reason })}
              ondatachanged={dataChanged}
              onerror={fail}
              oninfo={(i) => (tableInfo = i)}
              onmessage={(message) => (status = { message, isError: false })}
              onedit={applyEdits}
              onrename={renameObject}
              ondelete={(id) => void deleteObject('column', id)}
              onnewcolumn={startNewColumn}
              onnewmeasure={startNewMeasure}
              onrefresh={(name) => void startRefresh([name])}
              bind:parsePeople={parsePeopleRequest}
              groupItem={(name) => {
                const column = dataTable?.columns.find((c) => c.name === name)
                return dataTable && column ? groupItem(dataTable, column) : null
              }}
            />
          {:else if activeView === 'model'}
            <ModelView
              tree={doc.tree}
              {diagram}
              {selected}
              onselect={(id) => void select(id)}
              zoom={modelZoom}
              onzoom={(p) => (modelZoom = p)}
              fitToken={modelFitToken}
              {canEdit}
              onupdate={updateDiagram}
              onrelate={(draft) => (relationshipDraft = draft)}
              deleteItems={deleteItem}
            />
          {:else if activeView === 'dax'}
            <DaxQueryView bind:this={daxView} bind:tabs={daxTabs} bind:active={daxActive} hasData={dataLoaded} nextId={() => ++daxSeq} />
          {:else}
            <TmdlView {tmdl} error={tmdlError} loading={tmdlLoading} bind:path={tmdlPath} />
          {/if}
        {/key}
      {/if}
      {#if activeView === 'report' && report && slideshow != null && bookmarks?.[slideshow]}
        {@const current = bookmarks[slideshow]}
        <div class="slideshow" role="group" aria-label="Bookmark slideshow" bind:this={slideshowBar}>
          <button class="prev" onkeydown={slideshowKey} onclick={() => void stepSlideshow(-1)} disabled={slideshow === 0} aria-label="Previous bookmark" title="Previous bookmark">
            <Icon name="chevronLeft" size={16} />
          </button>
          <span class="slide-name">{current.displayName}</span>
          <span class="slide-count">{slideshow + 1} of {bookmarks.length}</span>
          <button class="next" onkeydown={slideshowKey} onclick={() => void stepSlideshow(1)} disabled={slideshow === bookmarks.length - 1} aria-label="Next bookmark" title="Next bookmark">
            <Icon name="chevron" size={16} />
          </button>
          <button class="exit" onkeydown={slideshowKey} onclick={exitSlideshow} aria-label="Exit the bookmark slideshow" title="Exit (Esc)">
            <Icon name="close" size={16} />
          </button>
        </div>
      {/if}
      {#if activeView === 'report' && report}
        <div class="page-nav">
          {#if reports.length > 1}
            <label class="report-pick" title="This project has several reports">
              <Icon name="report" size={14} />
              <select value={report.id} onchange={(e) => selectReport(Number((e.currentTarget as HTMLSelectElement).value))} aria-label="Report">
                {#each reports as r (r.id)}<option value={r.id}>{r.name}</option>{/each}
              </select>
            </label>
          {/if}
          <PageTabs
            pages={report.pages}
            activeId={page?.id ?? null}
            {canEdit}
            onselect={selectPage}
            onaddpage={() => void addPage()}
            onrenamepage={(name, display) => void renamePage(name, display)}
            ondeletepage={(name) => void deletePage(name)}
          />
        </div>
      {/if}
    </main>

    {#if doc}
      {@render explainPane()}
      {#if activeView === 'report'}
        {#if panes.properties}{@render propertiesPane(true)}{/if}
        {#if panes.bookmarks}
          <Pane title="Bookmarks" icon="bookmarks" collapsed={collapsed.bookmarks} ontogglecollapse={() => (collapsed = { ...collapsed, bookmarks: !collapsed.bookmarks })} onclose={() => (panes = { ...panes, bookmarks: false })}>
            <BookmarksPane {bookmarks} error={bookmarksError} active={activeBookmark} onapply={(name) => void applyBookmark(name)} onview={() => void startSlideshow()} />
          </Pane>
        {/if}
        {#if panes.selection}
          <Pane title="Selection" icon="selection" collapsed={collapsed.selection} ontogglecollapse={() => (collapsed = { ...collapsed, selection: !collapsed.selection })} onclose={() => (panes = { ...panes, selection: false })}>
            <SelectionPane {page} selectedId={selectedVisualId} onselect={(id) => selectVisual(id)} />
          </Pane>
        {/if}
        {#if panes.filters}
          <Pane title="Filters" icon="filter" collapsed={collapsed.filters} ontogglecollapse={() => (collapsed = { ...collapsed, filters: !collapsed.filters })} width={232}>
            <FiltersPane
              {report}
              {page}
              visual={selectedVisual}
              {selected}
              onselect={(id) => void select(id)}
              selections={canvasInfo?.selections ?? []}
              onclearselection={(v) => void clearCanvasSelection(v)}
              onselectvisualname={selectVisualByName}
            />
          </Pane>
        {/if}
        <Pane title="Visualizations" icon="report" collapsed={collapsed.viz} ontogglecollapse={() => (collapsed = { ...collapsed, viz: !collapsed.viz })} width={248}>
          <VisualizationsPane
            visual={selectedVisual}
            {page}
            {canEdit}
            docId={doc?.summary.docId ?? null}
            reportName={report?.name ?? null}
            {selectedField}
            onselectfield={selectField}
            onedited={reportEdited}
            onstatus={(message, isError = false) => (status = { message, isError })}
          />
        </Pane>
        {@render dataPane(false)}
      {:else if activeView === 'model'}
        {@render propertiesPane(false)}
        {@render dataPane(true)}
      {:else}
        {#if panes.properties}{@render propertiesPane(true)}{/if}
        {@render dataPane(false)}
      {/if}
    {/if}
  </div>

  {#if run && refreshPanelOpen}
    <RefreshPanel
      {run}
      oncancel={cancelRefresh}
      onclose={() => (refreshPanelOpen = false)}
      onloadcsv={(table, reason) => (csvTarget = { table, reason })}
      onselecttable={showTable}
    />
  {/if}

  {#if csvTarget}
    {@const target = csvTarget}
    <CsvDialog table={target.table} reason={target.reason} onclose={() => (csvTarget = null)} onloaded={(result) => csvLoaded(target.table, result)} />
  {/if}

  {#if powerQuery && doc}
    <PowerQueryDialog tree={doc.tree} docId={doc.summary.docId} initial={powerQuery.initial} onclose={() => (powerQuery = null)} />
  {/if}

  {#if viewAsOpen && doc && security}
    <ViewAsDialog roles={security.roles} perspectives={perspectives ?? []} cultures={cultures?.cultures ?? []} current={security.viewAs} onclose={() => (viewAsOpen = false)} onapplied={viewAsApplied} />
  {/if}
  {#if perspectivesOpen && doc && perspectives}
    <PerspectivesDialog
      docId={doc.summary.docId}
      {perspectives}
      tables={doc.tree.tables}
      onclose={() => (perspectivesOpen = false)}
      onchanged={(result, message) => void perspectivesChanged(result, message)}
    />
  {/if}
  {#if translationsOpen && doc && cultures}
    <TranslationsDialog docId={doc.summary.docId} data={cultures} onclose={() => (translationsOpen = false)} onchanged={(result, message) => void translationsChanged(result, message)} />
  {/if}
  {#if manageRolesOpen && doc && security}
    <ManageRolesDialog docId={doc.summary.docId} roles={security.roles} tables={doc.tree.tables} onclose={() => (manageRolesOpen = false)} onchanged={(result, message) => void rolesChanged(result, message)} />
  {/if}

  {#if dateTableId != null && doc}
    {@const id = dateTableId}
    {@const target = doc.tree.tables.find((t) => t.id === id)}
    {#if target}
      <DateTableDialog
        table={target}
        validate={(column) => validateDateTable(id, column)}
        apply={(column, label) => applyDateTable(id, column, label)}
        onclose={() => (dateTableId = null)}
      />
    {/if}
  {/if}

  {#if kpiDialog}
    {@const k = kpiDialog}
    <KpiDialog name={k.name} current={k.current} measures={k.measures} apply={(params) => applyKpi(k.measureId, k.name, params)} onclose={() => (kpiDialog = null)} />
  {/if}

  {#if relationshipDraft && doc}
    {@const draft = relationshipDraft}
    <RelationshipsDialog
      relationships={doc.tree.relationships}
      tables={doc.tree.tables}
      {selected}
      {canEdit}
      initial={draft}
      onselect={(id) => void select(id)}
      validate={validateRelationship}
      apply={(edit, label) => applyEdits([edit], label)}
      ondetect={detectRelationships}
      onclose={() => (relationshipDraft = null)}
    />
  {/if}

  {#if relationshipsOpen && doc}
    <RelationshipsDialog
      relationships={doc.tree.relationships}
      tables={doc.tree.tables}
      {selected}
      {canEdit}
      onselect={(id) => void select(id)}
      validate={validateRelationship}
      apply={(edit, label) => applyEdits([edit], label)}
      ondetect={detectRelationships}
      dependents={relationshipDependents}
      onclose={() => (relationshipsOpen = false)}
    />
  {/if}

  {#if enterDataDialog && doc}
    {@const d = enterDataDialog}
    {@const tree = doc.tree}
    {#key d.key}
      <EnterDataDialog
        title={d.tableId === null ? 'Create Table' : `Edit data: ${d.name}`}
        initialName={d.name}
        nameEditable={d.tableId === null}
        initial={d.grid}
        taken={[...tree.tables.map((t) => t.name), ...tree.expressions.map((e) => e.name)]}
        load={(name, content) => loadEnterData(d.tableId, name, content)}
        onclose={() => (enterDataDialog = null)}
      />
    {/key}
  {/if}

  {#if groupDialog && doc}
    {@const g = groupDialog}
    {#key g.key}
      <GroupDialog info={g.info} taken={g.taken} apply={(params) => applyGroup(g.info, params)} onclose={() => (groupDialog = null)} />
    {/key}
  {/if}

  {#if fieldParamDialog && doc}
    {@const fp = fieldParamDialog}
    {#key fp.key}
      <FieldParameterDialog
        info={fp.info}
        tables={doc.tree.tables}
        apply={(name, fields) => applyFieldParameter(fp.info, name, fields)}
        onclose={() => (fieldParamDialog = null)}
      />
    {/key}
  {/if}

  {#if whatIfDialog && doc}
    {@const wi = whatIfDialog}
    {#key wi.key}
      <NumericRangeDialog
        tables={doc.tree.tables.map((t) => t.name)}
        measures={doc.tree.tables.flatMap((t) => t.measures.map((m) => m.name))}
        page={wi.page?.displayName ?? null}
        apply={(params) => applyWhatIf(wi.page, params)}
        onclose={() => (whatIfDialog = null)}
      />
    {/key}
  {/if}

  {#if suggestOpen && doc}
    {@const current = doc}
    {#await import('./components/ai/SuggestMeasureDialog.svelte') then { default: SuggestMeasureDialog }}
      <SuggestMeasureDialog
        docId={current.summary.docId}
        tables={current.tree.tables.filter((t) => t.kind !== 'remote').map((t) => t.name)}
        initialTable={selection?.table.name ?? null}
        status={aiStatus}
        ask={askConsent}
        onclose={() => (suggestOpen = false)}
        onoptions={openAiOptions}
        onopenquery={(query) => {
          suggestOpen = false
          quickQuery(query)
        }}
        ondatachanged={() => void dataChanged()}
      />
    {/await}
  {/if}

  {#if optionsOpen}
    {#await import('./components/ai/OptionsDialog.svelte') then { default: OptionsDialog }}
      <OptionsDialog
        status={aiStatus}
        demo={aiDemo}
        page={optionsPage}
        onstatus={(s) => (aiStatus = s)}
        onclose={() => (optionsOpen = false)}
        docId={doc?.summary.docId ?? null}
        editable={canEdit}
        onfilechanged={fileOptionChanged}
      />
    {/await}
  {/if}

  {#if recovery}
    {@const journals = recovery}
    {#await import('./components/RecoveryDialog.svelte') then { default: RecoveryDialog }}
      <RecoveryDialog
        {journals}
        pending={recoveryPending}
        onrestore={(id) => void restoreRecovery(id)}
        onopensaved={(id) => {
          const path = journals.find((j) => j.recoveryId === id)?.path
          if (!path) return
          recovery = null
          void openPath(path)
        }}
        ondiscard={(id) => {
          const journal = journals.find((j) => j.recoveryId === id)
          if (journal) void discardRecovery(journal)
        }}
        onclose={() => (recovery = null)}
      />
    {/await}
  {/if}

  {#if compare && doc && compare.docId === doc.summary.docId}
    {@const c = compare}
    {#await import('./components/CompareDialog.svelte') then { default: CompareDialog }}
      <CompareDialog
        fileName={doc.summary.fileName}
        against={c.against}
        changes={c.against === null && external?.docId === c.docId ? external.changes : []}
        diff={c.diff}
        error={c.error}
        onreload={c.against === null && external?.docId === c.docId ? () => void reloadFromDisk() : null}
        onkeep={c.against === null && external?.docId === c.docId ? keepMine : null}
        onclose={() => (compare = null)}
      />
    {/await}
  {/if}

  {#if consentRequest}
    {@const request = consentRequest}
    {#key request}
      {#await import('./components/ai/ConsentDialog.svelte') then { default: ConsentDialog }}
        <ConsentDialog need={request.need} preview={request.preview} ondone={consentDone} />
      {/await}
    {/key}
  {/if}

  {#if webLink}
    {@const url = webLink}
    <Modal title="Web link" width={480} onclose={() => (webLink = null)}>
      <p>This button opens a web page. DashCraft works offline and does not open links; copy it to open it in your browser if you trust it:</p>
      <p class="web-link"><code>{url}</code></p>
      {#snippet footer()}
        <button onclick={() => void copyLink(url)}>Copy link</button>
        <button onclick={() => (webLink = null)}>Close</button>
      {/snippet}
    </Modal>
  {/if}

  {#if question}
    {@const q = question}
    {#key q}
      <Modal title={q.title} width={460} onclose={() => answer(null)}>
        {#each q.text as line, i (i)}<p>{line}</p>{/each}
        {#snippet footer()}
          {#each q.choices as choice (choice.id)}
            <button class:primary={choice.primary} onclick={() => answer(choice.id)}>{choice.label}</button>
          {/each}
        {/snippet}
      </Modal>
    {/key}
  {/if}

  {#if deletion}
    {@const d = deletion}
    {#key d}
      <DeleteDialog check={d.check} ondelete={() => answerDelete(true)} oncancel={() => answerDelete(false)} />
    {/key}
  {/if}

  {#if diagnosticsOpen && doc}
    <DiagnosticsPanel
      diagnostics={doc.diagnostics}
      detection={doc.detection}
      {problems}
      {linting}
      bind:tab={diagnosticsTab}
      onselect={(id) => void select(id)}
      onclose={() => (diagnosticsOpen = false)}
    />
  {/if}

  <StatusBar
    text={statusText}
    message={status.message}
    isError={status.isError}
    summary={doc?.summary ?? null}
    data={dataStatus}
    zoom={statusZoom}
    {version}
    hasBackend={backend.hasBackend}
    {diagnosticsOpen}
    ontoggleDiagnostics={() => (diagnosticsOpen = !diagnosticsOpen)}
    {problems}
    onproblems={() => {
      diagnosticsTab = 'problems'
      diagnosticsOpen = true
    }}
  />
</div>

{#if backstage}
  <Backstage
    section={backstage}
    {recent}
    {blobMap}
    {version}
    hasDoc={doc !== null}
    hasBackend={backend.hasBackend}
    onsection={(s) => (backstage = s)}
    onback={() => (backstage = null)}
    onopen={(kind) => void pickAndOpen(kind)}
    onopenpath={(path) => void openPath(path)}
    onremoverecent={(path) => void removeRecent(path)}
    onchooseblobmap={() => void chooseBlobMap()}
    onclearblobmap={() => void clearBlobMap()}
    onclosedoc={() => void closeDocument()}
    onsave={canEdit && !saving ? () => void saveDocument() : null}
    onsaveas={canEdit && !saving ? () => void saveAsProject() : null}
    canExport={localModel}
    onexport={(kind) => void exportDocument(kind)}
    oncompare={doc ? (kind) => void (kind === 'disk' ? compareWithDisk() : compareWithPath(kind)) : null}
    onoptions={openAiOptions}
    aiEnabled={aiStatus?.enabled ?? false}
  />
{/if}

{#if busy}
  <div class="busy" role="progressbar" aria-label={busyLabel}>
    <div class="busy-card">
      <span class="spinner" aria-hidden="true"></span>
      <span>{busyLabel}</span>
    </div>
  </div>
{/if}

<DropOverlay active={dragActive} />
<Toasts {toasts} ondismiss={dismiss} />

<style>
  .shell {
    display: flex;
    flex-direction: column;
    height: 100%;
  }

  .web-link code {
    display: block;
    padding: 6px 8px;
    background: var(--color-code-bg);
    font-family: var(--font-mono);
    word-break: break-all;
    user-select: all;
  }

  .bar {
    display: flex;
    flex: none;
    align-items: center;
    gap: 8px;
    padding: 6px 14px;
    border-bottom: 1px solid var(--color-warning-border);
    background: var(--color-warning-bar);
    font-size: 12px;
  }

  .bar-action {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 4px;
    margin-left: auto;
    padding: 3px 10px;
    border: 1px solid var(--color-border-strong);
    border-radius: 4px;
    background: var(--color-pane);
    font-size: 12px;
    cursor: pointer;
  }

  .bar-action.plain {
    margin-left: 0;
  }

  .view-as-user,
  .view-as-error {
    margin-left: 8px;
  }

  .view-as-error {
    color: var(--color-danger);
  }

  .bar-action:hover:not(:disabled) {
    background: var(--color-hover);
  }

  .bar-action:disabled {
    opacity: 0.5;
    cursor: default;
  }

  .bar-close {
    display: inline-grid;
    flex: none;
    place-items: center;
    width: 22px;
    height: 22px;
    border: none;
    border-radius: 3px;
    background: transparent;
    color: var(--color-text-muted);
    cursor: pointer;
  }

  .bar-close:hover {
    background: rgb(0 0 0 / 0.06);
  }

  .workspace {
    display: flex;
    flex: 1;
    min-height: 0;
  }

  .center {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
    background: var(--color-canvas);
  }

  .center > :global(:first-child) {
    flex: 1;
    min-height: 0;
  }

  .page-nav {
    display: flex;
    flex: none !important;
    min-width: 0;
  }

  .slideshow {
    display: flex;
    flex: none !important;
    align-items: center;
    justify-content: center;
    gap: 8px;
    min-width: 0;
    padding: 4px 12px;
    border-top: 1px solid var(--color-border);
    background: var(--color-surface, #fff);
  }

  .slideshow button {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    border: none;
    border-radius: 4px;
    background: transparent;
    cursor: pointer;
  }

  .slideshow button:hover:not(:disabled) {
    background: var(--color-hover);
  }

  .slideshow button:disabled {
    color: var(--color-text-subtle);
    cursor: default;
  }

  .slideshow .exit {
    margin-left: 16px;
  }

  .slide-name {
    overflow: hidden;
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .slide-count {
    color: var(--color-text-muted);
  }

  .page-nav :global(.page-tabs) {
    flex: 1;
    min-width: 0;
  }

  .report-pick {
    display: flex;
    flex: none;
    align-items: center;
    gap: 6px;
    padding: 0 8px;
    border-top: 1px solid var(--color-border);
    border-right: 1px solid var(--color-border);
    background: var(--color-pagetabs);
    color: var(--color-text-muted);
  }

  .report-pick select {
    max-width: 220px;
    border: 1px solid var(--color-border-strong);
    border-radius: 3px;
    background: var(--color-pane);
    font-size: 12px;
  }

  .welcome {
    display: grid;
    place-items: center;
    height: 100%;
    background: var(--color-canvas);
  }

  .welcome-card {
    display: flex;
    flex-direction: column;
    align-items: center;
    gap: 8px;
    max-width: 640px;
    padding: 32px 40px;
    border-radius: 6px;
    background: var(--color-pane);
    box-shadow: 0 1.6px 3.6px rgb(0 0 0 / 0.13), 0 0.3px 0.9px rgb(0 0 0 / 0.11);
    text-align: center;
  }

  .welcome-card h2 {
    margin: 0;
    font-size: 22px;
    font-weight: 600;
  }

  .welcome-card p {
    margin: 0;
  }

  .welcome-actions {
    display: flex;
    gap: 12px;
    margin: 16px 0 8px;
  }

  .welcome-actions button {
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 8px;
    width: 140px;
    height: 96px;
    border: 1px solid var(--color-border);
    border-radius: 6px;
    background: var(--color-pane);
    cursor: pointer;
  }

  .welcome-actions button:hover:not(:disabled) {
    border-color: var(--color-brand);
    background: var(--color-brand-soft);
  }

  .welcome-actions button:disabled {
    color: var(--color-text-disabled);
    cursor: default;
  }

  .small {
    font-size: 12px;
  }

  .busy {
    position: fixed;
    inset: var(--titlebar-height) 0 var(--statusbar-height);
    z-index: 150;
    display: grid;
    place-items: center;
    background: rgb(255 255 255 / 0.55);
  }

  .busy-card {
    display: flex;
    align-items: center;
    gap: 12px;
    padding: 14px 20px;
    border: 1px solid var(--color-border-strong);
    border-radius: 6px;
    background: var(--color-pane);
    box-shadow: 0 8px 24px rgb(0 0 0 / 0.12);
  }

  .spinner {
    width: 20px;
    height: 20px;
    border: 3px solid var(--color-border);
    border-top-color: var(--color-brand);
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .spinner {
      animation-duration: 2.4s;
    }
  }

  .pane-tabs {
    display: flex;
    gap: 16px;
    padding: 0 12px;
    border-bottom: 1px solid var(--color-border);
  }

  .pane-tabs button {
    padding: 6px 0;
    border: none;
    border-bottom: 2px solid transparent;
    background: transparent;
    color: var(--color-text-muted);
    font-size: 12px;
    cursor: pointer;
  }

  .pane-tabs button.active {
    border-bottom-color: var(--color-brand);
    color: var(--color-text);
    font-weight: 600;
  }
</style>
