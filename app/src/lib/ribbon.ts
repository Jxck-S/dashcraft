// The ribbon of each view, as in Power BI Desktop (tab, group and button names and order from
// Microsoft Learn: see app/docs/desktop-ui-reference.md). Commands DashCraft implements are
// enabled and wired to `RibbonContext.act`; everything else is shown disabled with the "Not
// available in DashCraft (yet)" tooltip.

import type { BlobMapDto, ColumnDto, MeasureDto, ReportThemeDto, TableDto } from './bindings'
import { dataTypeLabel } from './data'
import { groupBlocker } from './groups'
import { calcGroupBlocker } from './calcGroups'
import { fieldParameterBlocker } from './fieldParameters'
import { rolesBlocker } from './roles'
import {
  DATA_CATEGORIES,
  DATA_TYPES,
  SUMMARIZE_BY,
  dataCategoryValue,
  dataTypeBlocker,
  dateTableBlocker,
  dateTableMenu,
  enterDataBlocker,
  homeTableOptions,
  isDateTable,
  newColumnBlocker,
  newMeasureBlocker,
  newMeasureTable,
  newTableBlocker,
  summarizeByValue,
  withCurrent,
} from './modeling'
import { sortByChoices, type ColumnToolsField } from './tableview'
import {
  KIND_LABELS,
  MAX_DECIMALS,
  currencyOptions,
  decimalsApply,
  decimalsValue,
  formatChange,
  formatOptions,
  formatValue,
  percentApplies,
  setCurrency,
  setThousands,
  stepDecimals,
  thousandsApplies,
  togglePercent,
  type FormatCatalog,
  type FormatChange,
  type FormatState,
} from './formatString'
import { button, field, group, row, small, stack, type MenuItem, type RibbonControl, type RibbonGroup, type RibbonTab, type ViewId, type ZoomMode } from './shell'

/** The model object selected in the Data pane, for the contextual tabs. */
export type RibbonSelection =
  | { kind: 'measure'; measure: MeasureDto; table: TableDto }
  | { kind: 'column'; column: ColumnDto; table: TableDto }
  | { kind: 'table'; table: TableDto }

/** The measure or column a Formatting change applies to. */
export type FormatTarget = { kind: 'measure'; measure: MeasureDto } | { kind: 'column'; column: ColumnDto }

export interface RibbonActions {
  refresh: () => void
  transformData: () => void
  editParameters: () => void
  chooseBlobMap: () => void
  clearBlobMap: () => void
  loadCsv: (table: string) => void
  manageRelationships: () => void
  setZoomMode: (mode: ZoomMode) => void
  togglePane: (pane: 'filters' | 'bookmarks' | 'selection' | 'properties') => void
  setCanvasMode: (mode: 'wireframe' | 'outline') => void
  /** "Reset to default": the report's saved slicer selections, no cross-filter. */
  resetToDefault: () => void
  daxComment: (add: boolean) => void
  refreshTable: (table: string) => void
  setTableMode: (mode: 'grid' | 'schema') => void
  columnStats: (column: string) => void
  parsePeople: (column: string) => void
  about: () => void
  /** AI: the Suggest a measure dialog. */
  suggestMeasure: () => void
  /** AI: the Explain with AI pane for a measure. */
  explainMeasure: (measure: MeasureDto, table: TableDto) => void
  /** File → Options and settings → Options → AI. */
  aiOptions: () => void
  /** Modeling → View as: the "View as roles" dialog. */
  viewAs: () => void
  /** Modeling → Manage roles: the "Manage roles" dialog (create, rename, delete roles; table filters; members). */
  manageRoles: () => void
  /** Modeling → Perspectives: the Perspectives dialog (create, rename, delete perspectives; their tables and members). */
  perspectives: () => void
  /** Modeling → Translations: the Translations dialog (cultures; translated captions, descriptions and display folders). */
  translations: () => void
  /** New column: a calculated column of `table`, written in the formula bar. */
  newColumn: (table: TableDto) => void
  /** New measure: a measure whose home table is `table`, written in the formula bar. */
  newMeasure: (table: TableDto) => void
  /** New table: a calculated table, written in the formula bar. */
  newTable: () => void
  /** Calculation group: a new calculation group, shown in the Model view with its first item in the formula bar. */
  newCalcGroup: () => void
  /** New parameter → Fields: the Parameters dialog for a new field parameter (M11.2). */
  newFieldParameter: () => void
  /** New parameter → Numeric range: the Parameters dialog for a what-if parameter (M11.3). */
  newWhatIf: () => void
  /** Edit the selected field parameter's fields in the Parameters dialog. */
  editFieldParameter: (tableId: number) => void
  /** Enter data: the Create Table dialog (a static table typed or pasted in). */
  enterData: () => void
  /** Measure tools → Home table: moves `measure` to the table named `table`. */
  moveMeasure: (measure: MeasureDto, table: string) => void
  /** Mark as date table / Date table settings: the dialog for `table`. */
  markDateTable: (table: TableDto) => void
  /** Column tools: changes one property of `column` (one undo step; a refusal shows in the status bar). */
  editColumn: (column: ColumnDto, field: ColumnToolsField, value: string) => void
  /** Column tools / Table tools → Name: renames the object (`model.object.rename`). */
  rename: (objectId: number, name: string, newName: string) => void
  /** New group / Edit groups: the Groups dialog for `column` of `table`. */
  dataGroups: (table: TableDto, column: ColumnDto) => void
  /** Measure tools / Column tools → Formatting: applies a format change (one undo step; a refusal shows in the status bar). */
  applyFormat: (target: FormatTarget, change: FormatChange) => void
  /** Measure tools → KPI: the KPI dialog of `measure`. */
  openKpi: (measure: MeasureDto) => void
}

export interface RibbonContext {
  view: ViewId
  hasDoc: boolean
  hasBackend: boolean
  /** A local semantic model is loaded. */
  localModel: boolean
  /** The document's model can be edited (local, not read-only). */
  canEdit: boolean
  canRefresh: boolean
  refreshing: boolean
  blobMap: BlobMapDto | null
  /** Tables "Load CSV manually…" can fill. */
  csvTables: string[]
  hasParameters: boolean
  hasReport: boolean
  theme: ReportThemeDto | null
  zoomMode: ZoomMode
  panes: { filters: boolean; bookmarks: boolean; selection: boolean; properties: boolean }
  canvasMode: 'wireframe' | 'outline'
  /** The canvas has slicer selections or a cross-filter that differ from the report's saved state. */
  canReset: boolean
  /** Data pane selection (contextual tabs in the Report view). */
  selection: RibbonSelection | null
  /** The model's tables (New measure's default home table, Home table choices). */
  tables: TableDto[]
  /** Table view: the table shown, its grid mode and the selected grid column. */
  table: TableDto | null
  tableCanLoadCsv: boolean
  tableMode: 'grid' | 'schema'
  column: { name: string; dataType: string; derived: boolean; formatString: string | null } | null
  /** The opt-in AI features can run (enabled with a provider); else why not (tooltip). */
  ai: { ready: boolean; reason: string | null }
  /** The currencies and date/time formats of the Formatting controls (`model.format.catalog`; `null` until loaded). */
  formatCatalog: FormatCatalog | null
  /**
   * Row-level security and perspectives: the model's role and perspective counts (`null` until
   * known) and whether "View as" is active.
   */
  security: { roles: number | null; perspectives: number | null; cultures?: number | null; active: boolean; label: string }
  /** The selected table when it is a field parameter (`model.fieldParameter.get`), else `null`. */
  fieldParameter: { tableId: number; name: string } | null
  act: RibbonActions
}

const off = (id: string, label: string, icon: Parameters<typeof button>[2]) => button(id, label, icon)
const offSmall = (id: string, label: string, icon: Parameters<typeof button>[2]) => small(id, label, icon)

function clipboard(): RibbonGroup {
  return group(
    'clipboard',
    'Clipboard',
    button('paste', 'Paste', 'paste'),
    stack('clip-stack', offSmall('cut', 'Cut', 'cut'), offSmall('copy', 'Copy', 'copy'), offSmall('format-painter', 'Format painter', 'formatPainter')),
  )
}

function data(ctx: RibbonContext): RibbonGroup {
  return group(
    'data',
    'Data',
    off('get-data', 'Get data', 'getData'),
    off('excel', 'Excel workbook', 'excel'),
    off('onelake', 'OneLake catalog', 'onelake'),
    off('sql-server', 'SQL Server', 'sqlServer'),
    enterData(ctx),
    off('dataverse', 'Dataverse', 'dataverse'),
    off('recent-sources', 'Recent sources', 'recentSources'),
  )
}

function queries(ctx: RibbonContext): RibbonGroup {
  const { act } = ctx
  const menu: MenuItem[] = [
    { label: 'Transform data', icon: 'transformData', enabled: ctx.localModel, title: 'Power Query Editor (read-only): M queries, parameters, DAX', onclick: act.transformData },
    { label: 'Data source settings', icon: 'blob', enabled: ctx.hasBackend && !ctx.refreshing, title: 'Blob map…: AzureStorage.Blobs URLs → local files (no network)', onclick: act.chooseBlobMap },
    ...(ctx.blobMap?.path ? [{ label: 'Stop using the blob map', icon: 'close' as const, enabled: !ctx.refreshing, onclick: act.clearBlobMap }] : []),
    { label: 'Edit parameters', icon: 'parameter', enabled: ctx.hasParameters, title: 'Show the parameters (read-only)', onclick: act.editParameters },
    { separator: true, label: '' },
    { header: true, label: 'Load CSV manually…' },
    ...(ctx.csvTables.length > 0
      ? ctx.csvTables.map((t): MenuItem => ({ label: t, icon: 'csv', enabled: ctx.hasBackend && !ctx.refreshing, onclick: () => act.loadCsv(t) }))
      : [{ label: 'No table can load a CSV', enabled: false }]),
  ]
  return group(
    'queries',
    'Queries',
    button('transform-data', 'Transform data', 'transformData', {
      enabled: ctx.localModel,
      split: true,
      menu,
      title: 'Transform data: the Power Query Editor (read-only). The arrow has Data source settings (blob map), Edit parameters and Load CSV manually…',
      onclick: act.transformData,
    }),
    button('refresh', 'Refresh', 'refresh', {
      enabled: ctx.canRefresh && !ctx.refreshing,
      title: ctx.refreshing ? 'A refresh is running' : 'Refresh all tables offline: M queries (through the blob map), then calculated columns and tables',
      onclick: act.refresh,
    }),
  )
}

/** Home → Calculations: New measure and Quick measure (not available). */
function calculations(ctx: RibbonContext): RibbonGroup {
  const quick = off('quick-measure', 'Quick measure', 'quickMeasure')
  return ctx.view === 'model' ? group('calculations', 'Calculations', newMeasure(ctx), quick, calcGroup(ctx)) : group('calculations', 'Calculations', newMeasure(ctx), quick)
}

/**
 * DashCraft's opt-in AI features (pbi-ai; neutral name, Fluent "Sparkle" icon). Visible but
 * disabled until AI is turned on with a provider in Options; "AI options" always opens them.
 */
function aiGroup(ctx: RibbonContext, measure: { measure: MeasureDto; table: TableDto } | null): RibbonGroup {
  const { act } = ctx
  const offTitle = ctx.ai.reason ?? undefined
  const suggestTitle = !ctx.ai.ready
    ? offTitle
    : ctx.localModel
      ? 'Suggest a measure (AI): describe it in plain language and get DAX, checked locally. Never written to the model.'
      : 'Needs a document with a local model'
  const explainTitle = !ctx.ai.ready
    ? offTitle
    : !ctx.localModel
      ? 'Needs a document with a local model'
      : measure
        ? `Explain ${measure.measure.name} with AI: what it computes, filter context, dependencies, caveats`
        : 'Select a measure in the Data pane first'
  return group(
    'ai',
    'AI',
    button('ai-suggest-measure', 'Suggest a measure', 'ai', { enabled: ctx.ai.ready && ctx.localModel, title: suggestTitle, onclick: act.suggestMeasure }),
    stack(
      'ai-stack',
      small('ai-explain-measure', 'Explain measure', 'ai', {
        enabled: ctx.ai.ready && ctx.localModel && measure !== null,
        title: explainTitle,
        onclick: () => measure && act.explainMeasure(measure.measure, measure.table),
      }),
      small('ai-options', 'AI options', 'settings', { enabled: ctx.hasBackend, title: 'File → Options and settings → Options → AI: turn AI on, providers, keys, consents', onclick: act.aiOptions }),
    ),
  )
}

function selectedMeasure(ctx: RibbonContext): { measure: MeasureDto; table: TableDto } | null {
  return ctx.selection?.kind === 'measure' ? { measure: ctx.selection.measure, table: ctx.selection.table } : null
}

function manageRelationships(ctx: RibbonContext) {
  return button('manage-relationships', 'Manage relationships', 'manageRelationships', {
    enabled: ctx.localModel,
    title: 'Manage relationships: create, edit and delete relationships',
    onclick: ctx.act.manageRelationships,
  })
}

/** New column: a calculated column of `table` (Table view: the table shown; else the Data pane selection's). */
function newColumn(ctx: RibbonContext, table: TableDto | null = ctx.view === 'table' ? ctx.table : (ctx.selection?.table ?? null)) {
  const blocker = newColumnBlocker(table, ctx.hasBackend && ctx.localModel)
  return button('new-column', 'New column', 'newColumn', {
    enabled: blocker === null,
    title: blocker ?? `Add a calculated column to '${table?.name}': write its DAX formula in the formula bar`,
    onclick: () => {
      if (table) ctx.act.newColumn(table)
    },
  })
}

/**
 * New measure: a measure of `preferred` (Table view: the table shown; else the Data pane
 * selection's), else of the first visible table that can hold measures.
 */
function newMeasure(ctx: RibbonContext, preferred: TableDto | null = ctx.view === 'table' ? ctx.table : (ctx.selection?.table ?? null)) {
  const table = newMeasureTable(ctx.tables, preferred)
  const blocker = newMeasureBlocker(table, ctx.hasBackend && ctx.localModel)
  return button('new-measure', 'New measure', 'newMeasure', {
    enabled: blocker === null,
    title: blocker ?? `Add a measure to '${table?.name}': write its DAX formula in the formula bar`,
    onclick: () => {
      if (table) ctx.act.newMeasure(table)
    },
  })
}

/** New table: a calculated table written in the formula bar. */
function newTable(ctx: RibbonContext) {
  const blocker = newTableBlocker(ctx.hasBackend && ctx.localModel)
  return button('new-table', 'New table', 'newTable', {
    enabled: blocker === null,
    title: blocker ?? 'Add a calculated table: write its DAX table expression in the formula bar',
    onclick: ctx.act.newTable,
  })
}

/** Calculation group (Modeling, Model view Home): a new calculation group with one item (M11.1). */
function calcGroup(ctx: RibbonContext) {
  const blocker = calcGroupBlocker(ctx.hasBackend && ctx.localModel)
  return button('calculation-group', 'Calculation group', 'calcGroup', {
    enabled: blocker === null,
    title: blocker ?? 'Add a calculation group: items that change how measures calculate (time intelligence, currency); turns on Discourage implicit measures',
    onclick: ctx.act.newCalcGroup,
  })
}

/** New parameter (Modeling): Numeric range, a what-if parameter (M11.3), and Fields, a field parameter (M11.2); edits the selected field parameter. */
function newParameter(ctx: RibbonContext) {
  const blocker = fieldParameterBlocker(ctx.hasBackend && ctx.localModel)
  const fp = ctx.fieldParameter
  return button('new-parameter', 'New parameter', 'newParameter', {
    enabled: blocker === null,
    title: blocker ?? 'New parameter: a numeric range or fields report readers can switch',
    menu: [
      {
        label: 'Numeric range',
        icon: 'newParameter',
        enabled: blocker === null,
        title: blocker ?? 'Add a what-if parameter: a range of numbers, a measure returning the selected one and a slider',
        onclick: ctx.act.newWhatIf,
      },
      {
        label: 'Fields',
        icon: 'newParameter',
        enabled: blocker === null,
        title: blocker ?? 'Add a field parameter: pick measures or columns, their order and display names',
        onclick: ctx.act.newFieldParameter,
      },
      {
        label: fp ? `Edit fields of '${fp.name}'` : 'Edit fields',
        icon: 'settings',
        enabled: blocker === null && fp !== null,
        title: blocker ?? (fp ? `Change the fields, order and display names of '${fp.name}'` : 'Select a field parameter in the Data pane first'),
        onclick: () => {
          if (fp) ctx.act.editFieldParameter(fp.tableId)
        },
      },
    ],
  })
}

/** Table tools → Calendars → Mark as date table: a dropdown with Mark as date table and Date table settings. */
function markDateTable(ctx: RibbonContext, t: TableDto) {
  const editable = ctx.hasBackend && ctx.localModel
  const blocker = dateTableBlocker(t, editable)
  return button('mark-date-table', 'Mark as date table', 'markDateTable', {
    enabled: blocker === null,
    title: blocker ?? (isDateTable(t) ? `'${t.name}' is marked as a date table: change its date column or unmark it` : `Mark '${t.name}' as a date table: choose its date column`),
    menu: dateTableMenu(t, editable, ctx.act.markDateTable),
  })
}

/** Column tools → Groups → Data groups: New data group, or Edit data groups of a group column. */
function dataGroups(ctx: RibbonContext, target: { table: TableDto; column: ColumnDto } | null) {
  const blocker = target ? groupBlocker(target.table, target.column, ctx.hasBackend && ctx.localModel) : 'Select a column of the model first'
  const isGroup = target?.column.isGroup ?? false
  const name = target?.column.name ?? ''
  const open = () => {
    if (target) ctx.act.dataGroups(target.table, target.column)
  }
  return button('data-groups', 'Data groups', 'dataGroups', {
    enabled: blocker === null,
    title: blocker ?? (isGroup ? `Edit the groups of '${name}'` : `Group the values of '${name}' into a new column (lists or bins)`),
    menu: [
      {
        label: 'New data group',
        icon: 'dataGroups',
        enabled: blocker === null && !isGroup,
        title: blocker ?? (isGroup ? `'${name}' is a group column: edit its groups` : `Group the values of '${name}' into a new column`),
        onclick: open,
      },
      {
        label: 'Edit data groups',
        icon: 'settings',
        enabled: blocker === null && isGroup,
        title: blocker ?? (isGroup ? `Edit the groups of '${name}'` : `'${name}' is not a group column`),
        onclick: open,
      },
    ],
  })
}

/** Enter data: a static table typed or pasted into the Create Table dialog. */
function enterData(ctx: RibbonContext) {
  const blocker = enterDataBlocker(ctx.hasBackend && ctx.localModel)
  return button('enter-data', 'Enter data', 'enterData', {
    enabled: blocker === null,
    title: blocker ?? 'Enter data: type or paste a small table and load it into the model',
    onclick: ctx.act.enterData,
  })
}

/**
 * Security: Manage roles (`security.role.*`), View as (row-level security, perspectives and
 * cultures, `security.viewAs`), Perspectives (`model.perspective.*`) and Translations
 * (`model.culture.*`, `model.translation.set`); the last two are DashCraft additions: Desktop has
 * no perspective or translation editor.
 */
function security(ctx: RibbonContext): RibbonGroup {
  const { roles, perspectives, active, label } = ctx.security
  const cultures = ctx.security.cultures ?? null
  const manage = ctx.hasBackend ? rolesBlocker(ctx.localModel) : 'Manage roles needs the desktop app'
  const enabled = ctx.hasBackend && ctx.localModel && ((roles ?? 0) > 0 || (perspectives ?? 0) > 0 || (cultures ?? 0) > 0)
  const title = !ctx.hasBackend
    ? undefined
    : !ctx.localModel
      ? 'View as: needs a document with a local model'
      : roles == null
        ? 'View as: reading the roles…'
        : roles === 0 && (perspectives ?? 0) === 0 && (cultures ?? 0) === 0
          ? 'View as: this model has no roles (row-level security), perspectives or cultures'
          : active
            ? `View as roles: now viewing as ${label}. Change the roles or the user, or stop viewing`
            : 'View as roles: see the report and the data as members of security roles and / or another user (row-level security; nothing is saved)'
  return group(
    'security',
    'Security',
    button('manage-roles', 'Manage roles', 'manageRoles', {
      enabled: manage === null && roles != null,
      title: manage ?? (roles == null ? 'Manage roles: reading the roles…' : 'Manage roles: create, rename and delete security roles and set their table filters (row-level security)'),
      onclick: ctx.act.manageRoles,
    }),
    button('view-as', 'View as', 'viewAs', { enabled, pressed: active, title, onclick: ctx.act.viewAs }),
    button('perspectives', 'Perspectives', 'perspectives', {
      enabled: manage === null && perspectives != null,
      title: manage
        ? manage.replace('Manage roles', 'Perspectives')
        : perspectives == null
          ? 'Perspectives: reading the perspectives…'
          : 'Perspectives: named subsets of the tables, columns, measures and hierarchies (View as one to see only its objects in the Data pane; not security)',
      onclick: ctx.act.perspectives,
    }),
    button('translations', 'Translations', 'language', {
      enabled: manage === null && cultures != null,
      title: manage
        ? manage.replace('Manage roles', 'Translations')
        : cultures == null
          ? 'Translations: reading the cultures…'
          : 'Translations: cultures with translated captions, descriptions and display folders (View as a culture to see its captions)',
      onclick: ctx.act.translations,
    }),
  )
}

function share(): RibbonGroup[] {
  return [group('sensitivity', 'Sensitivity', off('sensitivity', 'Sensitivity', 'sensitivity')), group('share', 'Share', off('publish', 'Publish', 'publish'))]
}

function homeTab(ctx: RibbonContext): RibbonTab {
  const groups: RibbonGroup[] = [clipboard()]
  switch (ctx.view) {
    case 'report':
      groups.push(
        data(ctx),
        queries(ctx),
        group('insert', 'Insert', off('new-visual', 'New visual', 'newVisual'), off('text-box', 'Text box', 'textBox'), off('more-visuals', 'More visuals', 'moreVisuals')),
        calculations(ctx),
        aiGroup(ctx, selectedMeasure(ctx)),
        ...share(),
      )
      break
    case 'table':
      groups.push(data(ctx), queries(ctx), calculations(ctx), aiGroup(ctx, selectedMeasure(ctx)), ...share())
      break
    case 'model':
      groups.push(
        data(ctx),
        queries(ctx),
        group('relationships', 'Relationships', manageRelationships(ctx)),
        calculations(ctx),
        aiGroup(ctx, selectedMeasure(ctx)),
        security(ctx),
        ...share(),
      )
      break
    case 'dax':
    case 'tmdl': {
      const editable = ctx.view === 'dax'
      groups.push(
        group(
          'editing',
          'Editing',
          off('format', 'Format', 'format'),
          button('comment', 'Comment', 'comment', { enabled: editable, title: editable ? 'Comment the selected lines (Ctrl+/)' : undefined, onclick: () => ctx.act.daxComment(true) }),
          button('uncomment', 'Uncomment', 'uncomment', { enabled: editable, title: editable ? 'Uncomment the selected lines (Ctrl+/)' : undefined, onclick: () => ctx.act.daxComment(false) }),
          off('find', 'Find', 'find'),
          off('replace', 'Replace', 'replace'),
          off('command-palette', 'Command palette', 'commandPalette'),
        ),
      )
      break
    }
  }
  return { id: 'home', label: 'Home', groups }
}

function insertTab(): RibbonTab {
  return {
    id: 'insert',
    label: 'Insert',
    groups: [
      group('pages', 'Pages', off('new-page', 'New page', 'newPage')),
      group('visuals', 'Visuals', off('new-visual', 'New visual', 'newVisual'), off('more-visuals', 'More visuals', 'moreVisuals')),
      group(
        'ai-visuals',
        'AI visuals',
        off('key-influencers', 'Key influencers', 'keyInfluencers'),
        off('decomposition-tree', 'Decomposition tree', 'decompositionTree'),
        off('qna', 'Q&A', 'qna'),
        off('narrative', 'Narrative', 'narrative'),
      ),
      group('power-platform', 'Power Platform', off('paginated', 'Paginated report', 'paginated'), off('power-apps', 'Power Apps', 'powerApps'), off('power-automate', 'Power Automate', 'powerAutomate')),
      group('elements', 'Elements', off('text-box', 'Text box', 'textBox'), off('buttons', 'Buttons', 'buttons'), off('shapes', 'Shapes', 'shapes'), off('image', 'Image', 'image')),
      group('sparklines', 'Sparklines', off('add-sparkline', 'Add', 'sparklines')),
    ],
  }
}

function modelingTab(ctx: RibbonContext): RibbonTab {
  return {
    id: 'modeling',
    label: 'Modeling',
    groups: [
      group('relationships', 'Relationships', manageRelationships(ctx)),
      group(
        'calculations',
        'Calculations',
        newMeasure(ctx),
        off('quick-measure', 'Quick measure', 'quickMeasure'),
        newColumn(ctx),
        newTable(ctx),
        calcGroup(ctx),
      ),
      aiGroup(ctx, selectedMeasure(ctx)),
      group('parameters', 'Parameters', newParameter(ctx)),
      group('page-refresh', 'Page refresh', off('change-detection', 'Change detection', 'pageRefresh')),
      security(ctx),
      group(
        'qna',
        'Q&A',
        off('qna-setup', 'Q&A setup', 'qnaSetup'),
        stack('qna-stack', offSmall('language', 'Language', 'language'), offSmall('linguistic-schema', 'Linguistic schema', 'linguisticSchema')),
      ),
    ],
  }
}

function designTab(ctx: RibbonContext): RibbonTab {
  return {
    id: 'design',
    label: 'Design',
    groups: [
      group(
        'themes',
        'Themes',
        { kind: 'themes', id: 'theme-gallery-view', theme: ctx.theme },
        off('theme-gallery', 'Theme gallery', 'themeGallery'),
        stack('theme-stack', offSmall('customize-theme', 'Customize theme', 'customizeTheme'), offSmall('download-theme', 'Download theme', 'downloadTheme'), offSmall('import-theme', 'Import theme', 'importTheme')),
      ),
      group('customize-page', 'Customize page', off('page-size', 'Page size', 'pageSize'), off('page-background', 'Page background', 'pageBackground'), off('wallpaper', 'Wallpaper', 'wallpaper')),
      group('design-help', 'Help', off('theme-help', 'How to create a theme', 'help')),
    ],
  }
}

function viewTab(ctx: RibbonContext): RibbonTab {
  const { act } = ctx
  const mode = (m: ZoomMode, label: string): MenuItem => ({ label, checked: ctx.zoomMode === m, enabled: ctx.hasReport, onclick: () => act.setZoomMode(m) })
  return {
    id: 'view',
    label: 'View',
    groups: [
      group(
        'scale',
        'Scale to fit',
        button('page-view', 'Page view', 'pageView', {
          enabled: ctx.hasReport,
          title: 'Page view: Fit to page, Fit to width, Actual size',
          menu: [mode('fitPage', 'Fit to page'), mode('fitWidth', 'Fit to width'), mode('actual', 'Actual size')],
        }),
      ),
      group('mobile', 'Mobile', off('mobile-layout', 'Mobile layout', 'mobileLayout')),
      group('page-options', 'Page options', stack('page-options-stack', offSmall('gridlines', 'Gridlines', 'gridlines'), offSmall('snap-to-grid', 'Snap to grid', 'snapToGrid'), offSmall('lock-objects', 'Lock objects', 'lockObjects'))),
      group(
        'show-panes',
        'Show panes',
        button('pane-filters', 'Filters', 'filter', { enabled: ctx.hasReport, pressed: ctx.panes.filters, title: 'Show or hide the Filters pane', onclick: () => act.togglePane('filters') }),
        button('pane-bookmarks', 'Bookmarks', 'bookmarks', { enabled: ctx.hasReport, pressed: ctx.panes.bookmarks, title: 'Show or hide the Bookmarks pane', onclick: () => act.togglePane('bookmarks') }),
        button('pane-selection', 'Selection', 'selection', { enabled: ctx.hasReport, pressed: ctx.panes.selection, title: 'Show or hide the Selection pane', onclick: () => act.togglePane('selection') }),
        off('pane-performance', 'Performance analyzer', 'performance'),
        off('pane-sync-slicers', 'Sync slicers', 'syncSlicers'),
      ),
      group(
        'dashcraft-canvas',
        'DashCraft',
        button('pane-properties', 'Properties', 'settings', {
          enabled: ctx.hasDoc,
          pressed: ctx.panes.properties,
          title: 'DashCraft: show the Properties pane (everything about the selected object: properties, DAX / M / JSON, source file)',
          onclick: () => act.togglePane('properties'),
        }),
        button('reset-default', 'Reset to default', 'undo', {
          enabled: ctx.hasReport && ctx.canReset,
          title: ctx.canReset
            ? 'Reset to default: the slicer selections saved in the report, no cross-filter, scroll positions reset'
            : 'Reset to default: the page already shows the report’s saved state',
          onclick: act.resetToDefault,
        }),
        button('canvas-outline', 'Outline', 'hierarchy', {
          enabled: ctx.hasReport,
          pressed: ctx.canvasMode === 'outline',
          title: 'DashCraft: show the page as a table of visuals (position, fields, filters) instead of the canvas',
          onclick: () => act.setCanvasMode(ctx.canvasMode === 'outline' ? 'wireframe' : 'outline'),
        }),
      ),
    ],
  }
}

function optimizeTab(): RibbonTab {
  return {
    id: 'optimize',
    label: 'Optimize',
    groups: [
      group('optimize-queries', 'Queries', off('pause-visuals', 'Pause visuals', 'pause'), off('refresh-visuals', 'Refresh visuals', 'refresh')),
      group('optimize-report', 'Report', off('optimization-presets', 'Optimization presets', 'optimizationPresets')),
      group('review', 'Review', off('performance-analyzer', 'Performance analyzer', 'performance')),
      group('apply', 'Apply', off('apply-all-slicers', 'Apply all slicers button', 'applySlicers')),
    ],
  }
}

function helpTab(ctx: RibbonContext): RibbonTab {
  return {
    id: 'help',
    label: 'Help',
    groups: [
      group(
        'help',
        'Help',
        off('guided-learning', 'Guided learning', 'guidedLearning'),
        off('documentation', 'Documentation', 'documentation'),
        off('training-videos', 'Training videos', 'training'),
        off('support', 'Support', 'support'),
        button('about', 'About', 'about', { enabled: true, title: 'About DashCraft: version, licenses, notices', onclick: ctx.act.about }),
      ),
      group('community', 'Community', off('blog', 'Blog', 'blog'), off('community', 'Community', 'community'), off('submit-idea', 'Submit an idea', 'idea')),
    ],
  }
}

/** Measure tools → Home table: a list of the tables that can hold the measure (read-only without a local model). */
function homeTable(ctx: RibbonContext, m: MeasureDto, t: TableDto) {
  if (!ctx.hasBackend || !ctx.localModel) return field('home-table', 'Home table', t.name, { icon: 'table', width: 170 })
  return field('home-table', 'Home table', t.name, {
    icon: 'table',
    width: 170,
    title: `Home table of ${m.name}: the table it is listed under`,
    options: homeTableOptions(ctx.tables, t.name),
    onchange: (table) => {
      if (table !== t.name) ctx.act.moveMeasure(m, table)
    },
  })
}

const DYNAMIC_REASON = 'The format is dynamic: its format string expression decides (formula bar → Format)'

/**
 * Measure tools / Column tools → Formatting, as in Desktop: the Format list, then Currency, %,
 * the thousands separator, the decimal buttons and Decimal places (`reason`: why it is read-only).
 */
function formatControls(ctx: RibbonContext, target: FormatTarget, state: FormatState, reason: string | undefined): RibbonControl[] {
  const c = state.controls
  if (reason !== undefined) return [field('format', 'Format', state.formatString ?? 'General', { width: 140, title: reason })]
  const apply = (change: FormatChange) => ctx.act.applyFormat(target, change)
  const spec = (s: ReturnType<typeof setCurrency>) => apply(s ? { spec: s } : null)
  const dynamic = state.owner.kind === 'measure' && state.owner.dynamic
  const why = (applies: boolean, what: string) => (dynamic ? DYNAMIC_REASON : applies ? undefined : `${what} applies to number formats (the format is ${KIND_LABELS[c.kind]})`)
  const numbers = state.owner.kind === 'measure' || ['int64', 'double', 'decimal'].includes(state.owner.dataType)
  const currencyReason = dynamic ? DYNAMIC_REASON : numbers ? undefined : 'Currency formats apply to number columns'
  const current = c.kind === 'currency' ? (c.currency ?? 'en-US') : null
  const currency = small('format-currency', 'Currency', 'currency', {
    enabled: currencyReason === undefined,
    title: currencyReason ?? 'Currency format: choose the currency',
    menu: currencyOptions(ctx.formatCatalog, current).map((o): MenuItem => ({ label: o.label, checked: o.value === current, onclick: () => spec(setCurrency(c, o.value)) })),
  })
  const percentReason = why(percentApplies(c), 'Percentage')
  const percent = small('format-percent', 'Percentage', 'percent', { enabled: percentReason === undefined, pressed: c.kind === 'percentage', title: percentReason ?? 'Percentage format (again: a decimal number)', onclick: () => spec(togglePercent(c)) })
  const thousandsReason = why(thousandsApplies(c), 'The thousands separator')
  const thousands = small('format-thousands', 'Thousands separator', 'thousands', { enabled: thousandsReason === undefined, pressed: c.thousands, title: thousandsReason ?? 'Thousands separator on or off', onclick: () => spec(setThousands(c, !c.thousands)) })
  const decimalsReason = why(decimalsApply(c), 'Decimal places')
  const more = small('format-decimals-up', 'Increase decimals', 'decimalsUp', { enabled: decimalsReason === undefined, title: decimalsReason ?? `One more decimal place (up to ${MAX_DECIMALS})`, onclick: () => spec(stepDecimals(c, 1)) })
  const fewer = small('format-decimals-down', 'Decrease decimals', 'decimalsDown', { enabled: decimalsReason === undefined, title: decimalsReason ?? 'One decimal place fewer', onclick: () => spec(stepDecimals(c, -1)) })
  const shown = decimalsValue(c) || 'Auto'
  const places =
    decimalsReason === undefined
      ? field('decimal-places', 'Decimal places', shown, { width: 50, title: `Decimal places (0 to ${MAX_DECIMALS}): Enter applies`, oncommit: (v) => apply(formatChange(state, 'decimals', v, ctx.formatCatalog)) })
      : field('decimal-places', 'Decimal places', dynamic ? '' : shown, { width: 50, title: decimalsReason })
  return [
    field('format', 'Format', formatValue(state.owner, c), { width: 140, title: 'Format: Desktop\'s presets (a custom format string: Properties pane)', options: formatOptions(state.owner, c), onchange: (v) => apply(formatChange(state, 'kind', v, ctx.formatCatalog)) }),
    row('format-number', currency, percent, thousands, more, fewer),
    places,
  ]
}

function measureTools(ctx: RibbonContext, m: MeasureDto, t: TableDto): RibbonTab {
  const state: FormatState = { owner: { kind: 'measure', dynamic: m.formatStringDefinition != null }, controls: m.format, formatString: m.formatString }
  const reason = !ctx.hasBackend || !ctx.localModel ? READ_ONLY : undefined
  return {
    id: 'measure-tools',
    label: 'Measure tools',
    contextual: true,
    groups: [
      group('structure', 'Structure', field('name', 'Name', m.name, { icon: 'tag', width: 170 }), homeTable(ctx, m, t)),
      group('formatting', 'Formatting', ...formatControls(ctx, { kind: 'measure', measure: m }, state, reason), field('display-folder', 'Display folder', m.displayFolder ?? '', { width: 150 })),
      group('calculations', 'Calculations', newMeasure(ctx, t), off('quick-measure', 'Quick measure', 'quickMeasure')),
      group(
        'dashcraft-kpi',
        'DashCraft',
        button('kpi', 'KPI', 'kpi', {
          enabled: reason === undefined,
          pressed: m.hasKpi,
          title: reason ?? `${m.hasKpi ? 'Edit' : 'Add'} the KPI of ${m.name}: a target, a status with thresholds and graphic, a trend (Desktop has no KPI editor)`,
          onclick: () => ctx.act.openKpi(m),
        }),
      ),
      group(
        'ai',
        'AI',
        button('ai-explain', 'Explain with AI', 'ai', {
          enabled: ctx.ai.ready && ctx.localModel,
          title: ctx.ai.ready ? (ctx.localModel ? `Explain ${m.name} with AI` : 'Needs a document with a local model') : (ctx.ai.reason ?? undefined),
          onclick: () => ctx.act.explainMeasure(m, t),
        }),
      ),
    ],
  }
}

const READ_ONLY = 'This document cannot be edited: it has no local model.'

/** The grid column of the Table view, or the Data pane's column, for Column tools. */
interface ColumnInfo {
  name: string
  dataType: string
  formatString: string | null
  derived?: boolean
}

/**
 * Column tools: Name, Data type, Format, Summarization, Data category and Sort by column edit
 * `model` (the model column; `null` for a session-only derived column, read-only) as one undo
 * step each; Data groups opens the Groups dialog.
 */
function columnTools(ctx: RibbonContext, c: ColumnInfo, model: ColumnDto | null, table: TableDto | null): RibbonTab {
  const editable = ctx.canEdit && model !== null && model.kind !== 'rowNumber'
  const reason = model === null ? (dataTypeBlocker({ kind: 'derived' }) ?? undefined) : !ctx.canEdit ? READ_ONLY : undefined
  const edit = (f: ColumnToolsField) => (value: string) => {
    if (model) ctx.act.editColumn(model, f, value)
  }
  const typeBlocker = model ? dataTypeBlocker(model) : dataTypeBlocker({ kind: 'derived' })
  const name =
    editable && model
      ? field('name', 'Name', model.name, { icon: 'tag', width: 160, title: 'Name: Enter applies a new name (DAX and report fields follow), Esc restores it', oncommit: (v) => ctx.act.rename(model.id, model.name, v) })
      : field('name', 'Name', c.name, { icon: 'tag', width: 160, title: reason })
  const dataType =
    editable && model && typeBlocker === null
      ? field('data-type', 'Data type', model.dataType, {
          width: 160,
          title: model.kind === 'data' ? "Data type: the loaded values are converted; a value that does not convert refuses the change" : 'Data type: the column is computed again',
          options: withCurrent(DATA_TYPES, model.dataType),
          onchange: edit('dataType'),
        })
      : field('data-type', 'Data type', dataTypeLabel(c.dataType), { width: 160, title: typeBlocker ?? reason })
  const format =
    editable && model
      ? formatControls(ctx, { kind: 'column', column: model }, { owner: { kind: 'column', dataType: model.dataType }, controls: model.format, formatString: model.formatString }, undefined)
      : [field('format', 'Format', c.formatString ?? 'General', { width: 140, title: reason })]
  const summarizeBy = summarizeByValue(model?.summarizeBy)
  const summarization =
    editable && model
      ? field('summarization', 'Summarization', summarizeBy, { width: 120, options: withCurrent(SUMMARIZE_BY, summarizeBy), onchange: edit('summarizeBy') })
      : field('summarization', 'Summarization', model?.summarizeBy ?? 'Default', { width: 120, title: reason })
  const category = dataCategoryValue(model?.dataCategory)
  const dataCategory =
    editable && model
      ? field('data-category', 'Data category', category, { width: 120, options: withCurrent(DATA_CATEGORIES, category), onchange: edit('dataCategory') })
      : field('data-category', 'Data category', model?.dataCategory ?? 'Uncategorized', { width: 120, title: reason })
  const sortBy =
    editable && model && table
      ? button('sort-by-column', 'Sort by column', 'sortByColumn', {
          enabled: true,
          title: model.sortByColumn ? `Sorted by ${model.sortByColumn}: choose the column whose values order this one` : 'Choose the column whose values order this one',
          menu: sortByChoices(table, model).map((o): MenuItem => ({ label: o.label, checked: o.checked, onclick: () => edit('sortByColumn')(o.value) })),
        })
      : button('sort-by-column', 'Sort by column', 'sortByColumn', { title: reason ?? 'Not available for this column' })
  const groups: RibbonGroup[] = [
    group('structure', 'Structure', name, dataType),
    group('formatting', 'Formatting', ...format),
    group('properties', 'Properties', summarization, dataCategory),
    group('sort', 'Sort', sortBy),
    group('groups', 'Groups', dataGroups(ctx, model && table ? { table, column: model } : null)),
    group('relationships', 'Relationships', manageRelationships(ctx)),
    group('calculations', 'Calculations', newColumn(ctx)),
  ]
  if (ctx.view === 'table') {
    const text = c.dataType === 'string' && !c.derived
    groups.push(
      group(
        'dashcraft-analyze',
        'DashCraft',
        button('column-stats', 'Column statistics', 'stats', { enabled: true, title: 'Rows, blanks, distinct values, min and max of this column', onclick: () => ctx.act.columnStats(c.name) }),
        button('parse-people', 'Parse people field', 'people', {
          enabled: text && ctx.hasBackend,
          title: text ? 'Add a session-only "(parsed)" column with the people as First Last; …' : 'Needs a text column',
          onclick: () => ctx.act.parsePeople(c.name),
        }),
      ),
    )
  }
  return { id: 'column-tools', label: 'Column tools', contextual: true, groups }
}

function tableTools(ctx: RibbonContext, t: TableDto): RibbonTab {
  const groups: RibbonGroup[] = [
    group(
      'structure',
      'Structure',
      ctx.canEdit && t.kind !== 'remote'
        ? field('name', 'Name', t.name, { icon: 'tag', width: 170, title: 'Name: Enter applies a new name (DAX, M and report fields follow), Esc restores it', oncommit: (v) => ctx.act.rename(t.id, t.name, v) })
        : field('name', 'Name', t.name, { icon: 'tag', width: 170, title: ctx.canEdit ? 'A remote table cannot be renamed offline' : READ_ONLY }),
    ),
    group('calendars', 'Calendars', markDateTable(ctx, t)),
    group('relationships', 'Relationships', manageRelationships(ctx)),
    group('calculations', 'Calculations', newMeasure(ctx, t), off('quick-measure', 'Quick measure', 'quickMeasure'), newColumn(ctx, t), newTable(ctx)),
  ]
  const fp = ctx.fieldParameter
  if (fp && fp.tableId === t.id) {
    groups.push(
      group(
        'field-parameter',
        'Field parameter',
        button('edit-field-parameter', 'Edit fields', 'newParameter', {
          enabled: ctx.canEdit,
          title: ctx.canEdit ? `Change the fields, order and display names of '${fp.name}'` : READ_ONLY,
          onclick: () => ctx.act.editFieldParameter(fp.tableId),
        }),
      ),
    )
  }
  if (ctx.view === 'table') {
    const remote = t.kind === 'remote'
    groups.push(
      group(
        'dashcraft-data',
        'DashCraft',
        button('refresh-table', 'Refresh table', 'refresh', {
          enabled: !remote && ctx.canRefresh && !ctx.refreshing,
          title: 'Refresh this table and what depends on it (offline)',
          onclick: () => ctx.act.refreshTable(t.name),
        }),
        button('load-csv', 'Load CSV…', 'csv', {
          enabled: ctx.tableCanLoadCsv && ctx.hasBackend && !ctx.refreshing,
          title: ctx.tableCanLoadCsv ? "Replace this table's data with a local CSV" : 'Calculated tables cannot load a CSV',
          onclick: () => ctx.act.loadCsv(t.name),
        }),
        stack(
          'table-mode',
          small('mode-rows', 'Rows', 'data', { enabled: true, pressed: ctx.tableMode === 'grid', title: 'Show the rows (data grid)', onclick: () => ctx.act.setTableMode('grid') }),
          small('mode-schema', 'Schema', 'column', { enabled: true, pressed: ctx.tableMode === 'schema', title: 'Show the columns: type, kind, source, format', onclick: () => ctx.act.setTableMode('schema') }),
        ),
      ),
    )
  }
  return { id: 'table-tools', label: 'Table tools', contextual: true, groups }
}

/** The ribbon tabs for the current view and selection (File is rendered by the ribbon). */
export function buildRibbon(ctx: RibbonContext): RibbonTab[] {
  const tabs: RibbonTab[] = [homeTab(ctx)]
  if (ctx.view === 'report') tabs.push(insertTab(), modelingTab(ctx), designTab(ctx), viewTab(ctx), optimizeTab())
  tabs.push(helpTab(ctx))
  const sel = ctx.selection
  if (ctx.view === 'report' && sel) {
    if (sel.kind === 'measure') tabs.push(measureTools(ctx, sel.measure, sel.table))
    else if (sel.kind === 'column') tabs.push(columnTools(ctx, sel.column, sel.column, sel.table))
    else tabs.push(tableTools(ctx, sel.table))
  }
  if (ctx.view === 'table' && ctx.table) {
    tabs.push(tableTools(ctx, ctx.table))
    if (ctx.column) {
      const model = ctx.column.derived ? null : (ctx.table.columns.find((c) => c.name === ctx.column?.name) ?? null)
      tabs.push(columnTools(ctx, ctx.column, model, ctx.table))
    }
  }
  return tabs
}
