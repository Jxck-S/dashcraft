/* eslint-disable */
// Generated from the app's command registry (pbi-ops + pbi-ai, `pbi_ai::catalog()`) by
// `npm run gen:ops` (crates/pbi-ai/tests/registry.rs, `ops_typescript_is_up_to_date`).
// Do not edit: change the Rust command types and regenerate. See docs/COMMANDS.md and
// docs/AI.md.

/** Any JSON value (`serde_json::Value`). */
export type JsonValue = null | boolean | number | string | JsonValue[] | { [key: string]: JsonValue }

export interface AddPageParams {
  docId: string
  report?: string | null
  displayName?: string | null
  name?: string | null
  index?: number | null
  width?: number | null
  height?: number | null
}

export interface AddVisualFieldParams {
  docId: string
  report?: string | null
  page?: string | null
  visual: string
  /** Well role (`Category`, `Series`, `Y`, `Values`, `Rows`, `Columns`, …). */
  role: string
  /** Field reference: `Table[Column]`, `[Measure]`, `Table[Measure]`, or `Table.Column`. */
  field: string
  index?: number | null
}

export interface AddVisualParams {
  docId: string
  report?: string | null
  page?: string | null
  /** PBIR visual type (e.g. `clusteredColumnChart`, `card`, `tableEx`). */
  visualType: string
  x?: number | null
  y?: number | null
  width?: number | null
  height?: number | null
  /** Optional explicit folder ID; defaults to a fresh 20-hex identifier. */
  name?: string | null
}

export interface AiPreviewOut {
  capability: Capability
  /** What the request contains. */
  exposure: DataExposure
  /** The exposure class for people. */
  exposureDescription: string
  /** AI is enabled. */
  enabled: boolean
  /** The provider it would go to (`null` when none is configured). */
  provider?: ProviderStatus | null
  consent?: ConsentCheck | null
  /** Prompt templates used. */
  promptVersion: string
  /** Characters of the prompt messages. */
  inputChars: number
  maxInputChars: number
  /** The exact HTTP request (key redacted); `null` without a provider. */
  request?: HttpPreview | null
  /**
   * The prompt messages, when there is no provider (otherwise they are in
   * `request.body`).
   */
  messages?: ChatMessage[] | null
  /** It would be sent now. */
  wouldSend: boolean
  /** Why it would not be sent. */
  blockers: string[]
}

export interface AiPreviewParams {
  /** `dax.explain` or `dax.generate` (the others are not implemented). */
  capability: Capability
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** `dax.explain`: the measure (`Name`, `[Name]` or `Table[Name]`). */
  measure?: string | null
  /** `dax.explain`: the measure's table; `dax.generate`: the target table. */
  table?: string | null
  /** `dax.generate`: what the measure should compute. */
  prompt?: string | null
  /** Provider id (default: the default provider). */
  provider?: string | null
  /** `dax.generate`: include this many sample rows of `table`. */
  sampleRows?: number | null
}

/** The AI settings file (`ai.json`). */
export interface AiSettings {
  /** Format version (1). */
  version: number
  /** Master switch (default `false`): nothing is sent while off. */
  enabled: boolean
  /** Provider used when a command names none (default: the first). */
  defaultProvider?: string | null
  providers: ProviderSettings[]
  /** Per-capability limits, keyed by capability id. */
  limits?: { [key: string]: CapabilityLimits }
  /**
   * Most sample rows a request may include (default 0: none; at most
   * 100). Sample rows also need a `sample` consent.
   */
  sampleRows: number
  /** Recorded consents (changed only through `ai.consent.*`). */
  consents: Consent[]
}

export interface AiStatusOut {
  /** AI features are on. Off by default; nothing is sent while off. */
  enabled: boolean
  /** The settings file (`null` if no location could be determined). */
  settingsPath?: string | null
  /** The settings file could not be read (AI then stays off). */
  settingsError?: string | null
  providers: ProviderStatus[]
  /** Recorded consents. */
  consents: Consent[]
  /** The capability contract and what is implemented. */
  capabilities: CapabilityInfo[]
  /** Most sample rows a request may include (0 = none). */
  sampleRows: number
  /** Effective limits per capability. */
  limits: { [key: string]: EffectiveLimits }
  /**
   * The settings as stored (defaults when the file is missing or unreadable). Never holds
   * keys. A settings page edits these and sends them back with `ai.settings.set`.
   */
  settings: AiSettings
}

/** Counts of the analysis. */
export interface AnalyzeSummaryOut {
  /** Rules run (after the filters). */
  rules: number
  /** Rules evaluated on every object in their scope. */
  evaluated: number
  /** Rules evaluated on some objects only (see `reason`). */
  partial: number
  /** Rules not evaluated: an unsupported construct, property or scope (see `reason`). */
  unsupported: number
  /** Rules not run: the model's compatibility level is below the rule's. */
  skipped: number
  /** Findings, including those left out by `maxFindings`. */
  findings: number
  errors: number
  warnings: number
  infos: number
}

export interface ApiKeyClearParams {
  /** Provider id. */
  provider: string
}

export interface ApiKeyOut {
  provider: string
  /** A key was stored (`set`) or removed (`clear`). */
  changed: boolean
  /** `keychain` (or the host's store). */
  store: string
  /** Keychain service and account. */
  service: string
  account: string
}

export interface ApiKeySetParams {
  /** Provider id. */
  provider: string
  /** The API key. Only accepted from the desktop app. */
  key: string
}

export interface ApplyEditsParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * Edits applied atomically and undone as one history step. Names are
   * resolved against the document before the first edit.
   */
  edits: EditOperation[]
  /**
   * The history step's label (`doc.history` `undoLabel` and `redoLabel`,
   * at most 200 characters); default `Apply document edits`.
   */
  label?: string | null
}

/** A column with its table. */
export interface AutoDateColumnOut {
  table: string
  column: string
}

export interface AutoDateTimeGetParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
}

/** Result of `model.autoDateTime.get`. */
export interface AutoDateTimeOut {
  /**
   * The option for this file: the model annotation
   * `__PBI_TimeIntelligenceEnabled`, else whether local date tables exist.
   */
  enabled: boolean
  /** The annotation's value (absent when the model has none). */
  annotation?: boolean | null
  /** The `DateTableTemplate_<guid>` table, if any. */
  template?: string | null
  /** The date columns with a local date table. */
  localDateTables: LocalDateTableOut[]
  /**
   * Date columns turning the option on would give a local date table
   * (Desktop's rules: import tables not marked as date table, date or
   * date/time columns not on the many side of a relationship).
   */
  eligibleColumns: AutoDateColumnOut[]
}

/** Result of `model.autoDateTime.set`. */
export interface AutoDateTimeSetOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /** The local date tables the edit computed, in order (absent when none). */
  recalculated?: RecalculatedOut[]
  enabled: boolean
  /** The tables created (the template first; absent when none). */
  createdTables?: string[]
  /** The tables removed (absent when none). */
  removedTables?: string[]
  /** The columns given or stripped of a variation (absent when none). */
  columns?: AutoDateColumnOut[]
}

export interface AutoDateTimeSetParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * On: a local date table, relationship and variation for every
   * eligible date column without one. Off: removes them all.
   */
  enabled: boolean
  /**
   * GUIDs for the new tables, partitions, relationships and lineage
   * tags, used in order (`8-4-4-4-12` hex digits); when absent or used
   * up, the session generates them.
   */
  identifiers?: string[]
}

/** One step of a batch. */
export interface BatchStep {
  /** Command id. */
  id: string
  /**
   * Parameters; strings may reference earlier results as
   * `${name.field}`.
   */
  params?: JsonValue
  /** Name this step's result for later steps. */
  as?: string | null
}

/** Result of one step. */
export interface BatchStepResult {
  /** 0-based position in the batch. */
  index: number
  id: string
  as?: string | null
  /**
   * The command succeeded (its result may still report data problems,
   * e.g. `"ok": false`).
   */
  ok: boolean
  result?: JsonValue
  error?: OpError | null
}

/** The unit of a bin size. */
export type BinUnitParam = 'year' | 'month' | 'day' | 'hour' | 'minute' | 'second' | 'number'

/** A bookmark of a report. */
export interface BookmarkOut {
  /** Internal name (bookmark buttons and `canvas.applyBookmark` use it). */
  name: string
  displayName: string
  /** Display name of its group, if any. */
  group?: string | null
  /** Internal name of the page it shows (none: it keeps the current page). */
  page?: string | null
  pageDisplayName?: string | null
  /** It applies the selections and filters ("Data"). */
  data: boolean
  /** It applies visibility, sort and drill state ("Display"). */
  display: boolean
  /** Visuals it applies to ("Selected visuals"); empty: all visuals. */
  targetVisuals: string[]
}

/** One bound projection returned by visual authoring commands. */
export interface BoundFieldOut {
  role: string
  label: string
  table?: string | null
  field?: string | null
  isMeasure: boolean
}

/** One rule violation. */
export interface BpaFindingOut {
  /** The rule id, e.g. `AVOID_FLOATING_POINT_DATA_TYPES`. */
  ruleId: string
  ruleName: string
  category: string
  /** `error`, `warning` or `info`. */
  severity: string
  /** The rule's severity as in the rule file (1-5). */
  severityLevel: number
  /** The rule's description (what is wrong and how to fix it). */
  description: string
  /** The object's kind (`Measure`, `Data Column`, `Relationship`, …). */
  objectType: string
  /** The object, in DAX syntax where there is one (`'Sales'[Amount]`, `[Total]`). */
  object: string
  /** The object's own name. */
  name: string
  /** The table the object belongs to. */
  table?: string | null
}

/** Schema summary of a PBIP local data cache (`.pbi/cache.abf`). */
export interface CacheAbfOut {
  /** Path relative to the opened folder. */
  path: string
  size: number
  /** Visible tables in the cache. */
  tableCount: number
  tables: string[]
  /** `true`/`false` when compared with the model definition. */
  matchesDefinition?: boolean | null
  /** `sqlite` or `xml`. */
  metadataFormat?: string | null
  compatibilityLevel?: number | null
}

/** The PBIP local data cache. */
export interface CacheOut {
  /** Entry in the opened folder, e.g. `X.SemanticModel/.pbi/cache.abf`. */
  entry: string
  size: number
  /** Last modification (Power BI Desktop's last refresh), RFC 3339. */
  modified?: string | null
}

/** Result of a calculation group or item edit. */
export interface CalcGroupEditOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The calculated tables and columns the edit recomputed over the
   * loaded data, in order (absent when none).
   */
  recalculated?: RecalculatedOut[]
  /**
   * Problems that did not stop the edit (DAX that does not parse: the
   * item returns an error until it is fixed); absent when none.
   */
  warnings?: string[]
  /** The group after the edit. */
  group: CalcGroupOut
}

/**
 * A calculation group: its table, column, precedence, items and selection
 * expressions.
 */
export interface CalcGroupOut {
  tableId: number
  /** The table's name. */
  name: string
  /** The table's description. */
  description?: string | null
  /** The column holding the items' names. */
  column?: string | null
  /**
   * Higher applies first (outermost) when several groups apply to a
   * measure; unique in the model.
   */
  precedence: number
  /**
   * The items in ordinal order (the group's column sort order; items
   * without an ordinal last).
   */
  items: CalcItemOut[]
  /** Applied when several items, or none that exists, are selected. */
  multipleOrEmptySelectionExpression?: SelectionExpressionParam | null
  /** Applied when the group's column is not filtered. */
  noSelectionExpression?: SelectionExpressionParam | null
  /**
   * The model's "discourage implicit measures" option (on with a
   * calculation group).
   */
  discourageImplicitMeasures: boolean
}

export interface CalcGroupTargetParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The table's id (instead of `table`). */
  tableId?: number | null
  /** The calculation group's table name. */
  table?: string | null
}

/** A calculation item. */
export interface CalcItemOut {
  name: string
  expression: string
  /** Its position in the group's column sort order (absent when unset). */
  ordinal?: number | null
  description?: string | null
  formatStringDefinition?: string | null
}

/** A calculation item to create. */
export interface CalcItemParam {
  /** The item's name: a value of the group's column, unique in the group. */
  name: string
  /** The DAX expression; `SELECTEDMEASURE()` is the measure it applies to. */
  expression: string
  description?: string | null
  /**
   * A DAX expression returning the format string of the item's results
   * (dynamic format string).
   */
  formatStringDefinition?: string | null
}

export interface CalcItemTargetParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The table's id (instead of `table`). */
  tableId?: number | null
  /** The calculation group's table name. */
  table?: string | null
  /** The item's name. */
  item: string
}

/** What was called (part of every capability result). */
export interface CallInfo {
  capability: Capability
  /** Provider id. */
  provider: string
  kind: ProviderKind
  /** The model that answered (as reported, else as configured). */
  model?: string | null
  /** `host[:port]` the request went to. */
  endpointHost: string
  /** The endpoint is this machine. */
  local: boolean
  /** What the request contained. */
  exposure: DataExposure
  /** Prompt templates used (`system@1+dax.explain@1`). */
  promptVersion: string
  durationMs: number
  usage: Usage
  finishReason?: string | null
}

/** What a click on an action button asks the caller to do. */
export type CanvasAction = {
  kind: 'back'
} | {
  kind: 'navigate'
  page: string
  displayName: string
} | {
  kind: 'webUrl'
  url: string
} | {
  kind: 'bookmark'
  name: string
  displayName: string
  page?: string | null
  pageDisplayName?: string | null
  /** Parts of the bookmark DashCraft does not apply yet. */
  notApplied?: string[]
} | {
  kind: 'drillthrough'
  page: string
  displayName: string
  report?: string | null
  /** Parts of the source's filter context not kept. */
  notApplied?: string[]
} | {
  kind: 'notAvailable'
  message: string
}

export interface CanvasApplySlicersParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /**
   * The slicer whose pending selection to apply (its Apply button);
   * absent: every slicer of the page ("Apply all slicers").
   */
  visual?: string | null
}

/** Result of `canvas.applyBookmark`. */
export interface CanvasBookmarkOut {
  /** Internal name of the bookmark. */
  bookmark: string
  displayName: string
  /** The bookmark shows another page than `page` (`rendered.page`). */
  navigated: boolean
  /**
   * Pages whose slicer or cross-filter state the bookmark changed
   * (internal names).
   */
  changedPages: string[]
  /**
   * Parts of the bookmark DashCraft does not apply yet (Top N filter
   * changes, focus mode, matrix expansion, cross-highlights,
   * formatting, …).
   */
  notApplied: string[]
  /** The page the bookmark shows (else `page`), rendered. */
  rendered: CanvasPageOut
}

export interface CanvasBookmarkParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /**
   * Bookmark: internal name, else display name (case-insensitive); see
   * `report.bookmarks`.
   */
  bookmark: string
  /**
   * The page shown now, rendered when the bookmark does not change the
   * page (internal name, display name, 1-based index or a unique part).
   * Default: the active page.
   */
  page?: string | null
}

/** Result of a state change. */
export interface CanvasChangeOut {
  /** The interaction or view state changed. */
  changed: boolean
  /**
   * The re-rendered page (also when unchanged, unless
   * `renderUnchanged` is `false`).
   */
  page: CanvasPageOut | null
  /** What a clicked button asks the caller to do. */
  action?: CanvasAction | null
}

export interface CanvasClearParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /**
   * A slicer (clears its selection) or the cross-filter source; absent:
   * clears the cross-filter and closes the dropdowns.
   */
  visual?: string | null
}

export interface CanvasClickParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /**
   * A hit id from the last render (`hitRegions[].id`); `null` clicks the
   * empty canvas (clears the cross-filter, closes dropdowns).
   */
  hitId?: string | null
  /** Ctrl (⌘) held: add to / remove from the selection. */
  ctrl?: boolean
  shift?: boolean
  /** Return the page even when nothing changed (default `true`). */
  renderUnchanged?: boolean
}

export interface CanvasClosePopupsParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /** Return the page even when nothing changed (default `true`). */
  renderUnchanged?: boolean
}

export interface CanvasDrillParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report (default: the first). */
  report?: string | null
  /** Page (default: the active page). */
  page?: string | null
  /** Visual: internal name or title (default: the visual of `hitId`). */
  visual?: string | null
  action: DrillActionParam
  /** A data point hit id from the last render (required for `down`). */
  hitId?: string | null
}

/** Result of `canvas.drillthrough`. */
export interface CanvasDrillthroughOut {
  /** Internal name of the drillthrough page. */
  page: string
  displayName: string
  /** The report of the drillthrough page, when it is another report. */
  report?: string | null
  /** Parts of the source's filter context not kept (Top N filters, …). */
  notApplied: string[]
  /** The drillthrough page, filtered and rendered. */
  rendered: CanvasPageOut
}

export interface CanvasDrillthroughParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** The source page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /**
   * A data point hit id from the last render of the source page.
   * Default: the page's selected data points.
   */
  hitId?: string | null
  /** The drillthrough page (see `canvas.drillthroughTargets`). */
  target: string
  /**
   * The report of the drillthrough page, for a cross-report
   * drillthrough (`report` of the target). Default: the source's report.
   */
  targetReport?: string | null
}

export interface CanvasFocusParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /** The visual to show in focus mode; absent: back to the report. */
  visual?: string | null
  /**
   * Also show the visual's data as a table below it ("Show as a
   * table").
   */
  showAsTable?: boolean
}

export interface CanvasHitParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /** A hit id from the last render. */
  hitId: string
}

/** Interactive geometry of a slicer, table, matrix or card that scrolls. */
export interface CanvasInteractionOut {
  visual: string
  /** `slicer`, `table`, `matrix` or `card`. */
  kind: string
  scroll: ScrollOut | null
  /** Slicers: `dropdown`, `list`, `tile`, `range` or `relative`. */
  slicerMode: string | null
  /** Slicer header band. */
  header: RectOut | null
  /** Collapsed dropdown box, or the button of a relative date picker. */
  dropdown: RectOut | null
  /** The open popup (in the overlay), `null` when closed. */
  popup: RectOut | null
  /** Search box, when the slicer has one. */
  search: RectOut | null
  dropdownOpen: boolean
  searchText: string
  /** The slicer shows a selection (not "All"; pending or applied). */
  hasSelection: boolean
  /**
   * The slicer has a selection that is not applied yet
   * (`canvas.applySlicers` applies it).
   */
  pending: boolean
  /**
   * The report adds an Apply button to each slicer (query reduction):
   * selections stay pending until applied.
   */
  applyButton: boolean
  /** Range slicers: value boxes, slider and bounds. */
  range?: RangeOut | null
  /** Relative date / time slicers: controls and setting. */
  relative?: RelativeOut | null
}

/** A rendered page of the interactive canvas. */
export interface CanvasPageOut {
  docId: string
  /** Report name. */
  report: string
  /** Page internal name. */
  page: string
  pageDisplayName: string
  /** Render number of this page (increasing): drop older responses. */
  generation: number
  /**
   * The semantic document revision the report, the page and its data
   * were read at (one revision, even while edits commit).
   */
  documentRevision: number
  /**
   * The page as a standalone SVG document (deterministic; `data-hit`
   * attributes on interactive groups).
   */
  svg: string
  /**
   * Open slicer dropdown popups, drawn above the page; `null` when none
   * is open.
   */
  overlaySvg: string | null
  width: number
  height: number
  /** Hit regions in paint order (hit-test from the end). */
  hitRegions: HitRegionOut[]
  /** Hit regions of the overlay (above every page region). */
  overlayHitRegions: HitRegionOut[]
  /** Every visual of the page (hidden ones included), in page order. */
  visuals: CanvasVisualOut[]
  interactions: CanvasInteractionOut[]
  /** Slicer selections and the cross-filter. */
  selections: SelectionOut[]
  /**
   * Report + page filters + selections as a filter spec (what cards are
   * evaluated in, ignoring per-visual interactions).
   */
  effectiveFilters: FilterSpecOut
  /** The state equals the report's saved state. */
  isDefault: boolean
  /** Unreadable saved slicer selections. */
  warnings: string[]
  /** Query + render wall time. */
  durationMs: number
  /** The visual in focus mode (`canvas.focus`). */
  focus?: FocusOut | null
  /** The spotlighted visual (`canvas.setSpotlight`, bookmarks). */
  spotlight?: string | null
}

/** The page of a canvas command. */
export interface CanvasPageParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report (default: the first). */
  report?: string | null
  /** Page (default: the active page). */
  page?: string | null
}

export interface CanvasRenderParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /** Fit the page into this viewport (kept for later renders). */
  viewport?: ViewportParam | null
}

export interface CanvasScrollParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /** The table, matrix or slicer to scroll. */
  visual: string
  /** Horizontal delta in page units. */
  dx?: number
  /** Vertical delta in page units (positive scrolls down). */
  dy?: number
  /** Return the page even when nothing changed (default `true`). */
  renderUnchanged?: boolean
}

export interface CanvasSearchParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /** The slicer. */
  visual: string
  /** Search text (at most 256 characters; empty clears it). */
  text: string
}

export interface CanvasSetRangeParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /** The slicer's visual name… */
  visual?: string | null
  /** …or its field (display name, column, `Table[Column]`). */
  field?: string | null
  /**
   * Lower bound (inclusive): a number, or for dates `YYYY-MM-DD` or an
   * OADate day number. Absent: open.
   */
  low?: RangeBound | null
  /**
   * Upper bound (inclusive; a date includes the whole day). Absent:
   * open. Both absent clear the slicer.
   */
  high?: RangeBound | null
}

export interface CanvasSetRelativeDateParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /** The slicer's visual name… */
  visual?: string | null
  /** …or its field (display name, column, `Table[Column]`). */
  field?: string | null
  /** `last`, `next` or `this`; absent clears the slicer. */
  anchor?: RelativeAnchorArg | null
  /** Number of periods (not for `this`). Default 1. */
  duration?: number
  /**
   * `minutes`, `hours`, `days`, `weeks`, `calendarWeeks`, `months`,
   * `calendarMonths`, `years` or `calendarYears`. Default `days`.
   */
  period?: RelativePeriodArg
  /**
   * Count today as one of the days (non-calendar date periods). Default
   * `true`.
   */
  includeToday?: boolean
}

export interface CanvasSetSlicerParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /** The slicer's visual name… */
  visual?: string | null
  /** …or its field (display name, column, `Table[Column]`). */
  field?: string | null
  /**
   * Values to select (`null` = BLANK); empty without `invert` selects
   * all.
   */
  values?: JsonValue[]
  /** Select everything except `values`. */
  invert?: boolean
}

export interface CanvasSortVisualParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /** The visual's name. */
  visual: string
  /**
   * Field to sort by: `queryRef`, display name or `Table[Column]`;
   * absent: `direction` applies to the current sort, or (without
   * `direction`) the saved sort returns.
   */
  field?: string | null
  /** Default: descending for values, ascending for categories. */
  direction?: SortOrder | null
}

export interface CanvasStateOut {
  /** Slicer selections and selected data points (`InteractionState`). */
  interaction: JsonValue
  /** Scroll, expansion and dropdown state per visual (`PageViewState`). */
  view: JsonValue
  /** The interaction state equals the report's saved state. */
  isDefault: boolean
}

/** Result of `canvas.tooltipPage`. */
export interface CanvasTooltipPageOut {
  /**
   * The rendered report-page tooltip; absent when the visual shows none
   * for this hit.
   */
  tooltip?: TooltipPageOut | null
}

/** One visual of a rendered page. */
export interface CanvasVisualOut {
  /** Internal name, the `visual` part of hit ids. */
  name: string
  visualType: string
  /** Title text, else the automatic title, else the visual type. */
  title: string | null
  /** Container rectangle (`null` for hidden visuals). */
  rect: RectOut | null
  hidden: boolean
  /** Query error (`⚠ field: message`). */
  error: string | null
  /** Hover text: the error with its DAX, or a button's tooltip. */
  tooltip: string | null
  /** Filters and interactions not applied (or only approximately). */
  warnings: string[]
  /** The data was cut at the query limits. */
  truncated: boolean
  /** A button whose click does something (`canvas.click` returns it). */
  hasAction: boolean
  /**
   * Drill levels and options (`canvas.drill`); absent when the visual
   * has fewer than two levels to drill on.
   */
  drill?: DrillOut | null
  /**
   * The fields the visual can be sorted by and its current sort
   * (`canvas.sortVisual`); absent for visuals that do not sort.
   */
  sort?: VisualSortOut | null
  /** The visual header's formatting (`visualHeader`); absent for groups. */
  header?: VisualHeaderOut | null
}

export interface CanvasVisualParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /** The visual's name; absent: ends the mode. */
  visual?: string | null
}

/** An AI capability. The id (`dax.explain`, …) is stable. */
export type Capability = 'dax.explain' | 'dax.generate' | 'm.generate' | 'report.lint' | 'chart.suggest'

/** Description of a capability (`ai.status`). */
export interface CapabilityInfo {
  id: Capability
  title: string
  /** Exposure class of a request without sample rows. */
  exposure: DataExposure
  /** The most a request may expose. */
  maxExposure: DataExposure
  /** Implemented in this version. */
  implemented: boolean
  /** The registry command that runs it, when implemented. */
  command?: string | null
}

/** Limits of one capability (unset fields take the defaults). */
export interface CapabilityLimits {
  /** Most tokens the model may answer (default 2000, at most 32768). */
  maxTokens?: number | null
  /** Sampling temperature, 0–2 (default 0.2). */
  temperature?: number | null
  /** Request timeout in seconds, 1–600 (default 120). */
  timeoutSecs?: number | null
  /** Largest prompt in characters (default 60000, at most 1000000). */
  maxInputChars?: number | null
}

/** One end of a relationship. */
export type CardinalityParam = 'one' | 'many'

/** What a command is about; groups the catalog. */
export type Category = 'meta' | 'workspace' | 'inspect' | 'lint' | 'data' | 'dax' | 'm' | 'tmdl' | 'render' | 'canvas' | 'export' | 'convert' | 'transform' | 'edit' | 'ai'

export interface ChangeVisualTypeParams {
  docId: string
  report?: string | null
  page?: string | null
  visual: string
  visualType: string
}

/** One chat message. */
export interface ChatMessage {
  role: Role
  content: string
}

/** Result of `model.column.create`. */
export interface ColumnCreateOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The calculated tables and columns the edit recomputed over the
   * loaded data, in order (absent when none); a failed one has no values
   * until an edit or a refresh computes it again.
   */
  recalculated?: RecalculatedOut[]
  columnId: number
  table: string
  name: string
  /** `string`, `int64`, `double`, `decimal`, `dateTime` or `boolean`. */
  dataType: string
  /**
   * Whether the data type was inferred from the values or the formula (no
   * `dataType` given).
   */
  dataTypeInferred: boolean
}

/** An applied column filter. */
export interface ColumnFilterOut {
  table: string
  column: string
  /** Values (`null` = BLANK). */
  values: JsonValue[]
  /** `NOT IN` instead of `IN`. */
  exclude: boolean
}

/** `table[column] IN values` (or `NOT IN` with `exclude`). Parameter form. */
export interface ColumnFilterParam {
  /** Table name (case-insensitive). */
  table: string
  /** Column name (case-insensitive). */
  column: string
  /**
   * Values: strings, numbers, booleans or `null` (BLANK); converted to
   * the column type (`"42"` matches an integer column, ISO text a date).
   */
  values: JsonValue[]
  /** Keep the rows whose value is *not* in `values`. */
  exclude?: boolean
}

export interface ColumnOut {
  name: string
  /** `string`, `int64`, `double`, `decimal`, `dateTime`, `boolean`, … */
  dataType: string
  /** `data`, `calculated`, `calculatedTableColumn` or `rowNumber`. */
  kind: string
  isHidden: boolean
  isKey: boolean
  description?: string | null
  sourceColumn?: string | null
  /** DAX of a calculated column (omitted with `--no-expressions`). */
  expression?: string | null
  formatString?: string | null
  summarizeBy?: string | null
  sortByColumn?: string | null
  displayFolder?: string | null
  dataCategory?: string | null
}

/** A column named by table and column (case-insensitive). */
export interface ColumnParam {
  table: string
  column: string
}

export interface ColumnParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Table name (case-insensitive). */
  table: string
  /** Column name (case-insensitive). */
  column: string
  /**
   * SQL boolean expression over the table's columns, as `data.page`
   * takes it: the statistics of the rows passing it (a filtered grid).
   */
  filter?: string | null
}

/** Object-level security of one column of a role's table permission. */
export interface ColumnPermissionOut {
  column: string
  /**
   * `none` (hidden from the role), `read` or `default`; omitted when
   * the entry sets none.
   */
  metadataPermission?: string | null
}

/** The object-level security of one column. */
export interface ColumnPermissionParam {
  /**
   * A column of the table (case-insensitive); with `default`, also a
   * column the role's permission names that the table no longer has,
   * which removes that entry.
   */
  column: string
  metadataPermission: ObjectPermissionParam
}

export interface ColumnRefOut {
  table: string
  column: string
}

/** A recomputed calculated column. */
export interface ColumnRefreshOut {
  name: string
  durationMs: number
  status: StatusOut
}

export interface ColumnStatsOut {
  /** Table name (model spelling). */
  table: string
  /** Column name (model spelling). */
  column: string
  dataType?: string | null
  /** Rows (passing the filter, if any). */
  rows: number
  /** Non-blank values. */
  count: number
  blanks: number
  /** Distinct non-blank values (text compared case-insensitively). */
  distinct: number
  /** Smallest non-blank value (`null` if none). */
  min: JsonValue
  max: JsonValue
  minFormatted: string
  maxFormatted: string
}

/** Result of `model.column.update`. */
export interface ColumnUpdateOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  columnId: number
  table: string
  name: string
  /**
   * The data type after the edit: `string`, `int64`, `double`,
   * `decimal`, `dateTime` or `boolean`.
   */
  dataType: string
  /**
   * Whether the data type was inferred from the values or the formula of
   * the new expression (no `dataType` given).
   */
  dataTypeInferred: boolean
  /**
   * The column (a data column whose loaded values were converted to its
   * new data type, or a recomputed calculated column) and what depends
   * on it, recomputed over the loaded data, in order (absent when none);
   * a failed one has no values until an edit or a refresh computes it
   * again.
   */
  recalculated?: RecalculatedOut[]
}

/**
 * Serializable description of a command (`commands.list`,
 * `commands.describe`, `dashcraft commands --json`).
 */
export interface CommandInfo {
  /** Stable dotted id (`doc.open`); the JSON-RPC method name. */
  id: string
  title: string
  /** One line: what it does and returns. */
  summary: string
  category: Category
  /**
   * Changes the in-memory state of an open document (ordered per
   * document).
   */
  mutatesDocument: boolean
  /** Reports progress and can take a while. */
  longRunning: boolean
  /** Offered to AI agents (MCP) by default. */
  agentSafe: boolean
  /** Writes files (checked by the path policy). */
  writesFiles: boolean
  /** Version that added it. */
  since: string
  examples: ExampleInfo[]
  /** JSON Schema of the parameters (with `schemas`). */
  paramsSchema?: JsonValue
  /** JSON Schema of the result (with `schemas`). */
  outputSchema?: JsonValue
}

export interface CommandsBatchOut {
  /** Every step ran and succeeded. */
  ok: boolean
  /** One entry per step that ran, in order. */
  results: BatchStepResult[]
}

export interface CommandsBatchParams {
  /** Steps, run in order on the same workspace. */
  steps: BatchStep[]
  /**
   * Stop at the first failing step (default `true`). Batches are not
   * atomic: earlier steps stay applied.
   */
  stopOnError?: boolean
}

export interface CommandsDescribeParams {
  /** Command id, e.g. `doc.open`. */
  id: string
}

export interface CommandsListOut {
  count: number
  commands: CommandInfo[]
}

export interface CommandsListParams {
  /** Include each command's parameter and result JSON Schemas. */
  schemas?: boolean
  /** Only this category. */
  category?: Category | null
  /** Only the commands offered to agents. */
  agentSafe?: boolean
}

/** A modeled feature and the lowest compatibility level it needs. */
export interface CompatibilityFeatureOut {
  id: string
  description: string
  minLevel: number
  /**
   * Whether the level comes from the TMDL ground truth (else from
   * Microsoft's documentation, not yet checked against Desktop).
   */
  verified: boolean
}

/** Parquet compression. */
export type CompressionParam = 'zstd' | 'snappy' | 'none'

export interface ConnectorMemberOut {
  name: string
  shared: boolean
  dataSourceKind?: string | null
  publish?: string | null
}

export interface ConnectorOut {
  files: string[]
  signed: boolean
  sources: ConnectorSourceOut[]
}

export interface ConnectorSourceOut {
  path: string
  section?: string | null
  members: ConnectorMemberOut[]
  error?: string | null
}

/**
 * A recorded permission to send one capability's data of an exposure class
 * to one provider endpoint.
 */
export interface Consent {
  /** Provider id. */
  provider: string
  /**
   * `host[:port]` the consent was granted for; a changed endpoint needs
   * a new consent.
   */
  endpointHost: string
  capability: Capability
  /** The most the provider may receive for this capability. */
  exposure: DataExposure
  /** The endpoint is this machine (data does not leave it). */
  local: boolean
  /** When it was granted (RFC 3339, UTC). */
  grantedAt: string
  /** Who granted it (`cli`, `app`, `rpc`). */
  grantedBy?: string | null
}

/** The consent a request needs and whether it is recorded. */
export interface ConsentCheck {
  granted: boolean
  provider: string
  endpointHost: string
  capability: Capability
  exposure: DataExposure
  /** The endpoint is this machine. */
  local: boolean
  /** The recorded consent that covers it. */
  consent?: Consent | null
}

export interface ConsentGrantOut {
  consent: Consent
  /** What was allowed, for people. */
  note: string
  settingsPath?: string | null
}

export interface ConsentGrantParams {
  /** Provider id. */
  provider: string
  capability: Capability
  /** The most that may be sent (default `metadata`; `full` is refused). */
  exposure?: DataExposure
}

export interface ConsentRevokeOut {
  /** Consents removed. */
  removed: number
  /** Consents left. */
  consents: Consent[]
}

export interface ConsentRevokeParams {
  /** Provider id. */
  provider: string
  /** Only this capability (default: all of the provider's consents). */
  capability?: Capability | null
}

/** What a data point's context menu offers. */
export interface ContextMenuOut {
  /** The visual (a data table's source visual). */
  visual: string
  /** "Copy value": the value under the pointer. */
  copyValue?: string | null
  /**
   * "Copy selection": the point's fields and values as tab-separated
   * header and value rows.
   */
  copySelection?: string | null
}

export interface ConvertPbipOut {
  outDir: string
  /** Files written, relative to `outDir`. */
  files: string[]
  bytes: number
}

export interface ConvertPbipParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * Output folder (created if missing; must be empty unless
   * `overwrite`).
   */
  outDir: string
  /**
   * Write into a non-empty folder (files with the same paths are
   * replaced).
   */
  overwrite?: boolean
}

export interface ConvertPbitOut {
  outPath: string
  /** The report written. */
  report: string
  /** Reports left out (a PBIT holds one). */
  omittedReports: string[]
  bytes: number
}

export interface ConvertPbitParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Output `.pbit` file. */
  outPath: string
  /**
   * The report to include (a PBIT holds one; exact name, default the
   * first).
   */
  report?: string | null
  /** Replace an existing file. */
  overwrite?: boolean
}

export interface ConvertPbixOut {
  outPath: string
  mode: PbixModeParam
  /** The report written. */
  report: string
  /** Reports left out (a PBIX holds one). */
  omittedReports: string[]
  /**
   * Tables whose loaded data was encoded into the `DataModel` (`full`:
   * every table; `repack`: tables new or changed since opening, and those
   * whose calculated values an edit changed).
   */
  dataTables?: string[]
  bytes: number
}

export interface ConvertPbixParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Output `.pbix` file. */
  outPath: string
  /** `repack` (default; the document must be a PBIX), `full` or `thin`. */
  mode?: PbixModeParam
  /**
   * Thin mode: the server, as Power BI Desktop's Analysis Services
   * connector takes it: a workspace connection (`powerbi://…`), an
   * `asazure://` server or a server name (`host:port`).
   */
  connection?: string | null
  /** Thin mode: the semantic model's name. */
  model?: string | null
  /**
   * The report to include (a PBIX holds one; exact name, default the
   * first).
   */
  report?: string | null
  /** Replace an existing file. */
  overwrite?: boolean
}

/** Totals over `model`, `extraModels` and `reports`. */
export interface Counts {
  tables: number
  columns: number
  calculatedColumns: number
  calculatedTables: number
  measures: number
  relationships: number
  expressions: number
  parameters: number
  reports: number
  pages: number
  visuals: number
  /** Report-, page- and visual-level filters. */
  filters: number
  errors: number
  warnings: number
  infos: number
}

export interface CreateCalcGroupParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * The table name, not used by another table (default `Calculation
   * group`, numbered when taken).
   */
  name?: string | null
  /** The name of the column holding the items' names (default `Name`). */
  column?: string | null
  /**
   * Higher applies first when several groups apply to a measure; each
   * group needs its own (default: one more than the model's highest, 0
   * for the first group).
   */
  precedence?: number | null
  /** The table's description. */
  description?: string | null
  /**
   * The items, in order (default: one `Calculation item` returning
   * `SELECTEDMEASURE()`, as Power BI Desktop creates; `[]` for none).
   */
  items?: CalcItemParam[] | null
}

export interface CreateCalcItemParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The table's id (instead of `table`). */
  tableId?: number | null
  /** The calculation group's table name. */
  table?: string | null
  /** The item's name, unique in the group. */
  name: string
  /** The DAX expression; `SELECTEDMEASURE()` is the measure it applies to. */
  expression: string
  description?: string | null
  /** A DAX expression returning the format string of the item's results. */
  formatStringDefinition?: string | null
  /** Its position, 0 first (default: last). */
  index?: number | null
}

export interface CreateColumnParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The column's table. */
  table: string
  /** The column name: not a column or measure of `table`. */
  name: string
  /** The DAX expression, evaluated per row of `table`. */
  expression: string
  /**
   * The data type; inferred from the values when omitted (after the
   * automatic first load), else from the formula when no rows are loaded
   * or every value is blank (required when neither decides).
   */
  dataType?: DataTypeParam | null
  formatString?: string | null
  displayFolder?: string | null
  description?: string | null
  isHidden?: boolean
}

export interface CreateFieldParameterParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * The table name, not used by another table (default `Parameter`,
   * numbered when taken); also the display column's name.
   */
  name?: string | null
  /** The measures and columns, in order (at least one). */
  fields: FieldParameterFieldParam[]
  /** The table's description. */
  description?: string | null
}

export interface CreateGroupParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The grouped column's id (instead of `table` and `column`). */
  columnId?: number | null
  /** The grouped column's table. */
  table?: string | null
  /** The grouped column. */
  column?: string | null
  /**
   * The group column's name (default `<column> (groups)` or
   * `<column> (bins)`, numbered when taken).
   */
  name?: string | null
  /** A list group: the groups of values, in order. */
  groups?: GroupParam[] | null
  /**
   * A list group: puts the values left out of `groups` in a group of
   * this name (Desktop's "Include Other group"); without it they keep
   * their own value.
   */
  other?: string | null
  /** Bins of this size (number and date columns), in `unit`. */
  binSize?: number | null
  /**
   * Bins by count: the size (and, for dates, the unit) that splits the
   * column's loaded values into this many bins (with `binSize`: the size
   * computed for this count).
   */
  binCount?: number | null
  /**
   * The unit of `binSize`: `number` for numeric columns (default);
   * `year`, `month`, `day` (default), `hour`, `minute` or `second` for
   * date columns.
   */
  unit?: BinUnitParam | null
}

export interface CreateHierarchyParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The hierarchy's table. */
  table: string
  /** The hierarchy name: not a column, measure or hierarchy of `table`. */
  name: string
  /** The levels, top level first: different columns of `table`. */
  levels: LevelParam[]
  displayFolder?: string | null
  description?: string | null
  isHidden?: boolean
}

export interface CreateMeasureParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The measure's home table. */
  table: string
  /** The measure name: unique across the model and not a column of `table`. */
  name: string
  /** The DAX expression. */
  expression: string
  formatString?: string | null
  displayFolder?: string | null
  description?: string | null
  isHidden?: boolean
}

export interface CreateRelationshipParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The from column (TOM `fromColumn`, usually the many side). */
  from: ColumnParam
  /** The to column (TOM `toColumn`, usually the one side). */
  to: ColumnParam
  /** Default `many`. */
  fromCardinality?: CardinalityParam | null
  /** Default `one`. */
  toCardinality?: CardinalityParam | null
  /** Default `oneDirection`. */
  crossFilteringBehavior?: CrossFilterParam | null
  /**
   * Default `oneDirection`; `bothDirections` ("Apply security filter in
   * both directions") needs `crossFilteringBehavior: bothDirections`.
   */
  securityFilteringBehavior?: SecurityFilterParam | null
  /** Default `true`. Two tables have at most one active relationship. */
  isActive?: boolean | null
  /**
   * Unique among relationships; a new GUID by default, as Power BI
   * Desktop names them.
   */
  name?: string | null
}

export interface CreateTableParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The table name: not used by another table. */
  name: string
  /** The DAX table expression; its result's columns become the table's. */
  expression: string
  description?: string | null
  isHidden?: boolean
}

export interface CreateWhatIfParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * The table name, not used by another table (default `Parameter`,
   * numbered when taken); also the column's name. The measure is
   * `<name> Value`.
   */
  name?: string | null
  /** Whole (default), decimal or fixed decimal number. */
  dataType?: WhatIfDataTypeArg
  /** The first value. */
  minimum: number
  /** The last value (kept when the increment reaches it exactly). */
  maximum: number
  /** The gap between two values (greater than 0). */
  increment: number
  /**
   * The measure's value when no single value is selected (between the
   * minimum and the maximum; absent: blank). The slider starts on it.
   */
  default?: number | null
  /**
   * Also add a single value slider on the parameter to a report page
   * (Desktop's "Add slicer to this page").
   */
  addSlicer?: boolean
  /** The slider's report (default: the first). */
  report?: string | null
  /**
   * The slider's page (name, display name or position; default: the
   * active page).
   */
  page?: string | null
  /** The table's description. */
  description?: string | null
}

/**
 * A column of a table created or changed by `model.table.create` or
 * `model.table.update`.
 */
export interface CreatedTableColumnOut {
  columnId: number
  name: string
  /** `string`, `int64`, `double`, `decimal`, `dateTime` or `boolean`. */
  dataType: string
  /**
   * Where the values come from: in a calculated table's expression
   * result, as Power BI Desktop writes it, `Web Sessions[Device]` (the
   * table unquoted) or `[Total]`; the query's column for a data column;
   * empty for a calculated column.
   */
  sourceColumn: string
}

/** Which way filters cross a relationship. */
export type CrossFilterParam = 'oneDirection' | 'bothDirections'

/** CSV reading options. */
export interface CsvParams {
  /** Field delimiter, one ASCII character (default `,`). */
  delimiter?: string | null
  /** The first record holds column names (default `true`). */
  hasHeader?: boolean | null
  /**
   * Encoding: WHATWG label (`utf-8`, `windows-1252`, …) or code page
   * (`65001`, `1252`). Default: BOM, else UTF-8, else Windows-1252.
   */
  encoding?: string | null
}

export interface CultureCreateParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * The culture name: a language tag such as `pt-PT` or `de-DE`, not
   * used by another culture.
   */
  name: string
}

export interface CultureDeleteParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The culture to delete (its name, case-insensitive). */
  culture: string
}

/** Result of a culture or translation edit. */
export interface CultureEditOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /** The culture after the edit (absent after `model.culture.delete`). */
  culture?: CultureOut | null
  /** The "View as" state after the edit (it drops a deleted culture). */
  viewAs: ViewAsOut
}

/** A culture of the model. */
export interface CultureOut {
  /** The culture name, e.g. `pt-PT`. */
  name: string
  /** Its translated objects, in file order. */
  translations: TranslationOut[]
  /** It carries linguistic metadata (Q&A synonyms, edited by\n    /// model.synonyms.set and kept as is otherwise). */
  linguisticMetadata: boolean
}

/** A currency of the Currency dropdown. */
export interface CurrencyOut {
  /** The culture (`de-DE`), the `currency` of a format. */
  tag: string
  /** `€ German (Germany)`. */
  label: string
  symbol: string
  /** How 123 shows (`123 €`). */
  example: string
  /** The format string with 2 decimal places and the thousands separator. */
  formatString: string
}

export interface CustomVisualOut {
  name?: string | null
  displayName?: string | null
  guid?: string | null
  version?: string | null
  description?: string | null
  author?: string | null
  apiVersion?: string | null
  supportUrl?: string | null
  dataRoles: VisualDataRoleOut[]
  objects: string[]
  privileges: string[]
  scriptBytes: number
}

export interface DataAddDerivedColumnParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Table name (case-insensitive). */
  table: string
  /** New column name (unique in the table). */
  name: string
  kind: DerivedKindParam
}

/**
 * What a column's values are (TOM `DataCategory`, Desktop's Data category):
 * `country` is Country/Region.
 */
export type DataCategoryParam = 'address' | 'city' | 'continent' | 'country' | 'county' | 'latitude' | 'longitude' | 'place' | 'postalCode' | 'stateOrProvince' | 'webUrl' | 'imageUrl' | 'barcode'

/**
 * What kind of data a request contains. Ordered: a consent for a class
 * covers the classes below it.
 */
export type DataExposure = 'metadata' | 'sample' | 'full'

export interface DataInspectXlsxOut {
  items: WorkbookItemOut[]
}

export interface DataInspectXlsxParams {
  /** Path to the `.xlsx` workbook. */
  path: string
}

export interface DataLoadCsvParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Table name (case-insensitive). */
  table: string
  /** The CSV file. */
  path: string
  options?: CsvParams
}

export interface DataLoadXlsxParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Model table name (case-insensitive). */
  table: string
  /** The `.xlsx` workbook file. */
  path: string
  options?: XlsxParams
}

export interface DataPageOut {
  /** Table name (model spelling). */
  table: string
  offset: number
  /** Rows passing the filter. */
  totalRows: number
  columns: ResultColumnOut[]
  /**
   * Row-major cells: raw values (numbers, strings, booleans, ISO dates,
   * `null` for BLANK) or formatted text.
   */
  rows: JsonValue[][]
}

export interface DataPageParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Table name (case-insensitive). */
  table: string
  /** First row (0-based, after sorting and filtering). */
  offset?: number
  /** Rows to return (default 100, at most 5000). */
  limit?: number
  sort?: SortParam | null
  /**
   * SQL boolean expression over the table's columns, e.g.
   * `"Status" = 'Completed'` (quote names with spaces).
   */
  filter?: string | null
  /**
   * Cells as text formatted with each column's format string instead of
   * raw values.
   */
  formatted?: boolean
  /**
   * With `formatted`, BLANK cells are `null` instead of `""` (tells an
   * empty text from BLANK).
   */
  blankAsNull?: boolean
}

export interface DataRefreshParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * Tables to refresh (what depends on them is recomputed too). Default:
   * every table.
   */
  tables?: string[] | null
  /** Data source (default: the one given to `doc.open`). */
  source?: SourceParam | null
}

/** Data status of one table. */
export interface DataTableOut {
  name: string
  /** `regular`, `calculatedTable`, `calculationGroup`, `remote`. */
  kind: string
  hidden: boolean
  rows: number
  /** Columns stored (data, calculated and derived). */
  columns: number
  loaded: boolean
  /**
   * `data.loadCsv` can replace its data (every table of a PBIX; tables
   * other than calculated tables otherwise).
   */
  canLoadCsv: boolean
  /** Result of the last refresh or CSV load of this table. */
  lastRefresh?: TableRefreshOut | null
}

export interface DataTablesOut {
  tables: DataTableOut[]
  /** Session derived columns. */
  derived: DerivedColumnOut[]
  cache?: CacheOut | null
  /** Data generation. */
  generation: number
}

/** A column data type. */
export type DataTypeParam = 'string' | 'int64' | 'double' | 'decimal' | 'dateTime' | 'boolean'

export interface DataflowEntityOut {
  name: string
  entityType?: string | null
  attributes: number
  partitions: DataflowPartitionOut[]
}

export interface DataflowPartitionOut {
  name: string
  /** Secret parameters masked. */
  location?: string | null
  refreshTime?: string | null
}

export interface DatasetReferenceOut {
  /** `byPath`, `byConnection` (remote), `embedded` (PBIX/PBIT) or `none`. */
  kind: string
  /** `byPath`: model folder relative to the report folder. */
  path?: string | null
  /** `byConnection`: connection string (secrets masked). */
  connectionString?: string | null
  modelId?: string | null
  databaseName?: string | null
}

/** How a date column passes Desktop's date table checks. */
export interface DateTableValidationOut {
  /** The column can make the table a date table. */
  valid: boolean
  /**
   * Why it cannot (absent when valid): `calculationGroup`,
   * `remoteTable`, `notDate`, `notLoaded`, `blanks`, `duplicates`,
   * `mixedTimes` or `gap`.
   */
  issue?: string | null
  /** `Validated successfully`, or the problem. */
  message: string
  /** Rows of the loaded table. */
  rows: number
  /** The column's first date (`yyyy-mm-dd`; absent without dates). */
  first?: string | null
  /** The column's last date (`yyyy-mm-dd`; absent without dates). */
  last?: string | null
}

/** A date/time format of the Format dropdown. */
export interface DateTimeFormatOut {
  formatString: string
  /** How 14 March 2001 13:30:55 shows (en-US). */
  sample: string
  /** Whether it shows the date. */
  date: boolean
  /** Whether it shows the time. */
  time: boolean
}

/** Letter case `dax.format` gives keywords or function names. */
export type DaxCasing = 'upper' | 'lower' | 'keep'

/** How a DAX text was checked. */
export type DaxCheckedKind = 'expression' | 'query'

export interface DaxCompleteOut {
  /** The document revision whose model was used (with `docId`). */
  documentRevision?: number | null
  /**
   * Start of the text a chosen item replaces (the name being typed; the
   * cursor when nothing is typed yet).
   */
  start: TextPositionOut
  /** End (exclusive) of the replaced text. */
  end: TextPositionOut
  /** The typed text the items match (`Tot` in `[Tot`). */
  prefix: string
  /**
   * Best match first: the same name, then names that start with the
   * prefix, then a word that does, then names that contain it. Empty
   * inside a comment, string or number, and after `VAR`.
   */
  items: DaxCompletionItemOut[]
  /** More items matched than `maxItems`. */
  incomplete: boolean
}

export interface DaxCompleteParams {
  /**
   * Suggest the tables, columns and measures of this document's model and
   * its report-level measures (`d1`, …). Without it only functions,
   * keywords, variables and the query's own definitions are suggested.
   */
  docId?: string | null
  /** The DAX text. */
  text: string
  /** The cursor. */
  position: TextPositionIn
  /** Most items returned, best first (default 100, at most 1000). */
  maxItems?: number
}

/** One suggestion. */
export interface DaxCompletionItemOut {
  /**
   * What a list shows: `SUM`, `Sales`, `'Product Category'[Category]`,
   * `[Total Sales]`, a variable, `ORDER BY`.
   */
  label: string
  kind: DaxCompletionKind
  /**
   * The text that replaces `start`..`end`: `SUM(`, `PI()`, `SUM` when a
   * `(` already follows, the label for anything else.
   */
  insertText: string
  /**
   * `SUM(column) → number`, `column (string)`, `measure`, `table`,
   * `variable`, `parameter` (of a user-defined function), `keyword`,
   * `user-defined function`.
   */
  detail: string
  /** The home table of a column or measure. */
  table?: string | null
  /** A function's or keyword's description, or the model description. */
  description?: string | null
}

/** What a completion item inserts. */
export type DaxCompletionKind = 'function' | 'table' | 'column' | 'measure' | 'variable' | 'keyword' | 'userFunction'

/** One problem in the text. */
export interface DaxDiagnosticOut {
  /** `error` or `warning` (a function DashCraft cannot evaluate yet). */
  severity: string
  /**
   * `syntax`, `unknownTable`, `unknownColumn`, `unknownMeasure`,
   * `argumentCount` or `unsupportedFunction`.
   */
  code: string
  message: string
  /** Start of the text the problem covers. */
  start: TextPositionOut
  /** End (exclusive). */
  end: TextPositionOut
  /** A "did you mean …" correction. */
  suggestion?: string | null
}

export interface DaxDiagnosticsOut {
  /** The document revision whose model names were used (with `docId`). */
  documentRevision?: number | null
  /** How the text was checked. */
  kind: DaxCheckedKind
  /** No errors (warnings allowed). */
  ok: boolean
  /** In source order, at most 1000. */
  diagnostics: DaxDiagnosticOut[]
}

export interface DaxDiagnosticsParams {
  /**
   * Check names against this document's model and report-level measures
   * (`d1`, …). Without it only syntax and functions are checked.
   */
  docId?: string | null
  /** The DAX text. */
  text: string
  /** `auto` (default), `expression` or `query`. */
  kind?: DaxTextKind
}

export interface DaxFormatOut {
  /** How the text was parsed. */
  kind: DaxCheckedKind
  /**
   * The text parses (else `text` is the input unchanged and `diagnostic`
   * says why).
   */
  ok: boolean
  /** The formatted text: `\n` line breaks, no trailing line break. */
  text: string
  /** `text` differs from the input. */
  changed: boolean
  /** The syntax error when `ok` is false. */
  diagnostic?: DaxDiagnosticOut | null
}

export interface DaxFormatParams {
  /** The DAX text. */
  text: string
  /** `auto` (default), `expression` or `query`. */
  kind?: DaxTextKind
  /**
   * Preferred maximum line length in characters (default 80, at most
   * 10000). Only a single long token, comment or unbreakable run makes a
   * line longer.
   */
  maxWidth?: number
  /**
   * Spaces per indentation level (default 4, at most 16), or the width a
   * tab counts for with `useTabs`.
   */
  indentWidth?: number
  /** Indent with tabs instead of spaces. */
  useTabs?: boolean
  /**
   * Case of keywords (`VAR`, `RETURN`, `IN`, `TRUE`, `EVALUATE`, `DESC`,
   * parameter types, …): `upper` (default), `lower` or `keep`.
   */
  keywordCase?: DaxCasing
  /**
   * Case of built-in function names: `upper` (default), `lower` or
   * `keep`. User-defined functions, tables, columns, measures and
   * variables always keep their spelling.
   */
  functionCase?: DaxCasing
}

/** The name under the cursor. */
export interface DaxHoverInfo {
  kind: DaxHoverKind
  /**
   * The name as DAX: `SUM`, `Sales`, `'Product Category'[Category]`,
   * `[Total Sales]`, a variable, `VAR`.
   */
  name: string
  /** The home table of a column or measure. */
  table?: string | null
  /** Start of the hovered name in the text. */
  start: TextPositionOut
  /** End (exclusive). */
  end: TextPositionOut
  /** Everything below as Markdown (code in `dax` fences). */
  markdown: string
  /** A function's signature, `SUM(column)`. */
  signature?: string | null
  /** A function's return type. */
  returns?: string | null
  /** A function's or keyword's description, or the model description. */
  description?: string | null
  /** For a function: whether DashCraft can evaluate it. */
  supported?: boolean | null
  /** A column's data type (`string`, `int64`, `dateTime`, …). */
  dataType?: string | null
  /** The DAX of a measure, calculated column or variable. */
  expression?: string | null
  formatString?: string | null
  hidden?: boolean
  /** A table's column count. */
  columnCount?: number | null
  /** A table's measure count. */
  measureCount?: number | null
}

/** What a hover describes. */
export type DaxHoverKind = 'function' | 'table' | 'column' | 'measure' | 'variable' | 'keyword' | 'userFunction'

export interface DaxHoverOut {
  /** The document revision whose model was used (with `docId`). */
  documentRevision?: number | null
  /** Absent when there is nothing to describe at the cursor. */
  hover?: DaxHoverInfo | null
}

export interface DaxHoverParams {
  /**
   * Describe tables, columns and measures of this document's model and
   * report-level measures (`d1`, …). Without it only functions,
   * keywords, variables and the query's own definitions are described.
   */
  docId?: string | null
  /** The DAX text. */
  text: string
  /** The cursor. */
  position: TextPositionIn
}

/** One parameter of a signature. */
export interface DaxParameterOut {
  name: string
  /** May be left out. */
  optional: boolean
  /** Part of a group that may repeat. */
  repeating: boolean
  /**
   * Start of the name in `signature` (the signature is ASCII, so bytes,
   * characters and UTF-16 units agree).
   */
  labelStart: number
  /** End of the name in `signature` (exclusive). */
  labelEnd: number
}

export interface DaxQueryOut {
  /** Semantic document revision captured with the query engine snapshot. */
  documentRevision: number
  /** One table per `EVALUATE`. */
  tables: DaxTableOut[]
  durationMs: number
}

export interface DaxQueryParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** A DAX query: `EVALUATE …`, with `DEFINE` / `ORDER BY`. */
  query: string
  /** Rows returned per result table (default 1000, at most 5000). */
  maxRows?: number
  /** Outer filter context (`table[column] IN values`, combined with AND). */
  filters?: ColumnFilterParam[]
  /** Cells as formatted text instead of raw values. */
  formatted?: boolean
  /** With `formatted`, BLANK cells are `null` instead of `""`. */
  blankAsNull?: boolean
}

/** A span of the text. */
export interface DaxRangeOut {
  start: TextPositionOut
  /** End (exclusive). */
  end: TextPositionOut
}

/** One occurrence of the symbol. */
export interface DaxReferenceOut {
  start: TextPositionOut
  /** End (exclusive). */
  end: TextPositionOut
  /** The text declares the symbol here. */
  declaration?: boolean
}

export interface DaxReferencesOut {
  /** The document revision whose model was used (with `docId`). */
  documentRevision?: number | null
  /**
   * Absent when the cursor is not on a name (a keyword, literal,
   * comment or operator).
   */
  symbol?: DaxSymbolOut | null
  /**
   * Where the text declares the symbol (a `VAR`, a function parameter,
   * a query `DEFINE`); absent for model objects and DAX functions.
   */
  definition?: DaxRangeOut | null
  /** Every occurrence in source order, the declaration included. */
  references: DaxReferenceOut[]
}

export interface DaxReferencesParams {
  /**
   * Resolve names against this document's model and report-level
   * measures (`d1`, …), and name model objects by `objectId`.
   */
  docId?: string | null
  /** The DAX text. */
  text: string
  /** The cursor. */
  position: TextPositionIn
}

/** One DAX expression a rename rewrites. */
export interface DaxRewriteOut {
  /**
   * The object holding the expression, with the names after the rename
   * (e.g. `measure 'Orders'[Total Sales]`).
   */
  location: string
  /** `expression`, `formatStringDefinition`, `filterExpression`, … */
  property: string
  before: string
  after: string
}

export interface DaxSignatureHelpOut {
  /** Absent outside a call of a known DAX function (or in a comment). */
  signature?: DaxSignatureOut | null
}

export interface DaxSignatureHelpParams {
  /** The DAX text. */
  text: string
  /** The cursor. */
  position: TextPositionIn
}

/** The function call around the cursor. */
export interface DaxSignatureOut {
  /** Upper-case name (`SUM`). */
  function: string
  /** `IF(logicalTest, valueIfTrue, [valueIfFalse])`. */
  signature: string
  /** The signature with its return type, `SUM(column) → number`. */
  label: string
  /**
   * `any`, `boolean`, `currency`, `datetime`, `integer`, `number`,
   * `table` or `text`.
   */
  returns: string
  /** The function family (`Text`, `Time intelligence`, …). */
  category: string
  /** One sentence. */
  description: string
  /** Whether DashCraft can evaluate it. */
  supported: boolean
  minArgs: number
  /** Absent when unlimited. */
  maxArgs?: number | null
  parameters: DaxParameterOut[]
  /** 0-based index of the argument the cursor is in. */
  argument: number
  /**
   * The parameter that argument fills (repeating groups cycle); absent
   * past the last parameter.
   */
  activeParameter?: number | null
  /** Start of the function name in the text. */
  nameStart: TextPositionOut
  /** End of the function name (exclusive). */
  nameEnd: TextPositionOut
}

/** What a symbol is. */
export type DaxSymbolKind = 'function' | 'table' | 'column' | 'measure' | 'variable' | 'userFunction' | 'parameter'

/** The symbol at the cursor. */
export interface DaxSymbolOut {
  kind: DaxSymbolKind
  /**
   * The name as DAX, spelled as in the model, else as declared, else as
   * first written: `SUM`, `Sales`, `'Product Category'[Category]`,
   * `[Total Sales]`, a variable.
   */
  name: string
  /** The home table of a column or measure, when known. */
  table?: string | null
  /**
   * The model's table, column or measure of that name (with `docId`;
   * the `objectId` of `model.*` edit commands). A query `DEFINE` of the
   * same name overrides it within the text.
   */
  objectId?: number | null
}

/** One result table of a DAX query. */
export interface DaxTableOut {
  columns: ResultColumnOut[]
  /** Row-major cells (raw values, `null` for BLANK; or formatted text). */
  rows: JsonValue[][]
  totalRows: number
  /** More rows than `maxRows`. */
  truncated: boolean
}

/** What a DAX text is. */
export type DaxTextKind = 'auto' | 'expression' | 'query'

/** What a token is. */
export type DaxTokenKind = 'function' | 'table' | 'column' | 'measure' | 'variable' | 'string' | 'number' | 'comment' | 'operator' | 'keyword' | 'userFunction' | 'parameter' | 'queryParameter' | 'dateTime'

/** One token. */
export interface DaxTokenOut {
  start: TextPositionOut
  /** End (exclusive). */
  end: TextPositionOut
  kind: DaxTokenKind
  /**
   * The text declares the name here: a `VAR`, a function parameter, a
   * query `DEFINE`.
   */
  declaration?: boolean
  /** A name the document's model and the text do not have. */
  unresolved?: boolean
}

export interface DaxTokensOut {
  /** The document revision whose model was used (with `docId`). */
  documentRevision?: number | null
  /** In source order, without whitespace and punctuation. */
  tokens: DaxTokenOut[]
}

export interface DaxTokensParams {
  /**
   * Resolve names against this document's model and report-level
   * measures (`d1`, …). Without it names keep their syntactic kind and
   * none is unresolved.
   */
  docId?: string | null
  /** The DAX text. */
  text: string
}

export interface DeleteCalcGroupParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The table's id (instead of `table`). */
  tableId?: number | null
  /** The calculation group's table name. */
  table?: string | null
  /**
   * Only list what refers to the group (DAX, report fields and filters on
   * its column); the document is unchanged.
   */
  dryRun?: boolean
}

export interface DeleteColumnParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The column's id (instead of `table` and `column`). */
  columnId?: number | null
  /** The column's table. */
  table?: string | null
  /** The column's name. */
  column?: string | null
  /**
   * Only check the delete and list what refers to the column and what
   * goes with it; the document is unchanged.
   */
  dryRun?: boolean
  /**
   * Also delete the relationships on the column, its hierarchy levels
   * and other columns' sort by it, in the same undo step, as Power BI
   * Desktop does; without it such a column is refused.
   */
  cascade?: boolean
}

export interface DeleteHierarchyParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The hierarchy's id (instead of `table` and `hierarchy`). */
  hierarchyId?: number | null
  /** The hierarchy's table. */
  table?: string | null
  /** The hierarchy's name. */
  hierarchy?: string | null
  /**
   * Only list the report fields that use the hierarchy; the document is
   * unchanged.
   */
  dryRun?: boolean
}

export interface DeleteMeasureParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The measure's id (instead of `table` and `measure`). */
  measureId?: number | null
  /** The measure's table. */
  table?: string | null
  /** The measure's name. */
  measure?: string | null
  /** Only list what refers to the measure; the document is unchanged. */
  dryRun?: boolean
}

export interface DeletePageParams {
  docId: string
  report?: string | null
  page: string
}

export interface DeleteRelationshipParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The relationship's id from `model.relationships` (instead of `name`). */
  relationshipId?: number | null
  /** The relationship's name (case-insensitive). */
  name?: string | null
  /** Only list what uses the relationship; the document is unchanged. */
  dryRun?: boolean
}

export interface DeleteTableParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The table's id (instead of `table`). */
  tableId?: number | null
  /** The table's name. */
  table?: string | null
  /**
   * Only list what refers to the table and what goes with it; the
   * document is unchanged.
   */
  dryRun?: boolean
}

export interface DeleteVisualParams {
  docId: string
  report?: string | null
  page?: string | null
  visual: string
}

/** Result of `model.dependencies`. */
export interface DependenciesOut {
  objectId: number
  /**
   * `table`, `column`, `measure`, `hierarchy`, `level` or
   * `relationship`.
   */
  kind: string
  /**
   * The table, or the table of the column, measure, hierarchy or level
   * (the from table of a relationship).
   */
  table: string
  name: string
  /** The document revision the list was computed on. */
  revision: number
  /**
   * What refers to the object: DAX expressions, relationships, hierarchy
   * levels, sort-by columns, role permissions, report, page and visual
   * fields and filters; for a relationship, also the visuals that lose
   * their only filter path without it.
   */
  dependents: DependentOut[]
  /**
   * References that cannot be confirmed (DAX that does not parse,
   * ambiguous unqualified names, M queries naming a table).
   */
  warnings: string[]
}

export interface DependenciesParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * The object's id (instead of `table`): also a relationship's id from
   * `model.relationships`, or a hierarchy's or level's id.
   */
  objectId?: number | null
  /** The table, or the table of `column` / `measure`. */
  table?: string | null
  /** A column of `table`. */
  column?: string | null
  /** A measure of `table`. */
  measure?: string | null
}

/** A note about one dependency. */
export interface DependencyNote {
  /** `[Measure]`, `Table[Column]` or `Table`. */
  name: string
  /** Its role in the calculation. */
  note: string
}

/** An object property that refers to another object. */
export interface DependentOut {
  /**
   * E.g. `measure 'Orders'[Twice]` or `visual 'card1' (card) on page
   * 'Overview' of report 'Sales'`.
   */
  location: string
  /**
   * E.g. `expression`, `fields`, `filters`, `filterExpression`,
   * `filterPath` (a visual whose fields only one relationship joins).
   */
  property: string
  /**
   * What the location is, for grouping: `measure`, `calculatedColumn`,
   * `calculatedTable`, `calculationItem`, `calculationGroup`, `table`,
   * `expression`, `role`, `reportMeasure`, `derivedColumn`, `visual`,
   * `pageFilter`, `reportFilter`, `relationship`, `level`, `sortBy` or
   * `other`.
   */
  kind: string
}

/** A session derived column. */
export interface DerivedColumnOut {
  table: string
  name: string
  /** `people`, `expression` or `array`. */
  kind: string
  /** The parsed text column (`people`). */
  sourceColumn?: string | null
  /** The DAX expression (`expression`). */
  dax?: string | null
  /** Model data type of the values (`string`, `int64`, …). */
  dataType: string
  /** The column is in the table data now. */
  active: boolean
  status: StatusOut
}

/** How a derived column is computed. */
export type DerivedKindParam = {
  people: {
    sourceColumn: string
  }
} | {
  dax: {
    expression: string
  }
}

export interface DerivedRefParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Table name (case-insensitive). */
  table: string
  name: string
}

/** `detect --json` output. */
export interface DetectOut {
  schemaVersion: number
  /** The path as given. */
  path: string
  /** The `source.format` `inspect` reports for this input. */
  sourceFormat: string
  detection: DetectionOut
  items: ItemsOut
}

export interface DetectRelationshipsParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * Create the relationships found, as one undoable edit. Default
   * `false`: only list them.
   */
  apply?: boolean
  /**
   * Only pairs with at least one of these tables (the tables a refresh
   * just loaded); default all tables.
   */
  tables?: string[] | null
}

/** A relationship `model.relationship.detect` finds. */
export interface DetectedRelationshipOut {
  /** The many side (of a one-to-one, the smaller table). */
  from: ColumnParam
  /** The one side. */
  to: ColumnParam
  /** `many` or `one`. */
  fromCardinality: string
  /** `one`. */
  toCardinality: string
  /** `oneDirection`, or `bothDirections` for one-to-one. */
  crossFilteringBehavior: string
  /** Always `true`: ambiguous ones are skipped. */
  isActive: boolean
  /** Distinct non-blank values of `from` also in `to`. */
  matchedValues: number
  /** Distinct non-blank values of `from`. */
  fromValues: number
  /** With `apply`: the created relationship's id and name. */
  relationshipId?: number | null
  name?: string | null
}

export interface DetectionOut {
  /**
   * Detected format kind: `pbip`, `pbipSemanticModelFolder`,
   * `pbipReportFolder`, `pbix`, `pbit`, `bim`, `tmdlFolder`, …,
   * `unknown`.
   */
  format: string
  /** Human-readable label, e.g. `PBIP project`. */
  label: string
  /** `noSignal`, `extensionOnly`, `likely` or `certain`. */
  confidence: string
  /** Why the format was recognised, in detection order. */
  signals: string[]
}

/** Counts of diagnostics. */
export interface DiagnosticCounts {
  errors: number
  warnings: number
  infos: number
}

export interface DiagnosticOut {
  /** `error`, `warning` or `info`. */
  severity: string
  /** Stable code, e.g. `CORE004`, `TMDL001`. */
  code: string
  message: string
  origin?: OriginOut | null
}

/** A table card in a layout. */
export interface DiagramNodeOut {
  /**
   * The table's name (the model's spelling), or the card's own name when
   * no table of the model matches it.
   */
  table: string
  /**
   * The table's id; absent when the card names no table of the model (a
   * deleted table: the card is kept and not shown).
   */
  tableId?: number | null
  /** Position and size in pixels at 100% zoom. */
  x: number
  y: number
  width: number
  height: number
  /** The card is collapsed to its header. */
  collapsed: boolean
}

/** One change of the layouts. */
export type DiagramOperation = {
  type: 'placeTables'
  layout?: string | null
  tables: TablePlacement[]
  /** Also adds the tables related to them that the layout lacks. */
  related?: boolean
} | {
  type: 'removeTables'
  layout: string
  tables: string[]
} | {
  type: 'createLayout'
  name?: string | null
  tables?: TablePlacement[]
  /** Also adds the tables related to them. */
  related?: boolean
} | {
  type: 'renameLayout'
  layout: string
  newName: string
} | {
  type: 'deleteLayout'
  layout: string
}

/** One layout (a tab of the Model view). */
export interface DiagramOut {
  name: string
  /**
   * The layout that shows every table ("All tables"): it cannot be
   * renamed or deleted, nor tables removed from it.
   */
  isDefault: boolean
  /** Zoom in percent. */
  zoom: number
  nodes: DiagramNodeOut[]
}

/** Result of `model.diagram.update`. */
export interface DiagramUpdateOut {
  changed: boolean
  revision: number
  dirty: boolean
  /** The layouts after the edit. */
  diagram: ModelDiagramOut
}

export interface DiagramUpdateParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Applied in order as one undo step. */
  operations: DiagramOperation[]
  /** Undo label (default "Edit layout"). */
  label?: string | null
}

/** What a document was compared with. */
export type DiffAgainst = 'disk' | 'document' | 'path'

/** How an object differs. */
export type DiffChangeOut = 'added' | 'removed' | 'changed'

/** The kind of a compared object. */
export type DiffKindOut = 'model' | 'database' | 'table' | 'column' | 'measure' | 'partition' | 'hierarchy' | 'calculationItem' | 'relationship' | 'expression' | 'queryGroup' | 'role' | 'culture' | 'perspective' | 'report' | 'reportMeasure' | 'page' | 'visual'

export interface DocCloseOut {
  /** The document id. */
  docId: string
  closed: boolean
}

export interface DocCloseParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Explicitly discard unsaved in-memory edits. */
  discardChanges?: boolean
}

export interface DocDiffOut {
  /** The document id. */
  docId: string
  /** The compared revision of the document. */
  revision: number
  against: DiffAgainst
  /**
   * The other document's id or the path compared with (for `disk`, the
   * document's path).
   */
  againstName: string
  /** No object differs. */
  identical: boolean
  added: number
  removed: number
  changed: number
  /**
   * The objects that differ, in document order (model, tables with
   * their columns, measures, hierarchies, partitions and calculation
   * items, relationships, expressions, …, then reports with their
   * measures, pages and visuals).
   */
  objects: ObjectDiffOut[]
}

export interface DocDiffParams {
  /**
   * The document id (`d1`, …): its current revision, unsaved edits
   * included, is the "after" side.
   */
  docId: string
  /**
   * Compare with another open document's current revision instead of
   * the document's own files on disk.
   */
  againstDocId?: string | null
  /**
   * Compare with a file or folder instead of the document's own files
   * on disk (read with the document's reader options).
   */
  againstPath?: string | null
}

export interface DocExternalChangesOut {
  /** The document id. */
  docId: string
  /**
   * Project files are tracked (PBIP projects); other documents report
   * no changes.
   */
  tracked: boolean
  /**
   * Files added, changed or removed on disk by another program since
   * the open or last save, by path.
   */
  changes: FileChangeOut[]
  /**
   * `doc.save` without `overwrite` would refuse these changes as a
   * conflict.
   */
  conflict: boolean
}

export interface DocInspectParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * Include DAX, M and query text (default `true`); `false` gives an
   * outline that is safe to share.
   */
  includeExpressions?: boolean | null
}

export interface DocLintParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Leave out findings below this severity (default `info`: all). */
  minSeverity?: SeverityParam | null
  /** Rules to skip, e.g. `["LINT016"]`. */
  disable?: string[]
  /** Run the layout rules LINT015/LINT016 (default `true`). */
  layout?: boolean | null
  /**
   * `ok` is `false` for findings at or above this severity (default
   * `error`), as `dashcraft lint --deny`.
   */
  deny?: SeverityParam | null
}

export interface DocListOut {
  documents: DocSummary[]
}

export interface DocOpenParams {
  /**
   * File or folder: `.pbip`, `.pbix`, `.pbit`, `*.SemanticModel`,
   * `model.bim`, a TMDL folder, … (see FORMATS.md).
   */
  path: string
  /**
   * Offline `AzureStorage.Blobs` mapping (`blob-map.json`: blob URLs →
   * local files). Default: the workspace's blob map.
   */
  blobMap?: string | null
  /** Default data source of refreshes (default `auto`). */
  source?: SourceParam | null
  /**
   * Decompress the PBIX `DataModel` / PBIP cache to read the model schema
   * (default `true`).
   */
  loadPbixSchema?: boolean | null
  /** Keep internal VertiPaq tables (`H$`, `R$`, `U$`) (default `false`). */
  includeSystemTables?: boolean
  /**
   * Data commands load the data on first use when nothing was loaded
   * (default `true`). Turn off to see empty tables until `data.refresh`.
   */
  autoRefresh?: boolean | null
  /**
   * The time M sees as "now" (RFC 3339), for reproducible "last refreshed"
   * values. Default: the system clock.
   */
  now?: string | null
}

/** Parameters of commands that only need a document. */
export interface DocParams {
  /** The document id returned by `doc.open` (`d1`, …). */
  docId: string
}

export interface DocReloadOut {
  /** The document id (unchanged). */
  docId: string
  /** The new revision: a saved state, newer than any before. */
  revision: number
  /** Unsaved edits were discarded. */
  discardedEdits: boolean
  /**
   * Loaded data was dropped: data commands load it again on first use
   * (`autoRefresh`), or refresh with `data.refresh`.
   */
  dataUnloaded: boolean
  /** The reloaded document. */
  summary: DocSummary
}

export interface DocReloadParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Explicitly discard unsaved in-memory edits. */
  discardChanges?: boolean
}

/** The state of an open document. */
export interface DocStatusOut {
  /** The document id. */
  docId: string
  /** The path as given (moved by a Save As). */
  path: string
  /** Source format (`pbip`, `pbix`, …). */
  format: string
  /** The document revision. */
  revision: number
  /** The document has unsaved edits. */
  dirty: boolean
  canUndo: boolean
  canRedo: boolean
  /**
   * `doc.save` can save in place (a PBIP project opened from a folder);
   * otherwise use `doc.saveAs`.
   */
  canSave: boolean
  /** Project files are tracked for external changes (PBIP projects). */
  tracksExternalChanges: boolean
  /**
   * Project files added, changed or removed on disk by another program
   * since the open or last save: `doc.save` refuses them as a conflict
   * without `overwrite`; `doc.reload` rereads them.
   */
  externalChanges: FileChangeOut[]
  /** Data was loaded. */
  loaded: boolean
  /** Data generation (changes after every data change and reload). */
  generation: number
}

/** Summary of an open document. */
export interface DocSummary {
  /** The id to pass to other commands. */
  docId: string
  /** The path as given. */
  path: string
  /** Source format (`pbip`, `pbix`, `pbit`, `bim`, `tmdl`, …). */
  format: string
  /** Detected format, for people. */
  formatLabel: string
  hasModel: boolean
  modelName?: string | null
  /** Data comes from embedded VertiPaq storage (PBIX, ABF). */
  embeddedData: boolean
  /** A PBIP local data cache (`.pbi/cache.abf`) is available. */
  hasCache: boolean
  /** A blob map is configured. */
  blobMap: boolean
  /** Default refresh source: `auto`, `query` or `cache`. */
  source: string
  autoRefresh: boolean
  /** Data was loaded. */
  loaded: boolean
  /** Data generation (changes after every data change). */
  generation: number
  tables: number
  measures: number
  relationships: number
  reports: ReportBrief[]
  /** Reader diagnostics. */
  diagnostics: DiagnosticCounts
}

/** Result of a document edit or history operation. */
export interface DocumentEditOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The calculated tables and columns the edit recomputed over the
   * loaded data, in order (absent when none); a failed one has no values
   * until an edit or a refresh computes it again.
   */
  recalculated?: RecalculatedOut[]
  /**
   * `doc.applyEdits`: problems that did not stop the edits (a measure's
   * DAX that does not parse); absent when none.
   */
  warnings?: string[]
}

export interface DocumentHistoryOut {
  revision: number
  dirty: boolean
  canUndo: boolean
  canRedo: boolean
  undoLabel?: string | null
  redoLabel?: string | null
}

export interface DocumentParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
}

export interface DocumentSaveAsOut {
  /** The new project folder. */
  projectDir: string
  /** The project's `.pbip` file, relative to `projectDir`. */
  pbipFile: string
  /** Files written, relative to `projectDir`. */
  files: string[]
  bytes: number
  /** The format the document had before (`pbix`, `pbit`, `pbip`, …). */
  previousFormat: string
  /** The revision saved. */
  revision: number
  /** Whether the document has edits after the save (always `false`). */
  dirty: boolean
  /**
   * What the new project does not carry over (imported data, a local
   * data cache).
   */
  warnings: string[]
}

export interface DocumentSaveAsParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * The new project folder (created if missing; must be empty unless
   * `overwrite`).
   */
  outDir: string
  /**
   * Write into a non-empty folder (files with the same paths are
   * replaced, others kept).
   */
  overwrite?: boolean
}

export interface DocumentSaveOut {
  /** The project folder. */
  projectDir: string
  /** Files written, relative to the project folder. */
  written: string[]
  /** Files deleted (e.g. the `.tmdl` file of a renamed table). */
  deleted: string[]
  /**
   * Files changed on disk since the open or last save (only with
   * `overwrite`).
   */
  overwritten: FileChangeOut[]
  /** The revision saved. */
  revision: number
  /** Whether the document has edits after the save (always `false`). */
  dirty: boolean
}

export interface DocumentSaveParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * Save even if project files changed on disk since the open or last
   * save: files DashCraft writes get the document's version, other
   * files are kept. Without it such a save fails with `conflict`.
   */
  overwrite?: boolean
}

/** What `canvas.drill` does. */
export type DrillActionParam = 'down' | 'up' | 'next' | 'expand'

/**
 * The drill levels of a visual (an axis, or a matrix's rows, with two or
 * more fields) and what `canvas.drill` can do with them.
 */
export interface DrillOut {
  /** The data role whose fields are the levels (`Category`, `Rows`, …). */
  role: string
  /** Level display names, top first. */
  levels: string[]
  /** First shown level (0-based). */
  first: number
  /** Last shown level (above `first`: expanded). */
  last: number
  /** The drilled values, `Level = value`, top first. */
  path: string[]
  canDrillUp: boolean
  /** A level below the shown ones exists (down, next, expand). */
  canDrillDown: boolean
}

/** A drillthrough page a data point can go to. */
export interface DrillthroughTargetOut {
  /** Internal page name. */
  page: string
  displayName: string
  /** The page's drillthrough fields (`Table[Column]`). */
  fields: string[]
  /** "Keep all filters": the source's filter context goes along. */
  keepAllFilters: boolean
  /**
   * The report of the page, when it is another report (cross-report
   * drillthrough).
   */
  report?: string | null
}

/** Result of `canvas.drillthroughTargets`. */
export interface DrillthroughTargetsOut {
  /**
   * Pages whose drillthrough fields the data point all has, in page
   * order; empty for other hits.
   */
  targets: DrillthroughTargetOut[]
}

/** One reversible edit accepted by `doc.applyEdits`. */
export type EditOperation = {
  type: 'setMeasureExpression'
  measureId: number
  expression: string
} | {
  type: 'setDescription'
  objectId: number
  /** `null` clears the description. */
  text?: string | null
} | {
  type: 'renameObject'
  objectId?: number | null
  table?: string | null
  column?: string | null
  measure?: string | null
  expression?: string | null
  newName: string
} | {
  type: 'setVisualPosition'
  report?: string | null
  page?: string | null
  visual: string
  x?: number | null
  y?: number | null
  width?: number | null
  height?: number | null
} | {
  type: 'createMeasure'
  table: string
  name: string
  expression: string
  formatString?: string | null
  displayFolder?: string | null
  description?: string | null
  isHidden?: boolean
} | {
  type: 'updateMeasure'
  measureId?: number | null
  table?: string | null
  measure?: string | null
  expression?: string | null
  formatString?: string | null
  format?: FormatSpec | null
  formatStringDefinition?: string | null
  displayFolder?: string | null
  description?: string | null
  isHidden?: boolean | null
} | {
  type: 'deleteMeasure'
  measureId?: number | null
  table?: string | null
  measure?: string | null
} | {
  type: 'moveMeasure'
  measureId?: number | null
  table?: string | null
  measure?: string | null
  homeTable: string
} | {
  type: 'createRelationship'
  from: ColumnParam
  to: ColumnParam
  fromCardinality?: CardinalityParam | null
  toCardinality?: CardinalityParam | null
  crossFilteringBehavior?: CrossFilterParam | null
  securityFilteringBehavior?: SecurityFilterParam | null
  isActive?: boolean | null
  name?: string | null
} | {
  type: 'updateRelationship'
  relationshipId?: number | null
  name?: string | null
  fromCardinality?: CardinalityParam | null
  toCardinality?: CardinalityParam | null
  crossFilteringBehavior?: CrossFilterParam | null
  securityFilteringBehavior?: SecurityFilterParam | null
  isActive?: boolean | null
} | {
  type: 'deleteRelationship'
  relationshipId?: number | null
  name?: string | null
} | {
  type: 'createColumn'
  table: string
  name: string
  expression: string
  dataType?: DataTypeParam | null
  formatString?: string | null
  displayFolder?: string | null
  description?: string | null
  isHidden?: boolean
} | {
  type: 'updateColumn'
  columnId?: number | null
  table?: string | null
  column?: string | null
  expression?: string | null
  dataType?: DataTypeParam | null
  formatString?: string | null
  format?: FormatSpec | null
  displayFolder?: string | null
  description?: string | null
  isHidden?: boolean | null
  sortByColumn?: SortByParam | null
  summarizeBy?: SummarizeByParam | null
  dataCategory?: DataCategoryParam | null
  isKey?: boolean | null
} | {
  type: 'deleteColumn'
  columnId?: number | null
  table?: string | null
  column?: string | null
  cascade?: boolean
} | {
  type: 'createTable'
  name: string
  expression: string
  description?: string | null
  isHidden?: boolean
} | {
  type: 'updateTable'
  tableId?: number | null
  table?: string | null
  expression?: string | null
  description?: string | null
  isHidden?: boolean | null
} | {
  type: 'deleteTable'
  tableId?: number | null
  table?: string | null
} | {
  type: 'createHierarchy'
  table: string
  name: string
  levels: LevelParam[]
  displayFolder?: string | null
  description?: string | null
  isHidden?: boolean
} | {
  type: 'deleteHierarchy'
  hierarchyId?: number | null
  table?: string | null
  hierarchy?: string | null
} | {
  type: 'updateHierarchy'
  hierarchyId?: number | null
  table?: string | null
  hierarchy?: string | null
  name?: string | null
  description?: string | null
  displayFolder?: string | null
  isHidden?: boolean | null
  levels?: UpdateLevelParam[] | null
}

/** [`CapabilityLimits`] with the defaults applied. */
export interface EffectiveLimits {
  maxTokens: number
  temperature: number
  timeoutSecs: number
  maxInputChars: number
}

/** A column of an Enter-data table. */
export interface EnterDataColumnOut {
  /**
   * The model column (absent when the model has no column for this
   * query column).
   */
  columnId?: number | null
  /** The column name in the query (and the dialog). */
  name: string
  /** The model column's name when it was renamed in the model. */
  modelName?: string | null
  dataType: EnterDataTypeParam
}

/** A column of the table being entered. */
export interface EnterDataColumnParam {
  /** The column name (unique, case-insensitive). */
  name: string
  /**
   * The column type; absent: detected from the values as Desktop does
   * (whole number, decimal number, percentage, true/false, date,
   * date/time, else text).
   */
  dataType?: EnterDataTypeParam | null
}

/** Result of `model.enterData.get`. */
export interface EnterDataGetOut {
  tableId: number
  name: string
  /**
   * `false` when the table was not created with Enter data (`columns`
   * and `rows` are then empty).
   */
  enterData: boolean
  columns: EnterDataColumnOut[]
  /** The rows as stored: one value per column, as text (`null`: blank). */
  rows: Array<Array<string | null>>
}

/** Result of `model.enterData` and `model.enterData.update`. */
export interface EnterDataOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The table (its query evaluated) and the calculated tables and
   * columns the edit recomputed, in order (absent when none).
   */
  recalculated?: RecalculatedOut[]
  tableId: number
  name: string
  /** The query's columns with their types and model columns. */
  columns: EnterDataColumnOut[]
  /** The number of rows. */
  rows: number
  /** `model.enterData.update`: model columns added (absent when none). */
  addedColumns?: string[]
  /**
   * `model.enterData.update`: model columns removed with their query
   * column (absent when none).
   */
  removedColumns?: string[]
  /**
   * `model.enterData.update`: what refers to a removed column and is now
   * broken (DAX, report fields; absent when none).
   */
  dependents?: DependentOut[]
}

export interface EnterDataParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * The table name: not used by another table or M query (shared
   * expressions and query tables share one namespace).
   */
  name: string
  /** The columns, in order (at least one). */
  columns: EnterDataColumnParam[]
  /** The rows: one value per column, as text (`null`: blank). */
  rows?: Array<Array<string | null>>
  description?: string | null
}

/**
 * The type of an Enter-data column, as Power BI Desktop's Create Table
 * dialog sets it (the `Changed Type` step).
 */
export type EnterDataTypeParam = 'text' | 'wholeNumber' | 'decimalNumber' | 'fixedDecimalNumber' | 'percentage' | 'dateTime' | 'date' | 'time' | 'trueFalse'

export interface EvaluateMeasureOut {
  /** Semantic document revision captured with the query engine snapshot. */
  documentRevision: number
  measure: MeasureValueOut
  /** The filters applied, and those that could not be. */
  filters: FilterSpecOut
}

export interface EvaluateMeasureParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** `Name`, `[Name]` or `Table[Name]`. */
  measure: string
  /** Apply this report's report-level filters. */
  report?: string | null
  /** Also apply this page's filters (of `report`, default the first). */
  page?: string | null
  /** Extra column filters (AND). */
  filters?: ColumnFilterParam[]
}

/** One example of a command. */
export interface ExampleInfo {
  title: string
  /** Example parameters. */
  params: JsonValue
}

export interface ExplainMeasureOut {
  measure: string
  table: string
  /** The measure's DAX. */
  expression: string
  formatString?: string | null
  /** One or two sentences. */
  summary: string
  /** The explanation (Markdown). */
  explanation: string
  /** Filter context and context-transition notes. */
  filterContext: string[]
  /** The model's note per dependency. */
  dependencies: DependencyNote[]
  caveats: string[]
  /** What the measure references (computed locally). */
  references: MeasureReferences
  /** Everything above as one Markdown document. */
  markdown: string
  call: CallInfo
}

export interface ExplainMeasureParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** `Name`, `[Name]` or `Table[Name]`. */
  measure: string
  /** The measure's table (when names repeat). */
  table?: string | null
  /** Provider id (default: the default provider). */
  provider?: string | null
}

/** An object under a Model explorer item. */
export interface ExplorerChildOut {
  /**
   * The object's id (absent for objects without one: calculation
   * items).
   */
  id?: number | null
  name: string
  /**
   * `column`, `measure`, `hierarchy`, `calculationItem`,
   * `tablePermission`.
   */
  kind: string
  hidden?: boolean
}

/** An item of a Model explorer section. */
export interface ExplorerItemOut {
  id?: number | null
  name: string
  /**
   * `table`, `calculationGroup`, `culture`, `expression`, `parameter`,
   * `function`, `measure`, `perspective`, `relationship`, `role`.
   */
  kind: string
  hidden?: boolean
  /**
   * A short description: a measure's table, a relationship's
   * cardinality and cross-filter direction, an expression's kind, a
   * function's parameters.
   */
  detail?: string | null
  children?: ExplorerChildOut[]
}

/** A section of the Model explorer. */
export interface ExplorerSectionOut {
  /**
   * `calculationGroups`, `cultures`, `expressions`, `functions`,
   * `measures`, `perspectives`, `relationships`, `roles`, `tables`.
   */
  kind: string
  label: string
  items: ExplorerItemOut[]
}

export interface ExportModelOut {
  format: ModelFormat
  /** The written file. */
  path?: string | null
  /** Size of the documentation. */
  bytes: number
  /** The model doc (inline JSON; shape in docs/CLI.md, `export --model`). */
  json?: JsonValue
  /** The data dictionary (inline Markdown). */
  markdown?: string | null
}

export interface ExportModelParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  format: ModelFormat
  /** Write to this file; without it the documentation is returned inline. */
  path?: string | null
  /** Include DAX and M (default `true`). */
  includeExpressions?: boolean | null
  /** Include hidden objects (default `true`). */
  includeHidden?: boolean | null
  /** Markdown title (default: the file or project name). */
  title?: string | null
  /** Replace an existing file. */
  overwrite?: boolean
}

/** Result of `export.pdf`. */
export interface ExportPdfOut {
  /** No visual failed and local data loaded cleanly. */
  ok: boolean
  report: string
  pageCount: number
  pages: ExportPdfPageOut[]
  /** The PDF document, base64-encoded (inline exports without `outputPath`). */
  pdfBase64?: string | null
  /** The written file (when `outputPath` is given). */
  outputPath?: string | null
  /** Size of the PDF document in bytes. */
  bytes: number
  /** Data refresh counts for the document's semantic model. */
  data?: RefreshCounts | null
  /** Total query, render, and PDF encoding wall time. */
  durationMs: number
}

/** Per-page summary in [`ExportPdfOut`]. */
export interface ExportPdfPageOut {
  page: RenderedPageInfo
  summary: VisualCounts
  visuals: VisualStatusOut[]
  slicers: SlicerOut[]
  durationMs: number
}

/** Parameters for `export.pdf`. */
export interface ExportPdfParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /**
   * Pages to export (internal name, display name, 1-based index, or unique part of display name).
   * Default: the active page (unless `allPages` is true).
   */
  pages?: string[]
  /** Export every page of the report in order (cannot be combined with `pages`). */
  allPages?: boolean
  /** Slicer selections replacing the saved ones on each matching page. */
  slicers?: SlicerParam[]
  /** Write the PDF to this file instead of returning it inline as base64. */
  outputPath?: string | null
  /** Replace an existing `outputPath`. */
  overwrite?: boolean
}

export interface ExportTableOut {
  /** Table name (model spelling). */
  table: string
  format: TableFormat
  path: string
  /** Data rows (without a CSV header). */
  rows: number
  columns: number
  /** File size. */
  bytes: number
}

export interface ExportTableParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Table name (case-insensitive). */
  table: string
  format: TableFormat
  /** The output file. */
  path: string
  /**
   * CSV: values formatted with each column's format string (as Power BI
   * shows them) instead of raw values.
   */
  formatted?: boolean
  /**
   * CSV: prefix text cells starting with `=`, `+`, `-`, `@`, TAB or CR
   * with `'` (spreadsheet formula-injection guard).
   */
  excelSafe?: boolean
  /** CSV: start with a UTF-8 BOM. */
  bom?: boolean
  /** CSV: field delimiter (default `,`). */
  delimiter?: string | null
  /** Parquet: compression (default `zstd`). */
  compression?: CompressionParam
  /** Replace an existing file. */
  overwrite?: boolean
}

export interface ExportVisualDataOut {
  mode: VisualDataMode
  /** Column headers. */
  columns: string[]
  /** Data rows (without the header). */
  rows: number
  /** The rows were cut at the row limit (30 000). */
  truncated: boolean
  /** Filters not applied, columns left out. */
  warnings: string[]
  /** The written file. */
  path?: string | null
  /** The CSV, when no `path` was given. */
  csv?: string | null
}

export interface ExportVisualDataParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /** The visual's name. */
  visual: string
  mode?: VisualDataMode
  /** The CSV file to write; absent: the CSV is returned inline. */
  path?: string | null
  /** Values formatted as the visual shows them instead of raw values. */
  formatted?: boolean
  /**
   * Prefix text cells starting with `=`, `+`, `-`, `@`, TAB or CR with
   * `'` (spreadsheet formula-injection guard).
   */
  excelSafe?: boolean
  /** Replace an existing file. */
  overwrite?: boolean
}

export interface ExpressionOut {
  name: string
  /** `m` or `dax`. */
  kind: string
  /** Power Query parameter (`IsParameterQuery=true`). */
  isParameter: boolean
  /** Parameter type from the metadata record (`Text`, `Number`, …). */
  parameterType?: string | null
  description?: string | null
  queryGroup?: string | null
  /**
   * Expression text without the `meta [...]` record; for parameters the
   * value (omitted with `--no-expressions`).
   */
  expression?: string | null
}

/** A field bound to a visual data role. */
export interface FieldOut {
  /** Data role, e.g. `Values`, `Category`, `Y`. */
  role: string
  /**
   * `column`, `measure`, `aggregation`, `hierarchyLevel`, `literal` or
   * `unknown`.
   */
  kind: string
  /** Table (for aggregations, of the aggregated field). */
  table?: string | null
  /** Column, measure or hierarchy-level name. */
  name?: string | null
  /**
   * `aggregation`: `sum`, `avg`, `distinctCount`, `min`, `max`,
   * `countNonNull`, … (or the PBIR code as text).
   */
  aggregation?: string | null
  /** `hierarchyLevel`: the hierarchy name. */
  hierarchy?: string | null
  /**
   * DAX-style reference, e.g. `'Web Sessions'[Device]`,
   * `Sum(Orders[Quantity])`.
   */
  ref: string
  queryRef: string
  nativeQueryRef?: string | null
  /** User-renamed label shown instead of the field name. */
  displayName?: string | null
}

/** Result of a field-parameter edit. */
export interface FieldParameterEditOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The calculated tables and columns the edit recomputed over the
   * loaded data, in order (absent when none).
   */
  recalculated?: RecalculatedOut[]
  /** The field parameter after the edit. */
  parameter: FieldParameterOut
}

/** A field of a field parameter. */
export interface FieldParameterFieldOut {
  /** The name shown in slicers and visuals. */
  displayName: string
  /** The measure's home table or the column's table. */
  table: string
  /** The measure or column name. */
  field: string
  /** `measure` or `column`; absent when the model has no such field. */
  kind?: string | null
  /** The sort order (0, 1, … for parameters made here). */
  order: number
}

/** A field of a field parameter to create or set. */
export interface FieldParameterFieldParam {
  /**
   * The measure's or column's table (optional for a measure: measure
   * names are unique in the model).
   */
  table?: string | null
  /** The measure or column name. */
  field: string
  /**
   * The name shown in slicers and visuals (default: the field's name);
   * unique in the parameter.
   */
  displayName?: string | null
}

/** A field parameter: its table, columns and fields. */
export interface FieldParameterOut {
  tableId: number
  /** The table's name. */
  name: string
  description?: string | null
  /** The display column (the one to put on visuals and slicers). */
  displayColumn: string
  /** The hidden column holding the fields' `NAMEOF` references. */
  fieldsColumn: string
  /** The hidden order column (absent when the table has none). */
  orderColumn?: string | null
  /** The fields in order. */
  fields: FieldParameterFieldOut[]
}

export interface FieldParameterTargetParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The table's id (instead of `table`). */
  tableId?: number | null
  /** The field parameter's table name. */
  table?: string | null
}

/** A field reference (column, measure, aggregation, hierarchy level, …). */
export interface FieldRefOut {
  /**
   * `column`, `measure`, `aggregation`, `hierarchyLevel`, `literal` or
   * `unknown`.
   */
  kind: string
  /** Table (for aggregations, of the aggregated field). */
  table?: string | null
  /** Column, measure or hierarchy-level name. */
  name?: string | null
  /**
   * `aggregation`: `sum`, `avg`, `distinctCount`, `min`, `max`,
   * `countNonNull`, … (or the PBIR code as text).
   */
  aggregation?: string | null
  /** `hierarchyLevel`: the hierarchy name. */
  hierarchy?: string | null
  /**
   * DAX-style reference, e.g. `'Web Sessions'[Device]`,
   * `Sum(Orders[Quantity])`.
   */
  ref: string
}

/** How a project file changed on disk. */
export type FileChangeKind = 'added' | 'modified' | 'removed'

/** A project file changed on disk by another program. */
export interface FileChangeOut {
  /** Path relative to the project folder. */
  path: string
  change: FileChangeKind
}

export interface FilterOut {
  name: string
  displayName?: string | null
  /** Filter type: `Categorical`, `Advanced`, `TopN`, `RelativeDate`, … */
  kind: string
  /** The field shown in the filter pane. */
  field?: FieldRefOut | null
  /**
   * Condition summary, e.g. `Stores[Channel] IN ('Retail')`;
   * omitted when the filter card is not filtering.
   */
  condition?: string | null
  isHiddenInViewMode: boolean
  isLockedInViewMode: boolean
  howCreated?: string | null
}

/** One rule of the simple filter builder: `column operator values`. */
export interface FilterRuleParam {
  /** A column of the filtered table. */
  column: string
  operator: RuleOperator
  /**
   * The values compared with, typed by the column's data type: numbers
   * (or numeric text) for numeric columns, booleans (or `"true"`/`"false"`)
   * for true/false columns, dates as text `YYYY-MM-DD` (optionally with a
   * time, `YYYY-MM-DDTHH:MM:SS`; compiled to `DATE(…)` and `TIME(…)`) for
   * date/time columns, text otherwise and for `contains`. None for
   * `isBlank`/`isNotBlank`, one or more for `in`/`notIn`, else one. A
   * value that does not fit the column is refused.
   */
  values?: RuleValue[]
}

/** A filter specification: column filters (AND) plus what was not applied. */
export interface FilterSpecOut {
  filters: ColumnFilterOut[]
  unsupported: UnsupportedFilterOut[]
}

/** One finding. */
export interface FindingOut {
  /** Rule id, e.g. `LINT002` (see `crates/pbi-core/src/lint/RULES.md`). */
  rule: string
  /** `error`, `warning` or `info`. */
  severity: string
  message: string
  /** Source file (container-relative) plus JSON pointer or line. */
  origin?: OriginOut | null
  /**
   * The offending object's id (visual, measure, relationship, …), as in
   * `model.dependencies` and the edit commands.
   */
  object?: number | null
  /** A fix hint. */
  suggestion?: string | null
}

/** A visual in focus mode. */
export interface FocusOut {
  visual: string
  /**
   * Its data is shown as a table below it (the table is the visual
   * named `<visual>~table`).
   */
  showAsTable: boolean
}

/** Result of `report.visual.formatCatalog`. */
export interface FormatCatalogOut {
  visualType: string
  /** The visual (absent when only `visualType` was given). */
  visual?: string | null
  /** `false` for visual types outside this slice (no properties). */
  supported: boolean
  /** Font families drawn with a matching bundled font. */
  fonts: string[]
  /** Theme color swatches (ids for `{"themeColor": id}`). */
  themeColors: ThemeColorOut[]
  properties: FormatPropertyOut[]
}

export interface FormatCatalogParams {
  /** The document; required with `visual`. */
  docId?: string | null
  report?: string | null
  page?: string | null
  /**
   * The visual's name: adds its values, the effective values and the
   * report theme's colors.
   */
  visual?: string | null
  /** A PBIR visual type, when no visual is given. */
  visualType?: string | null
}

export interface FormatDescribeParams {
  /** A format string to read back into the controls. */
  formatString?: string | null
  /** Its `PBI_FormatHint` annotation (`{"currencyCulture":"de-DE"}`). */
  formatHint?: string | null
  /** Controls to build the format string of (instead of `formatString`). */
  format?: FormatSpec | null
}

/** A format read back into Desktop's controls. */
export interface FormatDescription {
  kind: FormatKind
  /**
   * Decimal places of a number format; absent for `general`, `dateTime`
   * and `custom`, and for a currency with Desktop's automatic decimals
   * (`#,0.###############`).
   */
  decimals?: number | null
  /** Whether a number format has the thousands separator. */
  thousands: boolean
  /** The culture of a currency format. */
  currency?: string | null
  /** The format string (absent for no format string). */
  formatString?: string | null
  /** The `PBI_FormatHint` annotation's JSON. */
  formatHint?: string | null
}

/** Result of `report.visual.setProperty` and `report.visual.resetProperty`. */
export interface FormatEditOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  page: string
  visual: string
  /** `object.property`. */
  id: string
  /** The value set on the visual now (absent after a reset). */
  value?: JsonValue
}

/** A preset of Desktop's Format dropdown. */
export type FormatKind = 'general' | 'wholeNumber' | 'decimalNumber' | 'currency' | 'percentage' | 'scientific' | 'dateTime' | 'custom'

/** A preset of the Format dropdown. */
export interface FormatKindOut {
  kind: FormatKind
  /** Desktop's name (`Whole number`). */
  label: string
  /** The column data types it applies to (measures take every kind). */
  dataTypes: string[]
}

/** One choice of an enumeration property. */
export interface FormatOptionOut {
  /** The value to pass to `report.visual.setProperty` (text or number). */
  value: JsonValue
  label: string
}

/**
 * One formatting property of `report.visual.formatCatalog`.
 * 
 * Values are JSON: booleans, numbers, text, and colors as `"#RRGGBB"` or
 * `{"themeColor": id, "percent": p}` (id `0` white, `1` black, `2`–`9`
 * the theme's first data colors; percent −1 to 1 darkens or lightens).
 */
export interface FormatPropertyOut {
  /** `object.property`. */
  id: string
  /** `visual` or `general` (Format pane tab). */
  tab: string
  /** Section shown in the pane (`Title`, `Legend`, `Y-axis`, …). */
  section: string
  object: string
  property: string
  label: string
  /** `objects` or `visualContainerObjects`. */
  scope: string
  /**
   * `bool`, `number`, `integer`, `text`, `color`, `fontSize`,
   * `fontFamily` or `enum`.
   */
  kind: string
  /** Choices of an `enum` property. */
  options?: FormatOptionOut[]
  min?: number | null
  max?: number | null
  /** `none` or `perMeasure` (then see `series`). */
  selector: string
  requires?: FormatRequiresOut | null
  /**
   * `implemented` (the renderer draws it) or `planned` (kept in the file,
   * not drawn yet).
   */
  status: string
  family: string
  /** Built-in default (absent: automatic, from the theme or the data). */
  default?: JsonValue
  /** The value set on the visual (absent: not set, the default applies). */
  value?: JsonValue
  /**
   * The visual sets the property in a form the pane does not edit (a
   * conditional-formatting expression): it is kept as it is.
   */
  unrecognized?: boolean
  /**
   * The value the renderer uses (the visual's, else the theme's, else the
   * built-in default; absent when automatic).
   */
  effective?: JsonValue
  /** A font family the renderer draws with a substitute. */
  fontWarning?: string | null
  /** `perMeasure` properties: one entry per measure of the visual. */
  series?: FormatSeriesOut[]
}

/** A property another one depends on (`show`, `showAxisTitle`, …). */
export interface FormatRequiresOut {
  property: string
  value: boolean
}

/** The value of a per-measure property for one measure of the visual. */
export interface FormatSeriesOut {
  /** The measure's label. */
  label: string
  /** The selector to pass to `setProperty` / `resetProperty`. */
  selector: JsonValue
  /** The value set on the visual, if any (see `FormatPropertyOut.value`). */
  value?: JsonValue
}

/** A format chosen with Desktop's Formatting controls. */
export interface FormatSpec {
  kind: FormatKind
  /**
   * Decimal places (0–15) of `decimalNumber`, `currency`, `percentage`
   * and `scientific`; 2 when absent.
   */
  decimals?: number | null
  /**
   * The thousands separator of `wholeNumber`, `decimalNumber`, `currency`
   * and `percentage`; on for `currency` and off otherwise when absent.
   */
  thousands?: boolean | null
  /**
   * The currency's culture (`en-US`, `de-DE`, …; `model.format.catalog`
   * lists them); `en-US` when absent.
   */
  currency?: string | null
  /** The format string of `dateTime` and `custom`. */
  formatString?: string | null
}

export interface FunctionCreateParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * The function name: a letter or `_` first, then letters, digits, `_`
   * or `.` (`Sales.Net`); not used by another function or a DAX
   * function.
   */
  name: string
  /** The definition, `(params) => body`, e.g. `(amount) => amount * 0.9`. */
  expression: string
  description?: string | null
}

export interface FunctionDeleteParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The function to delete (its name, case-insensitive). */
  function: string
  /** List what calls the function without deleting it. */
  dryRun?: boolean
}

/** Result of a function edit. */
export interface FunctionEditOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The calculated tables and columns the edit recomputed over the
   * loaded data, in order (absent when none); a failed one has no values
   * until an edit or a refresh computes it again.
   */
  recalculated?: RecalculatedOut[]
  /** The function after the edit (absent after `model.function.delete`). */
  function?: FunctionOut | null
  /** `model.function.delete` with `dryRun`: nothing was changed. */
  dryRun?: boolean
  /**
   * After a delete or a rename: the DAX that calls the function by its
   * old name and fails until it is changed (absent when none).
   */
  dependents?: DependentOut[]
  /**
   * Problems that did not stop the edit: a definition that does not
   * parse, callers that cannot be confirmed (absent when none).
   */
  warnings?: string[]
}

/** A user-defined function of the model. */
export interface FunctionOut {
  /** Its object id. */
  id: number
  name: string
  /** The definition, `(params) => body`. */
  expression: string
  description?: string | null
  isHidden?: boolean
  /** Its parameters in order (empty when the definition does not parse). */
  parameters: FunctionParamOut[]
}

/** A parameter of a model function. */
export interface FunctionParamOut {
  name: string
  /**
   * The type hint as written, e.g. `SCALAR NUMERIC VAL` (absent when
   * none).
   */
  typeHint?: string | null
}

export interface FunctionUpdateParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The function to change (its name, case-insensitive). */
  function: string
  /**
   * A new name, not used by another function (rename). DAX that calls
   * the old name is not rewritten; it is listed in `dependents`.
   */
  name?: string | null
  /** A new definition, `(params) => body`. */
  expression?: string | null
  /** The description (`null` or empty clears it). */
  description?: string | null
}

export interface GenerateMeasureOut {
  /** Suggested measure name. */
  name: string
  /** Suggested home table. */
  table: string
  /** The DAX expression. */
  expression: string
  formatString?: string | null
  /** How it works (Markdown). */
  explanation: string
  assumptions: string[]
  /** The expression parses as DAX. */
  parsed: boolean
  /** Parse errors and unknown references. */
  diagnostics: SuggestionDiagnostic[]
  /** With `evaluate`: the value (unfiltered). */
  value?: SuggestionValue | null
  /** Always `false`: suggestions are never written to the model. */
  applied: boolean
  call: CallInfo
}

export interface GenerateMeasureParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** What the measure should compute (at most 4000 characters). */
  prompt: string
  /** Home table of the new measure. */
  table?: string | null
  /** Provider id (default: the default provider). */
  provider?: string | null
  /**
   * Evaluate the suggestion locally (unfiltered) when it parses; loads the
   * data on first use. Nothing is written to the model.
   */
  evaluate?: boolean
  /**
   * Include this many rows of `table` (needs `sampleRows` in the settings
   * and a `sample` consent).
   */
  sampleRows?: number | null
}

export interface GetEnterDataParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The table's id (instead of `table`). */
  tableId?: number | null
  /** The table's name. */
  table?: string | null
}

export interface GetGroupParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The column's id (instead of `table` and `column`). */
  columnId?: number | null
  /** The column's table. */
  table?: string | null
  /** A group column (to edit it) or the column to group. */
  column?: string | null
  /** The most distinct values to return (default and maximum 1000). */
  limit?: number | null
}

/** A group column's definition. */
export interface GroupDefinitionOut {
  /** `list` (groups of values) or `bins`. */
  kind: string
  /** The grouped column (same table). */
  sourceColumn: string
  /** `list`: the groups in order. */
  groups?: GroupParam[]
  /**
   * `list`: the name of the group of the other values (absent: they keep
   * their own value).
   */
  other?: string | null
  /** `bins`: the size of a bin, in `unit`. */
  binSize?: number | null
  /** `bins`: the unit of the size. */
  unit?: BinUnitParam | null
  /**
   * `bins` by count: the number of bins asked for (the size was computed
   * from the values when the bins were defined).
   */
  binCount?: number | null
}

/** Result of `model.group.get`. */
export interface GroupGetOut {
  columnId: number
  table: string
  name: string
  /**
   * Whether the column is a group or bin column (then `definition` is
   * set and the values are its grouped column's).
   */
  isGroup: boolean
  definition?: GroupDefinitionOut | null
  /** The column grouped: the group's grouped column, else the column. */
  sourceColumn: string
  /**
   * The grouped column's type (`string`, `int64`, `double`, `decimal`,
   * `dateTime`, `boolean`).
   */
  sourceDataType: string
  /** Whether the grouped column can have bins (numbers and dates). */
  canBin: boolean
  /**
   * Whether the column's data is loaded (`values`, `min`, `max` and
   * the suggested bin size need it).
   */
  loaded: boolean
  /**
   * The grouped column's distinct values, sorted (BLANK first, as
   * `null`).
   */
  values: JsonValue[]
  /** Whether there are more distinct values than `values` holds. */
  truncated: boolean
  min: JsonValue
  max: JsonValue
  /**
   * The bin size (in `suggestedUnit`) that splits the values into about
   * ten bins (bins only, with loaded data).
   */
  suggestedBinSize?: number | null
  suggestedUnit?: BinUnitParam | null
}

/** Result of `model.group.create` and `model.group.update`. */
export interface GroupOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The group column and what depends on it, recomputed over the loaded
   * data (absent when none).
   */
  recalculated?: RecalculatedOut[]
  columnId: number
  table: string
  name: string
  /** `string` (list groups), `int64`, `double` or `dateTime` (bins). */
  dataType: string
  /** The DAX expression of the group column. */
  expression: string
  definition: GroupDefinitionOut
}

/** One list group: its name and the values of the grouped column it holds. */
export interface GroupParam {
  /** The group's name (a value of the group column). */
  name: string
  /**
   * Values of the grouped column: `null` is BLANK; strings for text
   * columns, numbers for numeric columns, `YYYY-MM-DD[Thh:mm:ss]` for
   * dates and true/false for true/false columns.
   */
  values: JsonValue[]
}

/** One header of a preview. */
export interface HeaderPreview {
  name: string
  /** The value, with keys replaced by `[redacted]`. */
  value: string
}

/** Tables, columns and measures object-level security hides under a view. */
export interface HiddenObjectsOut {
  /** Hidden tables (with their columns, measures and hierarchies). */
  tables: string[]
  /** Hidden columns of visible tables. */
  columns: ObjectRefOut[]
  /** Measures of visible tables that read a hidden table or column. */
  measures: ObjectRefOut[]
}

/** Result of `model.hierarchy.create`. */
export interface HierarchyCreateOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  hierarchyId: number
  table: string
  name: string
  /** The levels' ids, top level first. */
  levelIds: number[]
}

export interface HierarchyOut {
  name: string
  isHidden: boolean
  description?: string | null
  displayFolder?: string | null
  levels: LevelOut[]
}

/** A hit region: the `data-hit` id of an SVG group and its bounding box. */
export interface HitRegionOut {
  /** Hit id, e.g. `<visual>|slicerItem|2`; pass it to `canvas.click`. */
  id: string
  rect: RectOut
}

/** An [`HttpRequest`] with its secrets redacted (`ai.preview`). */
export interface HttpPreview {
  method: string
  url: string
  headers: HeaderPreview[]
  /** The exact JSON body. */
  body: JsonValue
  /** Size of the body as sent, in bytes. */
  bodyBytes: number
}

/** Root object of `inspect --json`. */
export interface Inspect {
  schemaVersion: number
  source: SourceOut
  modelStatus: ModelStatusOut
  /** The document's semantic model; `null` if none is available locally. */
  model: ModelOut | null
  /** Other semantic models of a multi-model project. */
  extraModels: ModelOut[]
  reports: ReportOut[]
  diagnostics: DiagnosticOut[]
  counts: Counts
  /** VertiPaq Analyzer statistics (`.vpax`). */
  vpaxStats?: VpaxStatsOut | null
  /** Paginated report outline (`.rdl`). */
  paginatedReport?: PaginatedReportOut | null
  /** Power Query details (`.pq`, `.pqt`, dataflows). */
  mashup?: MashupOut | null
  /** Custom visual metadata (`.pbiviz`; never executed). */
  customVisual?: CustomVisualOut | null
  /** Custom connector listing (`.mez`/`.pqx`; never executed). */
  connector?: ConnectorOut | null
}

/** A rule file entry that is not a usable rule. */
export interface InvalidRuleOut {
  /** The rule file. */
  source: string
  /** 0-based position in the file's rule list. */
  index: number
  reason: string
}

/**
 * Structure found while detecting (paths relative to the input folder,
 * the `.pbip` folder or the archive root).
 */
export interface ItemsOut {
  pbipFile?: string | null
  semanticModels: ModelItemOut[]
  reports: ReportItemOut[]
  otherItems: OtherItemOut[]
}

/** Where an API key came from. */
export type KeySource = 'notRequired' | 'keychain' | 'environment' | 'missing'

/** Which side of the thresholds is good. */
export type KpiDirection = 'higherIsBetter' | 'lowerIsBetter'

/** Result of `model.measure.kpi.get`. */
export interface KpiGetOut {
  measureId: number
  table: string
  name: string
  /** The KPI (absent when the measure has none). */
  kpi?: KpiOut | null
  /** The known status graphics. */
  statusGraphics: string[]
}

/** Parameters naming a measure. */
export interface KpiGetParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The measure's id (instead of `table` and `measure`). */
  measureId?: number | null
  /** The measure's table. */
  table?: string | null
  /** The measure's name. */
  measure?: string | null
}

/** A measure's KPI. */
export interface KpiOut {
  description?: string | null
  /** DAX of the target. */
  targetExpression?: string | null
  /** The target's measure when the target is one. */
  targetMeasure?: string | null
  /** The target's value when the target is a number. */
  targetValue?: number | null
  targetFormatString?: string | null
  targetDescription?: string | null
  statusExpression?: string | null
  /**
   * The thresholds when the status expression is the one DashCraft
   * writes for them.
   */
  statusThresholds?: KpiThresholdsOut | null
  statusGraphic?: string | null
  statusDescription?: string | null
  trendExpression?: string | null
  trendGraphic?: string | null
  trendDescription?: string | null
}

/** Result of `model.measure.kpi.set`. */
export interface KpiSetOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  measureId: number
  table: string
  name: string
  /** The KPI after the edit (absent when removed). */
  kpi?: KpiOut | null
  /** Problems that do not stop the edit (DAX that does not parse). */
  warnings: string[]
}

export interface KpiSetParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The measure's id (instead of `table` and `measure`). */
  measureId?: number | null
  /** The measure's table. */
  table?: string | null
  /** The measure's name. */
  measure?: string | null
  /** Remove the KPI (no other parameter). */
  remove?: boolean
  target?: KpiTargetParam | null
  /** The target's format string. */
  targetFormatString?: string | null
  status?: KpiStatusParam | null
  trend?: KpiTrendParam | null
  description?: string | null
  targetDescription?: string | null
  statusDescription?: string | null
  trendDescription?: string | null
}

/**
 * The KPI's status: a DAX `expression` returning -1, 0 or 1, or
 * `thresholds` that DashCraft writes the expression of.
 */
export interface KpiStatusParam {
  /**
   * The status graphic (`Three Circles Colored` when absent;
   * `model.measure.kpi.get` lists the known ones).
   */
  graphic?: string | null
  /** DAX returning -1 (bad), 0 (neutral) or 1 (good). */
  expression?: string | null
  /**
   * `[low, high]`: the value-to-target ratio (the value itself without a
   * target) below `low` scores one end, from `high` the other.
   */
  thresholds?: number[] | null
  /** Which side of the thresholds is good (`higherIsBetter` when absent). */
  direction?: KpiDirection | null
}

/** The KPI's target: exactly one of `measure`, `value` and `expression`. */
export interface KpiTargetParam {
  /** A measure of the model. */
  measure?: string | null
  /** An absolute value. */
  value?: number | null
  /** A DAX expression. */
  expression?: string | null
}

/** A KPI's thresholds, read back from a status expression DashCraft wrote. */
export interface KpiThresholdsOut {
  low: number
  high: number
  direction: KpiDirection
}

/** The KPI's trend. */
export interface KpiTrendParam {
  /** The trend graphic (`Standard Arrow` when absent). */
  graphic?: string | null
  /** DAX returning -1, 0 or 1. */
  expression: string
}

export interface LevelOut {
  name: string
  column: string
}

/** A hierarchy level: a column of the hierarchy's table. */
export interface LevelParam {
  /** The level's column. */
  column: string
  /** The level name; the column name when omitted. */
  name?: string | null
}

/** The `lint --json` report (`schemaVersion` 1) plus `ok`. */
export interface LintOut {
  schemaVersion: number
  /** The document path as given. */
  path: string
  /** No finding at or above `deny` and no reader error. */
  ok: boolean
  summary: LintSummaryOut
  /** Findings sorted by file, location and rule. */
  findings: FindingOut[]
  /** Reader errors (checks that could not run). */
  readerErrors: DiagnosticOut[]
}

/** Counts per severity and rule. */
export interface LintSummaryOut {
  errors: number
  warnings: number
  infos: number
  /** Findings per rule id. */
  byRule: { [key: string]: number }
  /** Checks that were skipped and why. */
  notes?: string[]
}

/** A date column's local date table. */
export interface LocalDateTableOut {
  table: string
  column: string
  /** The hidden `LocalDateTable_<guid>` table. */
  localTable: string
  /** Its hierarchy the column's variation shows (`Date Hierarchy`). */
  hierarchy: string
  /** The hierarchy's levels, in order (`Year`, `Quarter`, `Month`, `Day`). */
  levels: string[]
  /** The `datePartOnly` relationship from the column to the table. */
  relationship?: string | null
}

export interface MCompleteOut {
  /** The document revision whose queries were used (with `docId`). */
  documentRevision?: number | null
  /**
   * Start of the text a chosen item replaces (the name being typed, a whole `#"…"` inside
   * one; the cursor when nothing is typed yet).
   */
  start: TextPositionOut
  /** End (exclusive) of the replaced text. */
  end: TextPositionOut
  /** The typed text the items match (`Sou`, `Changed` in `#"Changed`). */
  prefix: string
  /**
   * Best match first: the same name, then names that start with the prefix, then a word
   * that does, then names that contain it; among equals the text's names, then the model's,
   * then keywords and the library. Empty in a comment, text or number, where a step or field
   * name is written, and in `[…]` field access.
   */
  items: MCompletionItemOut[]
  /** More items matched than `maxItems`. */
  incomplete: boolean
}

export interface MCompleteParams {
  /**
   * Suggest this document's queries, parameters and tables (`d1`, …). Without it only the
   * text's own names, the library and keywords are suggested.
   */
  docId?: string | null
  /** The M text: a query or a section document. */
  text: string
  /** The cursor. */
  position: TextPositionIn
  /** Most items returned, best first (default 100, at most 1000). */
  maxItems?: number
}

/** One suggestion. */
export interface MCompletionItemOut {
  /** The name (`Changed Type`, `Table.AddColumn`, `#date`, `let`). */
  label: string
  kind: MNameKind
  /** The text that replaces `start`..`end`: the name as M writes it (`#"Changed Type"`). */
  insertText: string
  /**
   * A function's signature; otherwise `step`, `parameter (number)`, `query`,
   * `query parameter (Text)`, `table`, `type (number)`, `constant (number)`, `keyword`.
   */
  detail: string
  /** What a keyword or primitive type is, or the model's description. */
  description?: string | null
  /** Whether DashCraft evaluates the name. */
  supported: boolean
}

/** One problem in the text. */
export interface MDiagnosticOut {
  /**
   * `error` (Power BI Desktop rejects the query) or `warning` (valid M
   * that DashCraft cannot evaluate).
   */
  severity: string
  /**
   * `syntax`, `unknownName`, `argumentCount`, `unsupported` or
   * `extensionName`.
   */
  code: string
  /** Desktop's message for errors. */
  message: string
  /** Start of the text the problem covers. */
  start: TextPositionOut
  /** End (exclusive). */
  end: TextPositionOut
  /** A "did you mean …" correction of an unknown name. */
  suggestion?: string | null
}

export interface MDiagnosticsOut {
  /** The document revision whose names were used (with `docId`). */
  documentRevision?: number | null
  /** No errors (warnings allowed). */
  ok: boolean
  /** In source order, at most 1000. */
  diagnostics: MDiagnosticOut[]
}

export interface MDiagnosticsParams {
  /**
   * Check names against this document's queries and parameters (`d1`, …).
   * Without it, a plain name that is not in the standard library may be
   * another query and is not reported.
   */
  docId?: string | null
  /**
   * The M text: a query (`let … in …`, any expression) or a section
   * document (`section Section1; …`).
   */
  text: string
}

export interface MFormatOut {
  /**
   * The text parses (else `text` is the input unchanged and `diagnostic`
   * says why).
   */
  ok: boolean
  /** The formatted text: `\n` line breaks, no trailing line break. */
  text: string
  /** `text` differs from the input. */
  changed: boolean
  /** The syntax error when `ok` is false, with Power BI Desktop's message. */
  diagnostic?: MDiagnosticOut | null
}

export interface MFormatParams {
  /**
   * The M text: a query (`let … in …`, any expression) or a section
   * document (`section Section1; …`).
   */
  text: string
  /**
   * Preferred maximum line length in characters (default 100, at most
   * 10000). Only a single long token, comment or unbreakable run makes a
   * line longer.
   */
  maxWidth?: number
  /**
   * Spaces per indentation level (default 4, at most 16), or the width a
   * tab counts for with `useTabs`.
   */
  indentWidth?: number
  /** Indent with tabs instead of spaces. */
  useTabs?: boolean
}

/** The name under the cursor. */
export interface MHoverInfo {
  kind: MNameKind
  /** The name as M writes it (`#"Changed Type"`). */
  name: string
  /** Start of the hovered name in the text. */
  start: TextPositionOut
  /** End (exclusive). */
  end: TextPositionOut
  /** Everything below as Markdown (code in `powerquery` fences). */
  markdown: string
  /** A function's signature. */
  signature?: string | null
  /** A parameter's type, a library type's or constant's kind, a query parameter's type. */
  typeName?: string | null
  /** An optional function parameter. */
  optional?: boolean
  /** A library constant's value as an M literal. */
  value?: string | null
  /** The M text of a step, field, member or query (shortened past 2000 bytes). */
  expression?: string | null
  /** What a keyword or primitive type is, or the model's description. */
  description?: string | null
  /** Whether DashCraft evaluates the name. */
  supported: boolean
  /** Why DashCraft cannot evaluate it. */
  unsupported?: string | null
}

export interface MHoverOut {
  /** The document revision whose queries were used (with `docId`). */
  documentRevision?: number | null
  /** Absent when there is nothing to describe at the cursor. */
  hover?: MHoverInfo | null
}

export interface MHoverParams {
  /**
   * Describe this document's queries, parameters and tables (`d1`, …). Without it only the
   * text's own names, the library and keywords are described.
   */
  docId?: string | null
  /** The M text: a query or a section document. */
  text: string
  /** The cursor. */
  position: TextPositionIn
}

/** What an M name is. */
export type MNameKind = 'step' | 'parameter' | 'field' | 'member' | 'query' | 'queryParameter' | 'queryFunction' | 'table' | 'function' | 'type' | 'constant' | 'keyword'

/** One parameter of an M signature. */
export interface MParameterOut {
  name: string
  /** `nullable text`; `any` when the function does not say. */
  type: string
  /** May be left out. */
  optional: boolean
  /** Start of `name as type` in `label`, in UTF-16 code units. */
  labelStart: number
  /** End (exclusive), in UTF-16 code units. */
  labelEnd: number
}

export interface MPreviewCellErrorOut {
  row: number
  column: string
  reason: string
  message: string
}

export interface MPreviewColumnOut {
  name: string
  mType: string
}

export interface MPreviewFieldOut {
  name: string
  value: string
}

export interface MPreviewOut {
  stepIndex: number
  stepName: string
  formula: string
  steps: MQueryStepOut[]
  /** `table`, `scalar`, `record`, `list`, `function`, `binary`, or `other`. */
  resultKind: string
  columns?: MPreviewColumnOut[]
  rows?: JsonValue[][]
  totalRows?: number | null
  truncated: boolean
  cellErrors?: MPreviewCellErrorOut[]
  scalar?: JsonValue
  fields?: MPreviewFieldOut[] | null
  items?: string[] | null
  summary?: string | null
}

export interface MPreviewParams {
  /** Optional open document (`d1`, …) supplying shared queries, parameters, and blob resolver. */
  docId?: string | null
  /** Power Query M text to inspect and preview. */
  text: string
  /** Zero-based step index to evaluate (defaults to the final step). */
  stepIndex?: number | null
  /** Maximum rows or list items to materialize (default 100, maximum 1000). */
  maxRows?: number | null
}

export interface MQueryStepOut {
  index: number
  name: string
  formula: string
}

/** One M expression a query rename rewrites. */
export interface MRewriteOut {
  /**
   * The object holding the expression, with the names after the rename:
   * `table 'Orders'` (`table 'Orders' partition 'P'` when the table has
   * several partitions) or `expression 'Clean Key'`.
   */
  location: string
  /** `source` (a partition) or `expression` (a shared expression). */
  property: string
  before: string
  after: string
}

export interface MSignatureHelpOut {
  /** The document revision whose queries were used (with `docId`). */
  documentRevision?: number | null
  /** Absent outside a call of a known function, or in a comment. */
  signature?: MSignatureOut | null
}

export interface MSignatureHelpParams {
  /** Resolve calls of this document's function queries (`d1`, …). */
  docId?: string | null
  /** The M text: a query or a section document. */
  text: string
  /** The cursor. */
  position: TextPositionIn
}

/** The function call around the cursor. */
export interface MSignatureOut {
  /** The called name as M writes it (`Table.AddColumn`, `#date`, `#"My Function"`). */
  name: string
  /**
   * `function` for the library and `#date`-style constructors; `step`, `parameter`,
   * `field`, `member` or `queryFunction` for functions of the text or model.
   */
  kind: MNameKind
  /** `Text.Upper(text as nullable text, optional culture as nullable text) as nullable text`. */
  label: string
  /** The return type. */
  returns: string
  /** Whether DashCraft evaluates the function. */
  supported: boolean
  parameters: MParameterOut[]
  /** 0-based index of the argument the cursor is in. */
  argument: number
  /** `argument` when the function has that many parameters; absent past the last one. */
  activeParameter?: number | null
  /** Start of the called name in the text. */
  nameStart: TextPositionOut
  /** End of the called name (exclusive). */
  nameEnd: TextPositionOut
}

/** Result of `model.table.markAsDate`. */
export interface MarkAsDateOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The calculated tables and columns the edit recomputed over the
   * loaded data, in order (absent when none).
   */
  recalculated?: RecalculatedOut[]
  tableId: number
  table: string
  dryRun: boolean
  /**
   * The table is a date table after the edit (with `dryRun`, as the
   * edit would leave it).
   */
  marked: boolean
  /**
   * Its date column after the edit (with `dryRun`, as the edit would
   * leave it; absent when it has none).
   */
  dateColumn?: string | null
  /** The table was a date table before the edit. */
  wasMarked: boolean
  /** Its date column before the edit (absent when it had none). */
  previousDateColumn?: string | null
  /** The checks of `dateColumn` (absent when unmarking). */
  validation?: DateTableValidationOut | null
}

export interface MarkAsDateParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The table's id (instead of `table`). */
  tableId?: number | null
  /** The table's name. */
  table?: string | null
  /**
   * The date column that makes the table a date table: a date or
   * date/time column of the table whose loaded data has no blanks, one
   * row per date, every day between its first and last date and one time
   * of day. Absent or null unmarks the table.
   */
  dateColumn?: string | null
  /**
   * Only validate the date column and report the result; the document is
   * unchanged.
   */
  dryRun?: boolean
}

export interface MashupConnectionOut {
  kind?: string | null
  path?: string | null
}

export interface MashupOut {
  /** `script`, `template`, `dataflowGen2` or `dataflowCdm`. */
  kind: string
  name?: string | null
  description?: string | null
  culture?: string | null
  section?: string | null
  queries: MashupQueryOut[]
  entities: DataflowEntityOut[]
  connections: MashupConnectionOut[]
}

export interface MashupQueryOut {
  name: string
  group?: string | null
  loadEnabled?: boolean | null
  hidden?: boolean | null
  entity: boolean
  syntaxError: boolean
}

/** A measure definition. */
export interface MeasureDefOut {
  /** Stable document object id for edits. */
  id: number
  name: string
  /** Home table. */
  table: string
  /** DAX expression. */
  expression: string
  formatString?: string | null
  description?: string | null
  displayFolder?: string | null
  isHidden: boolean
  /** DAX of the dynamic format string (absent when static). */
  formatStringDefinition?: string | null
  /** Whether it has a KPI (`model.measure.kpi.get`). */
  hasKpi?: boolean
}

/**
 * Result of `model.measure.create`, `model.measure.update` and
 * `model.measure.delete`.
 */
export interface MeasureEditOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The calculated tables and columns the edit recomputed over the
   * loaded data, in order (absent when none); a failed one has no values
   * until an edit or a refresh computes it again.
   */
  recalculated?: RecalculatedOut[]
  measureId: number
  /** The measure's table. */
  table: string
  /** The measure's name. */
  name: string
  /**
   * `model.measure.delete` only: what refers to the measure (and breaks
   * once it is deleted).
   */
  dependents?: DependentOut[] | null
  /** `model.measure.delete` only: whether this was a dry run. */
  dryRun?: boolean | null
  /**
   * Problems that do not stop the edit (DAX that does not parse,
   * references that cannot be confirmed).
   */
  warnings: string[]
}

export interface MeasureOut {
  name: string
  /** DAX text, verbatim (omitted with `--no-expressions`). */
  expression?: string | null
  formatString?: string | null
  description?: string | null
  isHidden: boolean
  displayFolder?: string | null
}

/** What a measure references (local analysis, not the model's claims). */
export interface MeasureReferences {
  /** Measures reached, transitively (`Table[Measure]`). */
  measures: string[]
  /** Columns with their data types. */
  columns: string[]
  tables: string[]
  /** Relationships touching those tables (`from → to (cardinality, filter)`). */
  relationships: string[]
}

/** The value of one measure. */
export interface MeasureValueOut {
  /** Home table. */
  table: string
  name: string
  /**
   * Raw value: number, string, boolean, ISO date/time text, or `null`
   * (BLANK, or an error).
   */
  value: JsonValue
  /**
   * The value formatted with the format string (`""` for BLANK); absent
   * on error.
   */
  formatted?: string | null
  /** What to show: the formatted value, or `⚠ <error>`. */
  display: string
  formatString?: string | null
  /** Why the measure could not be evaluated. */
  error?: string | null
  /** The error is a DAX feature DashCraft does not implement yet. */
  unsupported: boolean
  /** The measure's DAX expression. */
  dax: string
  hidden: boolean
  displayFolder?: string | null
}

export interface MeasuresValuesOut {
  /** Semantic document revision captured with the query engine snapshot. */
  documentRevision: number
  /** Every measure evaluated without error. */
  ok: boolean
  /** Report name. */
  report?: string | null
  /** Page display name. */
  page?: string | null
  /** Filters applied, and those that could not be (Top N, relative date…). */
  filters: FilterSpecOut
  /**
   * What the values were computed on (tables loaded, failed, never
   * loaded).
   */
  data: RefreshCounts
  /**
   * Every measure, in model order; failures carry `error` and `⚠` in
   * `display`, with their DAX.
   */
  measures: MeasureValueOut[]
}

export interface MeasuresValuesParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Evaluate under this report's report-level filters. */
  report?: string | null
  /** Also apply this page's filters. */
  page?: string | null
  /** Extra column filters (AND). */
  filters?: ColumnFilterParam[]
}

/** A visual moved or resized with its group. */
export interface MemberPositionOut {
  visual: string
  position: PositionOut
}

/** One value both sides changed in different ways. */
export interface MergeConflictOut {
  /**
   * The object: `table Sales / measure Total` (TMDL),
   * `model.tables[Sales].measures[Total]` (JSON); empty at the top.
   */
  path: string
  /**
   * The property, e.g. `expression`; `object` when one side deleted the
   * object and the other changed it.
   */
  property: string
  /**
   * The three values (JSON values in JSON files, text in TMDL; long ones
   * summarized); `null` where a side has none.
   */
  base: JsonValue
  ours: JsonValue
  theirs: JsonValue
}

/** How the file was merged. */
export type MergeFileKind = 'tmdl' | 'tmsl' | 'pbir'

export interface MergeFileOut {
  kind: MergeFileKind
  /** No conflicts: the merged file is final. */
  clean: boolean
  /**
   * The values both sides changed differently. The merged file keeps
   * ours' value, with git's conflict markers around a TMDL expression or
   * description.
   */
  conflicts: MergeConflictOut[]
  /** The merged file is ours' byte for byte. */
  equalsOurs: boolean
  /** The merged text, when no `out` was given. */
  text?: string | null
  /** The written merged file. */
  out?: string | null
  /** The written report. */
  report?: string | null
}

export interface MergeFileParams {
  /** The common ancestor's version (git's `%O`). */
  base: string
  /** Our version (git's `%A`): the result keeps its order and layout. */
  ours: string
  /** Their version (git's `%B`). */
  theirs: string
  /**
   * The file's name in the project (git's `%P`), which picks the format:
   * `*.tmdl`, `*.bim`, PBIR `report.json`, `pages.json`, `page.json`,
   * `visual.json`, `bookmarks.json`, `*.bookmark.json`. Default: `ours`.
   */
  path?: string | null
  /**
   * Write the merged file here (conflicts included); without it the
   * merged text is returned in `text`.
   */
  out?: string | null
  /** Write a JSON report of the merge and its conflicts here. */
  report?: string | null
  /**
   * Replace an existing `out` or `report` file (a merge driver writes
   * over `ours`).
   */
  overwrite?: boolean
}

/** The `analyze --json` report (`schemaVersion` 1) plus `ok`. */
export interface ModelAnalyzeOut {
  schemaVersion: number
  /** The document path as given. */
  path: string
  /** No finding at or above `failOn`. */
  ok: boolean
  summary: AnalyzeSummaryOut
  /** Findings in rule order, then object order. */
  findings: BpaFindingOut[]
  /** Findings left out by `maxFindings`. */
  findingsOmitted: number
  /** Every rule run, with its status. */
  rules: RuleOutcomeOut[]
  /** Rule file entries that could not be read (no ID, too long, not an object). */
  invalidRules: InvalidRuleOut[]
}

export interface ModelAnalyzeParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * Rule files (Best Practice Analyzer JSON) to run, read under the path policy. A rule
   * replaces an earlier one (built-in or from an earlier file) with the same id.
   */
  rules?: string[]
  /** Run the 71 built-in rules (default `true`). */
  includeBuiltIn?: boolean | null
  /**
   * Run only rules of at least this severity (default `info`: all; rule severities 1, 2 and
   * 3 and above are `info`, `warning` and `error`).
   */
  minSeverity?: SeverityParam | null
  /** Run only rules of these categories (case-insensitive), e.g. `["Performance"]`. */
  categories?: string[]
  /** Run only these rule ids (case-insensitive). */
  ruleIds?: string[]
  /**
   * Most findings returned (default 10000, at most 100000); the rest are counted in
   * `findingsOmitted`.
   */
  maxFindings?: number | null
  /**
   * `ok` is `false` for findings at or above this severity (default `error`), as
   * `dashcraft analyze --fail-on`.
   */
  failOn?: SeverityParam | null
}

export interface ModelCulturesOut {
  /** The model's default culture (`culture` of the model), if set. */
  defaultCulture?: string | null
  /** The model's cultures with their translations, in model order. */
  cultures: CultureOut[]
  /**
   * The objects that can be translated, in model order: the model, then
   * each table with its columns, measures, hierarchies and levels.
   */
  objects: TranslatableObjectOut[]
}

/** Result of `model.diagram`. */
export interface ModelDiagramOut {
  /**
   * The model has layouts (`diagramLayout.json`, a PBIX/PBIT
   * `DiagramLayout` part, or layouts created by edits).
   */
  exists: boolean
  /**
   * Layout edits are possible: the document has a local model and no
   * layout file DashCraft could not read.
   */
  editable: boolean
  /** Why an existing layout file could not be read (it is kept as is). */
  error?: string | null
  /** The layout that shows every table. */
  defaultLayout: string
  /** The layout the file selects (absent when it names none). */
  selectedLayout?: string | null
  /** The layouts in file order. */
  layouts: DiagramOut[]
}

/** Result of `model.explorer`. */
export interface ModelExplorerOut {
  /** The model's id and name. */
  id: number
  name: string
  /** The sections in Power BI Desktop's order, empty ones included. */
  sections: ExplorerSectionOut[]
}

/** Model documentation format. */
export type ModelFormat = 'json' | 'markdown'

export interface ModelItemOut {
  path: string
  /** `tmdl`, `bim` or `unknown`. */
  flavour: string
  hasCacheAbf: boolean
  displayName?: string | null
}

export interface ModelMeasuresOut {
  measures: MeasureDefOut[]
}

export interface ModelMeasuresParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Only the measures of this table. */
  table?: string | null
}

export interface ModelOut {
  name: string
  description?: string | null
  culture?: string | null
  compatibilityLevel?: number | null
  /** Where the model definition was read from. */
  source?: ModelSourceOut | null
  tables: TableOut[]
  relationships: RelationshipOut[]
  /** Named expressions: M queries and parameters (`isParameter`). */
  expressions: ExpressionOut[]
  roles: RoleOut[]
  /** PBIP `.pbi/cache.abf` of this model folder (schema summary). */
  cacheAbf?: CacheAbfOut | null
}

export interface ModelParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Include DAX and M text (default `true`). */
  includeExpressions?: boolean | null
}

export interface ModelPerspectivesOut {
  /** The model's perspectives, in model order. */
  perspectives: PerspectiveOut[]
}

/**
 * A relationship with its stable id (for `model.relationship.delete` and
 * `model.dependencies`).
 */
export interface ModelRelationshipOut {
  relationshipId: number
  name: string
  /** The many side (TOM `fromColumn`). */
  from: ColumnRefOut
  /** The one side (TOM `toColumn`). */
  to: ColumnRefOut
  /** `many` or `one`. */
  fromCardinality: string
  /** `many` or `one`. */
  toCardinality: string
  /** `oneDirection`, `bothDirections` or `automatic`. */
  crossFilteringBehavior: string
  isActive: boolean
  /** `oneDirection`, `bothDirections` or `none`. */
  securityFilteringBehavior: string
}

export interface ModelRelationshipsOut {
  relationships: ModelRelationshipOut[]
}

export interface ModelSettingsGetParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
}

/** Result of `model.settings.get` (and the settings after an update). */
export interface ModelSettingsOut {
  /**
   * `discourageImplicitMeasures`: report authoring refuses to summarize
   * a column (only measures in value wells).
   */
  discourageImplicitMeasures: boolean
  /**
   * Whether the model has a calculation group, which needs
   * `discourageImplicitMeasures` on.
   */
  hasCalculationGroups: boolean
  /** The database's `compatibilityLevel` (absent when the file has none). */
  compatibilityLevel?: number | null
  /**
   * The lowest level the model's features need (absent when none of the
   * features DashCraft checks is in use).
   */
  requiredCompatibilityLevel?: number | null
  /** The features that set `requiredCompatibilityLevel`. */
  compatibilityFeatures: CompatibilityFeatureOut[]
  /**
   * The levels `model.settings.update` accepts: known levels above the
   * current one and not below the required one (empty when the model has
   * no database).
   */
  raisableCompatibilityLevels: number[]
  /** The model's `culture` (absent when the file has none). */
  culture?: string | null
  /** The model's `sourceQueryCulture` (Desktop's locale for import). */
  sourceQueryCulture?: string | null
  /** The culture tags accepted for `culture` and `sourceQueryCulture`. */
  supportedCultures: string[]
  /** The auto date/time option (`model.autoDateTime.get`). */
  autoDateTime: boolean
}

/** Result of `model.settings.update`. */
export interface ModelSettingsUpdateOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /** The local date tables the edit computed (absent when none). */
  recalculated?: RecalculatedOut[]
  /** The settings after the edit. */
  settings: ModelSettingsOut
}

export interface ModelSettingsUpdateParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * Discourage implicit measures; cannot be turned off while the model
   * has a calculation group.
   */
  discourageImplicitMeasures?: boolean | null
  /**
   * A new compatibility level: raise only, to a known level not below
   * what the model's features need.
   */
  compatibilityLevel?: number | null
  /** The model's culture (a supported culture tag, such as `en-US`). */
  culture?: string | null
  /** The model's `sourceQueryCulture` (Desktop's locale for import). */
  sourceQueryCulture?: string | null
  /** The auto date/time option (as `model.autoDateTime.set`). */
  autoDateTime?: boolean | null
  /**
   * GUIDs for the tables auto date/time creates, used in order; when
   * absent or used up, the session generates them.
   */
  identifiers?: string[]
}

export interface ModelSourceOut {
  /** `tmdl`, `tmsl` or `abf`. */
  kind: string
  /** Model folder relative to the opened folder/archive (`""` = root). */
  folder: string
}

export interface ModelStatusOut {
  /** `local`, `remote` (e.g. `byConnection`) or `missing`. */
  status: string
  description?: string | null
}

export interface ModelSynonymsOut {
  /**
   * The model's default culture (`culture` of the model), if set; the
   * one `model.synonyms.set` edits when none is named.
   */
  defaultCulture?: string | null
  /** The cultures' linguistic schemas, in model order. */
  cultures: SynonymCultureOut[]
}

/** A model table with its loaded data. */
export interface ModelTableOut {
  name: string
  description?: string | null
  isHidden: boolean
  /** `regular`, `calculatedTable`, `calculationGroup`, `remote`. */
  kind: string
  dataCategory?: string | null
  columns: ColumnOut[]
  /** Measure names (`model.measures` has their DAX). */
  measures: string[]
  partitions: PartitionOut[]
  hierarchies: HierarchyOut[]
  /** Rows loaded (0 before a refresh). */
  rows: number
  /** Data has been loaded. */
  loaded: boolean
}

export interface ModelTablesOut {
  tables: ModelTableOut[]
}

export interface MoveCalcItemParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The table's id (instead of `table`). */
  tableId?: number | null
  /** The calculation group's table name. */
  table?: string | null
  /** The item's name. */
  item: string
  /** Its new position, 0 first (past the end: last). */
  index: number
}

/** Result of `model.measure.move`. */
export interface MoveMeasureOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The calculated tables and columns the edit recomputed over the
   * loaded data, in order (absent when none).
   */
  recalculated?: RecalculatedOut[]
  measureId: number
  /** The measure's name. */
  name: string
  /** Its home table before the move. */
  previousTable: string
  /** Its home table after the move. */
  table: string
  dryRun: boolean
  /**
   * DAX expressions rewritten (or, with `dryRun`, to be rewritten):
   * `'Old'[Measure]` → `'New'[Measure]`, and in the measure's own DAX
   * `[Column]` of the old table → `'Old'[Column]`, `COUNTROWS()` →
   * `COUNTROWS('Old')`.
   */
  rewrites: DaxRewriteOut[]
  /**
   * References left as they are that may need a manual fix (DAX that
   * does not parse, an unqualified column of the old table that may name
   * a row-context column).
   */
  warnings: string[]
}

export interface MoveMeasureParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The measure's id (instead of `table` and `measure`). */
  measureId?: number | null
  /** The measure's current home table. */
  table?: string | null
  /** The measure's name. */
  measure?: string | null
  /**
   * The new home table: any table of the model except a calculation
   * group, without a column of the measure's name.
   */
  homeTable: string
  /** Only report what the move would rewrite; the document is unchanged. */
  dryRun?: boolean
}

export interface MoveVisualFieldParams {
  docId: string
  report?: string | null
  page?: string | null
  visual: string
  role: string
  index: number
  toRole?: string | null
  toIndex?: number | null
}

export interface MoveVisualParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /** The visual's name (see `report.visuals`). */
  visual: string
  /** New left edge (page units, as in `report.visuals`); unchanged when absent. */
  x?: number | null
  /** New top edge; unchanged when absent. */
  y?: number | null
}

export type NoParams = { [key: string]: never }

/** Result of `model.format.catalog`. */
export interface NumberFormatCatalogOut {
  kinds: FormatKindOut[]
  currencies: CurrencyOut[]
  dateTimeFormats: DateTimeFormatOut[]
  /** The most decimal places a format takes. */
  maxDecimals: number
}

export type NumberFormatCatalogParams = { [key: string]: never }

/**
 * Result of `model.column.delete`, `model.table.delete` and
 * `model.hierarchy.delete`.
 */
export interface ObjectDeleteOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The calculated tables and columns the edit recomputed over the
   * loaded data, in order (absent when none); a failed one has no values
   * until an edit or a refresh computes it again.
   */
  recalculated?: RecalculatedOut[]
  objectId: number
  /** `column`, `table` or `hierarchy`. */
  kind: string
  /** The table, or the column's or hierarchy's table. */
  table: string
  name: string
  dryRun: boolean
  /**
   * What refers to the object and breaks once it is deleted (DAX,
   * report fields). A table's own measures, columns and expressions go
   * with it and are not listed, nor is what is in `removed`.
   */
  dependents: DependentOut[]
  /**
   * What is deleted with the object: for a table, the relationships
   * that join it and the role row filters on it; for a column, the
   * relationships on it, its hierarchy levels (and a hierarchy left
   * without levels) and other columns' sort by it (see `requiresCascade`);
   * for both, the auto date/time local date tables of the date columns
   * (with their relationships), which need no cascade.
   */
  removed: string[]
  /**
   * `model.column.delete`: the column can only go with `cascade`, which
   * also deletes what `removed` lists.
   */
  requiresCascade: boolean
  /**
   * References that cannot be confirmed (DAX that does not parse,
   * ambiguous unqualified names, M queries naming a table).
   */
  warnings: string[]
}

/** One added, removed or changed object. */
export interface ObjectDiffOut {
  kind: DiffKindOut
  /**
   * A readable path: `Orders`, `Orders[Total Sales]`,
   * `Orders[Store ID] -> Stores[Store ID]`, `<report>/<page>`,
   * `<report>/<page>/<visual name>`, …
   */
  path: string
  change: DiffChangeOut
  /**
   * The differing properties (changed), or all of them (added, removed;
   * children included).
   */
  properties: PropertyDiffOut[]
  /** Where the object is in what the document is compared with. */
  before?: OriginOut | null
  /** Where the object is in the document's source files. */
  after?: OriginOut | null
  /**
   * The object as text on each side: TMDL for model objects (as DashCraft
   * writes them, so only content differs); for report objects of a PBIR
   * report its file (`report.json`, `page.json`, `visual.json`) as a save
   * writes it, else the JSON of its properties; a changed table, report or
   * page leaves out its children listed on their own. Each side is cut
   * after 200 lines.
   */
  snippet?: SnippetOut | null
}

/** An object-level security setting (`metadataPermission`). */
export type ObjectPermissionParam = 'none' | 'read' | 'default'

/** A column or measure of a table. */
export interface ObjectRefOut {
  table: string
  name: string
}

/**
 * The error of a command: a stable [`code`](OpErrorCode), a user-facing
 * message and optional structured details.
 */
export interface OpError {
  code: OpErrorCode
  message: string
  /**
   * Structured details (e.g. the failing DAX, the candidates of an
   * ambiguous name).
   */
  data?: JsonValue
}

/**
 * Stable error codes. The string form (`invalidParams`, …) is part of the
 * command contract: it never changes for an existing code; new codes may
 * be added.
 */
export type OpErrorCode = 'invalidParams' | 'unknownCommand' | 'notFound' | 'noDocument' | 'unsupported' | 'pathDenied' | 'io' | 'query' | 'cancelled' | 'busy' | 'internal' | 'conflict'

export interface OriginOut {
  /** File relative to the opened folder/archive. */
  path: string
  line?: number | null
  /** JSON pointer inside the file. */
  pointer?: string | null
}

export interface OtherItemOut {
  path: string
  itemType: string
}

/** Result of page creation and rename commands (`page.add`, `page.rename`). */
export interface PageEditOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  page: string
  displayName: string
}

/** A page of a report. */
export interface PageInfoOut {
  /** 1-based position. */
  index: number
  /** Internal name. */
  name: string
  displayName: string
  width: number
  height: number
  isHidden: boolean
  /** The report opens on this page. */
  active: boolean
  visuals: number
  /** Page-level filters. */
  filters: number
}

export interface PageOut {
  /** Internal name (PBIR folder name / ID). */
  name: string
  displayName: string
  width: number
  height: number
  /** `FitToPage`, `FitToWidth` or `ActualSize`. */
  displayOption: string
  isHidden: boolean
  filters: FilterOut[]
  visuals: VisualOut[]
}

export interface PageParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report (default: the first). */
  report?: string | null
  /**
   * Page: internal name, display name, 1-based index or a unique part of
   * the display name. Default: the active page.
   */
  page?: string | null
}

export interface PaginatedReportOut {
  /** RDL schema, e.g. `2016/01`. */
  schema?: string | null
  description?: string | null
  author?: string | null
  dataSources: RdlDataSourceOut[]
  datasets: RdlDataSetOut[]
  parameters: RdlParameterOut[]
  sections: RdlSectionOut[]
  embeddedImages: string[]
  itemCount: number
  truncated: boolean
}

export interface ParsePeopleOut {
  /**
   * `names` (a people list), `empty` (blank or an empty list) or
   * `unparsed` (not a people list; `display` is the trimmed text).
   */
  outcome: string
  /** `First Last` per person. */
  names: string[]
  /** What the "Parse people field" column shows: names joined with `; `. */
  display: string | null
}

export interface ParsePeopleParams {
  /**
   * One exported people-picker cell: a Python-style list of dicts, e.g.
   * `[{'firstName': 'Ada', 'lastName': 'Lovelace'}]`.
   */
  text: string
}

export interface PartitionOut {
  name: string
  /**
   * Source kind: `m`, `calculated`, `entity`, `query`, or another TMDL
   * source keyword.
   */
  kind: string
  /** `import`, `directQuery`, `dual`, `directLake` or `default`. */
  mode: string
  /** M, DAX or native query text (omitted with `--no-expressions`). */
  expression?: string | null
  queryGroup?: string | null
  /** Entity partitions: the remote entity name. */
  entityName?: string | null
  /** Entity partitions: the named expression holding the source. */
  expressionSource?: string | null
}

export interface PathParams {
  /** File or folder. */
  path: string
}

/** How `convert.pbix` gets its model. */
export type PbixModeParam = 'repack' | 'thin' | 'full'

export interface PeoplePreviewOut {
  /** Table name (model spelling). */
  table: string
  /** Column name (stored spelling). */
  column: string
  /** The name `data.addDerivedColumn` should use: `<column> (parsed)`. */
  newColumn: string
  rows: number
  /** Cells parsed into names. */
  names: number
  /** Non-empty cells that are not a people list (shown trimmed). */
  unparsed: number
  /** Blank cells and empty lists. */
  empty: number
  /** Distinct non-empty values in storage order, with their parsed form. */
  samples: PeopleSampleOut[]
}

/** One distinct value of a people preview. */
export interface PeopleSampleOut {
  /** The cell text (cut at 2000 characters). */
  raw: string
  /** What the parsed column shows (`First Last; …`, or the trimmed text). */
  parsed: string | null
  /** `names` or `unparsed`. */
  outcome: string
}

/** Result of `report.state.persist`. */
export interface PersistStateOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /** The slicers (visual names) whose applied selection is now saved. */
  visuals: string[]
  /** The filter cards (filter names) whose condition is now saved. */
  filters: string[]
  /** Selections and filters that cannot be saved, with the reason. */
  skipped: string[]
}

export interface PersistStateParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
}

export interface PerspectiveCreateParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * The perspective name, not used by another perspective (default
   * `Perspective`, numbered when taken).
   */
  name?: string | null
  description?: string | null
  /** Its tables, each with all its objects or selected ones. */
  tables?: PerspectiveTableParam[]
}

export interface PerspectiveDeleteParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The perspective to delete (its name, case-insensitive). */
  perspective: string
}

/** Result of a perspective edit. */
export interface PerspectiveEditOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The perspective after the edit (absent after
   * `model.perspective.delete`).
   */
  perspective?: PerspectiveOut | null
  /**
   * The "View as" state after the edit (it follows a renamed
   * perspective and drops a deleted one).
   */
  viewAs: ViewAsOut
}

/** A perspective of the model. */
export interface PerspectiveOut {
  name: string
  description?: string | null
  /** Its tables and members as listed, in order. */
  tables: PerspectiveTableOut[]
}

/** One table of a perspective with its members. */
export interface PerspectiveTableOut {
  table: string
  /**
   * Every column, measure and hierarchy of the table is in the
   * perspective, also those added later.
   */
  includeAll: boolean
  columns: string[]
  measures: string[]
  hierarchies: string[]
}

/** One table of a perspective with its members. */
export interface PerspectiveTableParam {
  /** The table (case-insensitive). */
  table: string
  /**
   * Every column, measure and hierarchy of the table, also those added
   * later.
   */
  includeAll?: boolean
  /** Selected columns of the table. */
  columns?: string[]
  /** Selected measures of the table. */
  measures?: string[]
  /** Selected hierarchies of the table. */
  hierarchies?: string[]
}

export interface PerspectiveUpdateParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The perspective to change (its name, case-insensitive). */
  perspective: string
  /** A new name, not used by another perspective (rename). */
  name?: string | null
  /** The description (`null` or empty clears it). */
  description?: string | null
  /**
   * The membership, replacing it (`[]` empties the perspective); kept
   * tables and members keep their annotations and unknown properties.
   */
  tables?: PerspectiveTableParam[] | null
}

export interface PositionOut {
  x: number
  y: number
  z: number
  width: number
  height: number
  tabOrder?: number | null
}

export interface PreviewPeopleParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Table name (case-insensitive). */
  table: string
  /** A text column of the table (case-insensitive). */
  column: string
  /** Distinct samples returned (default 50, at most 200). */
  limit?: number
}

/**
 * One property of a compared object, as serialized by `inspect --json`
 * style outputs; a side is absent where the property (or the object) is.
 */
export interface PropertyDiffOut {
  /** camelCase property name (`expression`, `formatString`, `position`, …). */
  name: string
  /** The value in what the document is compared with. */
  before?: JsonValue
  /** The value in the document. */
  after?: JsonValue
}

/** The kind of a provider (which adapter talks to it). */
export type ProviderKind = 'openAiCompatible' | 'azureOpenAi' | 'ollama' | 'mock'

/** One configured provider. Never holds a key. */
export interface ProviderSettings {
  /**
   * Stable id (`[a-z0-9][a-z0-9_-]*`, at most 64): consents and the
   * keychain account (`ai:<id>`) refer to it.
   */
  id: string
  kind: ProviderKind
  /**
   * Base URL. Defaults: OpenAI-compatible `https://api.openai.com/v1`,
   * Ollama `http://127.0.0.1:11434`; required for Azure
   * (`https://<resource>.openai.azure.com`). Must be `https` unless the
   * host is this machine or `allowHttp` is set.
   */
  endpoint?: string | null
  /** Model name (OpenAI-compatible, Ollama). */
  model?: string | null
  /** Azure deployment name. */
  deployment?: string | null
  /** Azure `api-version` (default `2024-10-21`). */
  apiVersion?: string | null
  /** How to ask for JSON (default `jsonSchema`). */
  structuredOutput?: StructuredOutput | null
  /**
   * Allow plain `http` to a host that is not this machine (e.g. a LAN
   * vLLM server). Requests and keys then travel unencrypted.
   */
  allowHttp?: boolean
  /** Display name. */
  label?: string | null
}

/** A configured provider (never its key). */
export interface ProviderStatus {
  id: string
  kind: ProviderKind
  label?: string | null
  /** Base URL (`null` if invalid). */
  endpoint?: string | null
  /** `host[:port]`: what consents bind to. */
  endpointHost?: string | null
  /** The endpoint is this machine (data does not leave it). */
  local: boolean
  model?: string | null
  /** Where its API key would come from (never the key). */
  apiKey: KeySource
  isDefault: boolean
  /** Capabilities with a consent for this provider and endpoint. */
  consented: Capability[]
}

/**
 * A bound of `canvas.setRange`: a number, or an ISO date (`2025-03-01`)
 * or OADate day number for date fields.
 */
export type RangeBound = number | string

/**
 * A range slicer's geometry and bounds; values are numbers, or OADate days
 * (days since 1899-12-30) for dates.
 */
export interface RangeOut {
  /** Lower bound box (not in "Before" mode). */
  lowBox: RectOut | null
  /** Upper bound box (not in "After" mode). */
  highBox: RectOut | null
  /** Slider track; the handles sit on its vertical middle. */
  track: RectOut | null
  /** The field's smallest and largest value. */
  min: number | null
  max: number | null
  /** The current bounds (the data range when unset). */
  low: number | null
  high: number | null
  lowText: string
  highText: string
  /** A date field: values are OADate days. */
  isDate: boolean
  /** A whole-number field. */
  integer: boolean
  /**
   * A single value slider (what-if parameters): one box and one handle;
   * `canvas.setRange` selects the value `low`.
   */
  single: boolean
  /**
   * A single value slider's step: the smallest gap between two of the
   * field's values (absent for other sliders).
   */
  step?: number | null
}

export interface RdlDataSetOut {
  name: string
  dataSource?: string | null
  commandType?: string | null
  /** Query text (omitted with `--no-expressions`). */
  commandText?: string | null
  sharedReference?: string | null
  fields: RdlFieldOut[]
  queryParameters: RdlQueryParameterOut[]
  filters: number
}

export interface RdlDataSourceOut {
  name: string
  dataProvider?: string | null
  /** Always `<redacted>` when the source embeds one. */
  connectionString?: string | null
  sharedReference?: string | null
  integratedSecurity?: boolean | null
}

export interface RdlFieldOut {
  name: string
  dataField?: string | null
  /** Calculated field expression (omitted with `--no-expressions`). */
  value?: string | null
  typeName?: string | null
}

export interface RdlItemOut {
  /** `tablix`, `textbox`, `chart`, `image`, `rectangle`, `subreport`, … */
  kind: string
  name: string
  dataset?: string | null
  /** Textbox text (omitted with `--no-expressions`). */
  value?: string | null
  reportName?: string | null
  children: RdlItemOut[]
}

export interface RdlParameterOut {
  name: string
  dataType?: string | null
  prompt?: string | null
  nullable: boolean
  allowBlank: boolean
  multiValue: boolean
  hidden: boolean
  defaultValues: string[]
  defaultDataset?: string | null
  validValuesDataset?: string | null
  validValues: number
}

export interface RdlQueryParameterOut {
  name: string
  /** Omitted with `--no-expressions`. */
  value?: string | null
}

export interface RdlSectionOut {
  pageWidth?: string | null
  pageHeight?: string | null
  body: RdlItemOut[]
  header: RdlItemOut[]
  footer: RdlItemOut[]
}

/** A calculated table or column an edit recomputed over the loaded data. */
export interface RecalculatedOut {
  /** The calculated table's or column's id. */
  objectId: number
  table: string
  /** The calculated column; absent for a calculated table. */
  column?: string | null
  durationMs: number
  /**
   * A failed one has no values (the table is empty, the column has no
   * data) until an edit or a refresh computes it again.
   */
  status: StatusOut
}

export interface RecoveryDiscardOut {
  recoveryId: string
  /** `false` when there was no such journal. */
  discarded: boolean
}

export interface RecoveryIdParams {
  /** A recovery id from `doc.recovery.list`. */
  recoveryId: string
}

/**
 * A recovery journal: the unsaved edits of a document that was not saved,
 * reloaded or closed (DashCraft stopped unexpectedly).
 */
export interface RecoveryJournalOut {
  /** The id to pass to `doc.recovery.restore` and `doc.recovery.discard`. */
  recoveryId: string
  /** The document's path. */
  path?: string | null
  /** The document still exists at `path`. */
  sourceExists: boolean
  /** When the first edit was journaled (RFC 3339, UTC). */
  created?: string | null
  /** When the last edit was journaled (RFC 3339, UTC). */
  updated?: string | null
  /** Journaled commands (edits, undos and redos). */
  edits: number
  /** What the last edit did (its undo label). */
  lastEdit?: string | null
  /** Why it cannot be restored (unreadable, written by a newer DashCraft). */
  problem?: string | null
}

export interface RecoveryListOut {
  /** Recovery is on in this workspace. */
  enabled: boolean
  /** The journal folder (in the per-user data folder, never in a project). */
  location?: string | null
  /** Journals not held by an open document, oldest first. */
  journals: RecoveryJournalOut[]
}

export interface RecoveryRestoreOut {
  recoveryId: string
  /** The reopened document with the recovered edits (unsaved). */
  docId: string
  document: DocSummary
  /** Journaled commands. */
  edits: number
  /** Commands replayed; fewer than `edits` when one failed. */
  replayed: number
  /**
   * The command that failed; the document keeps the edits before it and
   * the journal is kept (discard it explicitly).
   */
  failed?: ReplayFailureOut | null
  /** The document revision after the replay. */
  revision: number
  /** The document has unsaved edits. */
  dirty: boolean
}

/**
 * A rectangle in page units (canvas pixels at 100% zoom without a
 * viewport).
 */
export interface RectOut {
  x: number
  y: number
  width: number
  height: number
}

/** Table counts of a refresh (or of the data loaded so far). */
export interface RefreshCounts {
  /** Tables in scope. */
  tables: number
  /** Tables whose steps all succeeded. */
  ok: number
  /** Tables with a failed step (the table or a calculated column). */
  failed: number
  /** Tables not attempted (or, for data status, not loaded yet). */
  skipped: number
}

/** Result of `data.refresh` and `data.loadCsv`. */
export interface RefreshOut {
  /** Every table and calculated column in scope succeeded. */
  ok: boolean
  /**
   * The data source used: `auto`, `query` or `cache` (`manual` for CSV
   * loads).
   */
  source: string
  durationMs: number
  summary: RefreshCounts
  /** Tables in scope, in model order. */
  tables: TableRefreshOut[]
  /** Session derived columns after the run, with their status. */
  derived: DerivedColumnOut[]
  /** Refresh diagnostics (cycles, decoder notes, CSV conversion warnings). */
  diagnostics: DiagnosticOut[]
  /** The data generation after the run. */
  generation: number
}

/** Result of `model.relationship.detect`. */
export interface RelationshipDetectOut {
  /** The new relationships, in the order they are created. */
  relationships: DetectedRelationshipOut[]
  /** Same-named column pairs left alone, with the reason. */
  skipped: SkippedPairOut[]
  /**
   * Tables that were not looked at because their data is not loaded:
   * refresh them first.
   */
  unloaded: string[]
  /** Whether the relationships were created (`apply` and at least one). */
  applied: boolean
  /** After `apply`: the document's state as for any edit. */
  edit?: DocumentEditOut | null
}

/**
 * Result of `model.relationship.create`, `model.relationship.update` and
 * `model.relationship.delete`.
 */
export interface RelationshipEditOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The calculated tables and columns the edit recomputed over the
   * loaded data, in order (absent when none); a failed one has no values
   * until an edit or a refresh computes it again.
   */
  recalculated?: RecalculatedOut[]
  relationshipId: number
  /** The relationship's name (a GUID unless one was given). */
  name: string
  /** The from column (usually the many side). */
  from: ColumnParam
  /** The to column (usually the one side). */
  to: ColumnParam
  /** `many` or `one` (after the edit; before it for a delete). */
  fromCardinality: string
  /** `many` or `one`. */
  toCardinality: string
  /** `oneDirection`, `bothDirections` or `automatic`. */
  crossFilteringBehavior: string
  /** `oneDirection`, `bothDirections` or `none`. */
  securityFilteringBehavior: string
  isActive: boolean
  /**
   * `model.relationship.delete` only: the DAX whose `USERELATIONSHIP`
   * or `CROSSFILTER` calls name the relationship.
   */
  dependents?: DependentOut[] | null
  /** `model.relationship.delete` only: whether this was a dry run. */
  dryRun?: boolean | null
  /**
   * Problems that do not stop the edit: what the engine finds in the
   * loaded data (duplicate keys on the one side, differing key types,
   * ambiguous filter paths), references that cannot be confirmed.
   */
  warnings: string[]
}

/** The relationship edit `model.relationship.validate` checks. */
export type RelationshipEditParam = {
  type: 'create'
  from: ColumnParam
  to: ColumnParam
  fromCardinality?: CardinalityParam | null
  toCardinality?: CardinalityParam | null
  crossFilteringBehavior?: CrossFilterParam | null
  securityFilteringBehavior?: SecurityFilterParam | null
  isActive?: boolean | null
  name?: string | null
} | {
  type: 'update'
  relationshipId?: number | null
  name?: string | null
  fromCardinality?: CardinalityParam | null
  toCardinality?: CardinalityParam | null
  crossFilteringBehavior?: CrossFilterParam | null
  securityFilteringBehavior?: SecurityFilterParam | null
  isActive?: boolean | null
} | {
  type: 'delete'
  relationshipId?: number | null
  name?: string | null
}

/** A problem `model.relationship.validate` finds. */
export interface RelationshipIssueOut {
  /**
   * `REL001`: the model refuses the edit (a relationship within one
   * table, two joining the same columns, two active ones between two
   * tables, a missing column, …); `REL002`: an active relationship that
   * adds a second active filter path between two tables; `REL003`:
   * duplicate values in the loaded data on a one side (an error), or a
   * one side whose data is not loaded (a warning); `REL004`: blank values
   * in the loaded data on a one side.
   */
  code: string
  message: string
  /** The relationship it is about (absent for one not created yet). */
  relationshipId?: number | null
}

export interface RelationshipOut {
  name: string
  /** The many side (TOM `fromColumn`). */
  from: ColumnRefOut
  /** The one side (TOM `toColumn`). */
  to: ColumnRefOut
  /** `many` or `one`. */
  fromCardinality: string
  /** `many` or `one`. */
  toCardinality: string
  /** `oneDirection`, `bothDirections` or `automatic`. */
  crossFilteringBehavior: string
  isActive: boolean
  /** `oneDirection`, `bothDirections` or `none`. */
  securityFilteringBehavior: string
}

/** Result of `model.relationship.validate`. */
export interface RelationshipValidateOut {
  /** No errors: the edit can be applied (warnings do not stop it). */
  valid: boolean
  /** What stops the edit. */
  errors: RelationshipIssueOut[]
  /** What the edit would leave to look at. */
  warnings: RelationshipIssueOut[]
  /**
   * Create and update: the cardinality and cross-filter direction the
   * loaded data suggests for the relationship's two columns, as Desktop
   * preselects them (absent when either column has no data loaded).
   */
  suggested?: SuggestedRelationshipOut | null
}

/** Last, next or this period of a relative date slicer. */
export type RelativeAnchorArg = 'last' | 'next' | 'this'

/** A relative date slicer's controls and setting. */
export interface RelativeOut {
  /** The Last / Next / This box. */
  anchorBox: RectOut
  /** The number box (not for "This"). */
  durationBox: RectOut | null
  /** The period box. */
  periodBox: RectOut
  anchor: RelativeAnchorArg
  /** The number of periods, when set. */
  duration: number | null
  period: RelativePeriodArg
  includeToday: boolean
  /** Relative time: only minutes and hours. */
  time: boolean
  /** A relative condition filters the page. */
  active: boolean
}

/** The period of a relative date slicer. */
export type RelativePeriodArg = 'minutes' | 'hours' | 'days' | 'weeks' | 'calendarWeeks' | 'months' | 'calendarMonths' | 'years' | 'calendarYears'

export interface RemoveVisualFieldParams {
  docId: string
  report?: string | null
  page?: string | null
  visual: string
  role: string
  index: number
}

/** Result of `model.object.rename`. */
export interface RenameObjectOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The calculated tables and columns the edit recomputed over the
   * loaded data, in order (absent when none); a failed one has no values
   * until an edit or a refresh computes it again.
   */
  recalculated?: RecalculatedOut[]
  /** The renamed object's id. */
  objectId: number
  /** `table`, `column`, `measure` or `expression`. */
  kind: string
  /**
   * The renamed table's old name, or the table of the column or measure
   * (empty for an expression).
   */
  table: string
  oldName: string
  newName: string
  dryRun: boolean
  /** DAX expressions rewritten (or, with `dryRun`, to be rewritten). */
  rewrites: DaxRewriteOut[]
  /**
   * M expressions rewritten (or to be rewritten) when a query is renamed:
   * a table with an M partition or a shared expression (absent when
   * none).
   */
  mRewrites?: MRewriteOut[]
  /**
   * References left as they are that may need a manual fix (DAX or M
   * that does not parse, ambiguous unqualified names, refresh policies).
   */
  warnings: string[]
}

export interface RenameObjectParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The object's id (instead of `table`). */
  objectId?: number | null
  /** The table, or the table of `column` / `measure`. */
  table?: string | null
  /** A column of `table`. */
  column?: string | null
  /** A measure of `table`. */
  measure?: string | null
  /**
   * A shared expression (M query, parameter or function), instead of
   * `table`.
   */
  expression?: string | null
  /** The new name. */
  newName: string
  /** Only report what the rename would rewrite; the document is unchanged. */
  dryRun?: boolean
}

export interface RenamePageParams {
  docId: string
  report?: string | null
  page: string
  displayName: string
}

/** Output format. */
export type RenderFormat = 'svg' | 'png'

/** Result of `render.page` / `render.visual`. */
export interface RenderOut {
  /** No visual failed and the data loaded. */
  ok: boolean
  report: string
  page: RenderedPageInfo
  /** The rendered visual (`render.visual`). */
  visual?: string | null
  /** `svg` or `png`. */
  format: RenderFormat
  /** The SVG document (inline SVG renders). */
  svg?: string | null
  /** The PNG, base64 (inline PNG renders). */
  pngBase64?: string | null
  /** The written file (with `outputPath`). */
  outputPath?: string | null
  /** Size of the SVG or PNG in bytes. */
  bytes: number
  /** PNG size in pixels. */
  pixelWidth?: number | null
  pixelHeight?: number | null
  summary: VisualCounts
  /** Every visual of the page (or the one visual), in page order. */
  visuals: VisualStatusOut[]
  /** Slicer selections applied. */
  slicers: SlicerOut[]
  /** What the data looked like (failed or never-loaded tables). */
  data?: RefreshCounts | null
  /** Query + render + encode wall time. */
  durationMs: number
}

export interface RenderPageParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report (default: the first). */
  report?: string | null
  /**
   * Page: internal name, display name, 1-based index or a unique part of
   * the display name (default: the active page).
   */
  page?: string | null
  /** `svg` (default) or `png`. */
  format?: RenderFormat
  /** PNG pixels per page unit (default 1; greater than 0, at most 16). */
  scale?: number | null
  /** Slicer selections replacing the saved ones. */
  slicers?: SlicerParam[]
  /** Write the output to this file instead of returning it inline. */
  outputPath?: string | null
  /** Replace an existing `outputPath`. */
  overwrite?: boolean
}

export interface RenderVisualParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /** The visual's name (see `report.visuals`). */
  visual: string
  format?: RenderFormat
  scale?: number | null
  slicers?: SlicerParam[]
  outputPath?: string | null
  overwrite?: boolean
}

/** The rendered page. */
export interface RenderedPageInfo {
  /** 1-based position in the report. */
  index: number
  name: string
  displayName: string
  /** Page size in page units. */
  width: number
  height: number
}

/** The journaled command that could not be replayed. */
export interface ReplayFailureOut {
  /** Its position in the journal (0-based). */
  index: number
  command: string
  /** The error code (`invalidParams`, `notFound`, …). */
  code: string
  message: string
}

export interface ReportBookmarksOut {
  report: string
  /** Bookmarks in the Bookmarks pane's order, groups flattened. */
  bookmarks: BookmarkOut[]
}

/** A report of an open document. */
export interface ReportBrief {
  name: string
  pages: number
}

export interface ReportFiltersOut {
  report: string
  /** Page internal name, when a page was given. */
  page?: string | null
  /**
   * The filters as column filters (pass them to `measures.values` or
   * `dax.query`), and those that cannot be translated.
   */
  filters: FilterSpecOut
}

export interface ReportFiltersParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report (default: the first). */
  report?: string | null
  /**
   * Also translate this page's filters: internal name, display name,
   * 1-based index or a unique part of the display name. Default: report
   * filters only.
   */
  page?: string | null
}

/** A report of the document. */
export interface ReportInfoOut {
  /** 1-based position. */
  index: number
  name: string
  datasetReference: DatasetReferenceOut
  baseTheme?: string | null
  customTheme?: string | null
  /** Internal name of the page shown first. */
  activePage?: string | null
  pages: number
  visuals: number
  /** Report-level filters. */
  filters: FilterOut[]
}

export interface ReportItemOut {
  path: string
  /** `pbir`, `pbirLegacy`, `legacyLayout` or `unknown`. */
  flavour: string
  /** `byPath`, `byConnection` or `unknown`. */
  dataset: string
  datasetPath?: string | null
  displayName?: string | null
}

export interface ReportListOut {
  reports: ReportInfoOut[]
}

export interface ReportOut {
  name: string
  datasetReference: DatasetReferenceOut
  baseTheme?: string | null
  customTheme?: string | null
  /** Internal name of the page shown on open. */
  activePage?: string | null
  /** Report-level filters (apply to every page). */
  filters: FilterOut[]
  /** Pages in display order. */
  pages: PageOut[]
}

export interface ReportPagesOut {
  report: string
  pages: PageInfoOut[]
}

export interface ReportParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * Report name (exact, case-insensitive, or a unique part; or 1-based
   * index). Default: the first report.
   */
  report?: string | null
}

export interface ReportVisualsOut {
  report: string
  /** Page internal name. */
  page: string
  pageDisplayName: string
  /** Visuals in page order: type, position, bound fields, filters. */
  visuals: VisualOut[]
}

export interface ResetPropertyParams {
  docId: string
  report?: string | null
  page?: string | null
  visual: string
  object: string
  property: string
  /** For `perMeasure` properties: the measure's selector. */
  selector?: JsonValue
}

export interface ResizeVisualParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Report: name (exact, case-insensitive, or a unique part) or 1-based index. Default: the first report. */
  report?: string | null
  /** Page: internal name, display name, 1-based index or a unique part of the display name. Default: the active page. */
  page?: string | null
  /** The visual's name (see `report.visuals`). */
  visual: string
  /** New width (page units, > 0); unchanged when absent. */
  width?: number | null
  /** New height (> 0); unchanged when absent. */
  height?: number | null
  /** New left edge, for a resize from the left side; unchanged when absent. */
  x?: number | null
  /** New top edge, for a resize from the top side; unchanged when absent. */
  y?: number | null
}

/** A column of a tabular result. */
export interface ResultColumnOut {
  name: string
  /**
   * Model data type (`string`, `int64`, `double`, `decimal`, `dateTime`,
   * `boolean`) or the Arrow type for computed columns.
   */
  dataType: string
  /** The model format string, when the column is a model column. */
  formatString?: string | null
}

/** Who wrote a chat message. */
export type Role = 'system' | 'user' | 'assistant'

export interface RoleCreateParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * The role name, not used by another role (default `Untitled`,
   * numbered when taken).
   */
  name?: string | null
  description?: string | null
  /**
   * `read` (default, as Power BI Desktop), `readRefresh`, `refresh`,
   * `administrator` or `none`.
   */
  modelPermission?: string | null
  /**
   * Members as text (user or group names; usually assigned in the Power
   * BI service).
   */
  members?: string[]
  /** Table filters, one per table. */
  tablePermissions?: TablePermissionParam[]
}

export interface RoleDeleteParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The role to delete (its name, case-insensitive). */
  role: string
}

/** Result of a role edit. */
export interface RoleEditOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * Problems that did not stop the edit (a filter whose DAX does not
   * parse: "View as" with the role shows no rows until it is fixed);
   * absent when none.
   */
  warnings?: string[]
  /** The role after the edit (absent after `security.role.delete`). */
  role?: SecurityRoleOut | null
  /**
   * The "View as" state after the edit (it follows renamed and deleted
   * roles and applies changed filters at once).
   */
  viewAs: ViewAsOut
}

export interface RoleOut {
  name: string
  description?: string | null
  modelPermission?: string | null
  tablePermissions: TablePermissionOut[]
}

export interface RoleUpdateParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The role to change (its name, case-insensitive). */
  role: string
  /** A new name, not used by another role (rename). */
  name?: string | null
  /** The description (`null` or empty clears it). */
  description?: string | null
  /** `read`, `readRefresh`, `refresh`, `administrator` or `none`. */
  modelPermission?: string | null
  /**
   * The members as text, replacing the list (`[]` removes them all);
   * kept members keep their member type and identity provider.
   */
  members?: string[] | null
}

/** How the rules of a filter combine. */
export type RuleJoin = 'and' | 'or'

/** A comparison of a filter rule. */
export type RuleOperator = 'equals' | 'notEquals' | 'greaterThan' | 'greaterThanOrEqual' | 'lessThan' | 'lessThanOrEqual' | 'in' | 'notIn' | 'contains' | 'isBlank' | 'isNotBlank'

/** How one rule went. */
export interface RuleOutcomeOut {
  ruleId: string
  ruleName: string
  category: string
  /** `error`, `warning` or `info`. */
  severity: string
  severityLevel: number
  /** `built-in` or the rule file it came from. */
  source: string
  /** `evaluated`, `partial`, `unsupported` or `skipped`. */
  status: string
  /** Objects the rule was evaluated on. */
  objects: number
  findings: number
  /** Why the rule is `partial`, `unsupported` or `skipped`. */
  reason?: string | null
  /** The rule's expression, when it is `partial` or `unsupported`. */
  expression?: string | null
  /** The rule's `FixExpression`, reported as is (never applied). */
  fixExpression?: string | null
}

/** A value of a filter rule. */
export type RuleValue = string | number | boolean

/**
 * Scroll position and range of a table / matrix body, a slicer's list or
 * tiles, or a card.
 */
export interface ScrollOut {
  x: number
  y: number
  maxX: number
  maxY: number
  /** The scrolling area. */
  viewport: RectOut
}

/** Which way row-level security filters cross a relationship. */
export type SecurityFilterParam = 'oneDirection' | 'none' | 'bothDirections'

/** A security role of the model. */
export interface SecurityRoleOut {
  name: string
  description?: string | null
  /**
   * `read`, `readRefresh`, `administrator`, `none`, … (absent when the
   * model does not say).
   */
  modelPermission?: string | null
  /**
   * Table permissions with their DAX row filters (rows for which the
   * filter is TRUE are visible), in model order.
   */
  tablePermissions: TablePermissionOut[]
  /**
   * Members listed in the model (absent when it lists none: members are
   * usually assigned in the Power BI service).
   */
  members?: number | null
  /** The members' names as text, in model order (absent when none). */
  memberNames?: string[]
  /**
   * A filter calls `USERPRINCIPALNAME()`, `USERNAME()`, `USEROBJECTID()`
   * or `CUSTOMDATA()`: view it with a `userName` (Desktop's "Other
   * user").
   */
  dynamic: boolean
}

export interface SecurityRolesOut {
  /**
   * The model's roles, in model order (empty without row-level
   * security).
   */
  roles: SecurityRoleOut[]
  /** The current "View as" state. */
  viewAs: ViewAsOut
}

export interface SecurityViewAsOut {
  /** The view now in effect. */
  viewAs: ViewAsOut
  /**
   * Visible rows per table, in model order (without the tables
   * object-level security hides).
   */
  tables: VisibleTableOut[]
  /**
   * Data generation after the change (bumped when the view changed:
   * cached results and renders are stale).
   */
  generation: number
}

export interface SecurityViewAsParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * Roles whose row filters apply (role names, case-insensitive); a row
   * is visible if any role allows it. Empty with no `userName`, no
   * `customData` and no `perspective`: stop viewing as (all rows again).
   */
  roles: string[]
  /**
   * The effective user ("Other user"): what `USERPRINCIPALNAME()` and
   * `USERNAME()` return, for dynamic roles. Without roles it only sets
   * the user.
   */
  userName?: string | null
  /** What `CUSTOMDATA()` returns. */
  customData?: string | null
  /**
   * A perspective (name, case-insensitive) whose objects the Data pane
   * lists. It restricts no query and no row: perspectives are not
   * security, as in Analysis Services.
   */
  perspective?: string | null
  /**
   * A culture (name, case-insensitive) whose translated captions the
   * Data pane and the visuals show. It restricts no query and no row.
   */
  culture?: string | null
}

/** A selection expression of a calculation group. */
export interface SelectionExpressionParam {
  /** The DAX expression; `SELECTEDMEASURE()` is the measure. */
  expression: string
  /** A DAX expression returning the format string of its results. */
  formatStringDefinition?: string | null
  description?: string | null
}

/** Kind of a Filters pane selection card. */
export type SelectionKind = 'slicer' | 'crossFilter' | 'drillthrough'

/** A slicer selection or the cross-filter, as a Filters pane card. */
export interface SelectionOut {
  /** Slicer, or the cross-filter source visual. */
  visual: string
  kind: SelectionKind
  label: string
  /** `Table[Column]` of each field. */
  fields: string[]
  /** `is West or East`, `is not Online`, … */
  summary: string
}

export interface SetMeasureExpressionParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** Stable measure id returned by `model.measures`. */
  measureId: number
  /** The replacement DAX expression. */
  expression: string
}

export interface SetObjectDescriptionParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * The object's id (instead of `table`): any model object with a
   * description (tables, columns, measures, hierarchies, roles, …).
   */
  objectId?: number | null
  /** The table, or the table of `column` / `measure`. */
  table?: string | null
  /** A column of `table`. */
  column?: string | null
  /** A measure of `table`. */
  measure?: string | null
  /** The description; absent, `null` or empty clears it. */
  text?: string | null
}

export interface SetObjectPermissionParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The role (its name, case-insensitive). */
  role: string
  /** The secured table. */
  table: string
  /** The table's object-level security (absent: unchanged). */
  metadataPermission?: ObjectPermissionParam | null
  /** Column settings to apply, in order (others unchanged). */
  columnPermissions?: ColumnPermissionParam[]
}

export interface SetPropertyParams {
  docId: string
  report?: string | null
  page?: string | null
  visual: string
  /** Formatting object (`title`, `legend`, `valueAxis`, …). */
  object: string
  /** Property of the object (`show`, `fontSize`, …). */
  property: string
  /**
   * The value: boolean, number, text, or a color (`"#RRGGBB"` or
   * `{"themeColor": id, "percent": p}`), as listed by
   * `report.visual.formatCatalog`.
   */
  value: JsonValue
  /**
   * For `perMeasure` properties: the measure's selector from the catalog
   * (`{"metadata": "Sum(Sales.Amount)"}`).
   */
  selector?: JsonValue
}

export interface SetTablePermissionParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The role (its name, case-insensitive). */
  role: string
  /** The filtered table. */
  table: string
  /**
   * The DAX row filter (a row is visible when it is TRUE); `null` or
   * empty clears the table's filter. Give this or `rules`.
   */
  filterExpression?: string | null
  /**
   * Simple rules compiled to the DAX filter, instead of
   * `filterExpression`.
   */
  rules?: FilterRuleParam[] | null
  /** How `rules` combine (default `and`). */
  ruleJoin?: RuleJoin | null
}

export interface SettingsSetOut {
  settings: AiSettings
  /** Consents dropped because their provider or endpoint changed. */
  consentsDropped: number
  settingsPath?: string | null
}

/** Fields to change; absent fields keep their value. */
export interface SettingsSetParams {
  /** Turn AI on or off. */
  enabled?: boolean | null
  /**
   * Replace the provider list (keys are never part of it). Consents of
   * removed providers or changed endpoints are dropped.
   */
  providers?: ProviderSettings[] | null
  /** Default provider id (`""` clears it). */
  defaultProvider?: string | null
  /** Replace the per-capability limits. */
  limits?: { [key: string]: CapabilityLimits } | null
  /** Most sample rows per request (0 = none, at most 100). */
  sampleRows?: number | null
}

/** A diagnostic severity. */
export type SeverityParam = 'error' | 'warning' | 'info'

/** Two columns with the same name `model.relationship.detect` leaves alone. */
export interface SkippedPairOut {
  from: ColumnParam
  to: ColumnParam
  /**
   * Why: data types that differ, no unique side (many-to-many is never
   * detected), too few matching values, tables already related, or a
   * second active filter path between two tables.
   */
  reason: string
}

/** A slicer selection applied to the render. */
export interface SlicerOut {
  visual: string
  /** Selected values (`null` = BLANK); arrays for multi-field slicers. */
  values: JsonValue[]
  inverted: boolean
  /** A saved non-categorical condition (range, …) applies too. */
  condition: boolean
  /** `report` (saved) or `params`. */
  origin: string
}

/** A slicer selection for the render (replaces the saved selection). */
export interface SlicerParam {
  /** The slicer's visual name. */
  visual?: string | null
  /**
   * Or the slicer's field: display name, column, `Table[Column]`
   * (case-insensitive).
   */
  field?: string | null
  /**
   * Values to select (`null` = BLANK). Empty without `invert`: select
   * all (clears the slicer).
   */
  values?: JsonValue[]
  /** Select everything except `values`. */
  invert?: boolean
}

/** The language of a snippet. */
export type SnippetLanguageOut = 'tmdl' | 'json'

/**
 * An object's text on each side of a diff; a side is absent where the
 * object is.
 */
export interface SnippetOut {
  language: SnippetLanguageOut
  /** The text in what the document is compared with. */
  before?: string | null
  /** The text in the document. */
  after?: string | null
}

/** A column of the same table, by id or by name. */
export type SortByParam = number | string

/** A field a visual can be sorted by. */
export interface SortFieldOut {
  /** The projection's `queryRef` (`canvas.sortVisual`'s `field`). */
  queryRef: string
  /** Display name. */
  label: string
  /** A measure or an aggregated column (sorted descending by default). */
  isValue: boolean
}

/** One key of a visual's current sort. */
export interface SortKeyOut {
  /** `queryRef` of the field (`None` when it is not on the visual). */
  queryRef: string | null
  label: string
  direction: SortOrder
}

/** Sort direction. */
export type SortOrder = 'ascending' | 'descending'

/** Sort order of `data.page`. */
export interface SortParam {
  /** Column name (case-insensitive). */
  column: string
  /** Default `true` (BLANKs first). */
  ascending?: boolean
}

export interface SourceOut {
  /** The path as given on the command line. */
  path: string
  /**
   * Document format: `pbip`, `pbix`, `pbit`, `semanticModelFolder`,
   * `reportFolder`, `bim`, `tmdlFolder`, …
   */
  format: string
  detection: DetectionOut
  /** PBIX/PBIT `Version`, e.g. `1.32`. */
  packageVersion?: string | null
}

/** Where a document's data comes from. */
export type SourceParam = 'auto' | 'query' | 'cache'

/** Outcome of one refresh step. */
export interface StatusOut {
  /** `ok`, `error` or `skipped`. */
  state: string
  /** Error message or skip reason. */
  message?: string | null
  /** Errors: an M or DAX feature DashCraft does not implement. */
  unsupported?: boolean | null
  /** Errors: what to do about it. */
  hint?: string | null
  /** Errors: the table can be loaded from a CSV instead (`data.loadCsv`). */
  csvFallback?: boolean | null
  /**
   * Errors: blob access is offline (no blob map configured); `true` or
   * absent.
   */
  offline?: boolean | null
}

/** How the provider is asked for JSON. */
export type StructuredOutput = 'jsonSchema' | 'jsonObject' | 'none'

/**
 * The cardinality and cross-filter direction Desktop picks from the loaded
 * data for two columns: one-to-one with `bothDirections` when both have
 * unique, non-blank values, many-to-one (or one-to-many) towards the one
 * that has, else many-to-many; `oneDirection` but for one-to-one.
 */
export interface SuggestedRelationshipOut {
  /** `many` or `one`. */
  fromCardinality: string
  /** `many` or `one`. */
  toCardinality: string
  /** `oneDirection` or `bothDirections`. */
  crossFilteringBehavior: string
}

/** A problem found locally in the suggestion. */
export interface SuggestionDiagnostic {
  /** `error` (does not parse) or `warning`. */
  severity: string
  message: string
  /** 1-based position in `expression`. */
  line?: number | null
  column?: number | null
  /** What the parser expected there. */
  expected?: string[]
}

/** The suggestion's value, evaluated locally. */
export interface SuggestionValue {
  /** Raw value (`null` for BLANK or on error). */
  value: JsonValue
  formatted?: string | null
  error?: string | null
}

/**
 * How a column summarizes by default in visuals (TOM `SummarizeBy`;
 * Desktop's Summarization: Don't summarize, Sum, Minimum, Maximum, Count,
 * Average, Count (Distinct)).
 */
export type SummarizeByParam = 'none' | 'sum' | 'min' | 'max' | 'count' | 'average' | 'distinctCount'

/** The linguistic schema of a culture. */
export interface SynonymCultureOut {
  /** The culture name, e.g. `en-US`. */
  name: string
  /**
   * Synonyms can be edited: the culture has no linguistic metadata yet
   * or JSON metadata (XML metadata is kept as is).
   */
  editable: boolean
  /** The schema's `Version`. */
  version?: string | null
  /** The schema's `Language`. */
  language?: string | null
  /** The schema's entities, in order. */
  entities: SynonymEntityOut[]
}

/** An entity of a culture's linguistic schema. */
export interface SynonymEntityOut {
  /** The entity's key in the schema (e.g. `orders.amount`). */
  key: string
  /**
   * What the binding names in the model; absent when the model has no
   * such table, column or measure, or for other bindings (hierarchy
   * levels, filtered entities).
   */
  kind?: SynonymKindOut | null
  /** The bound table. */
  table?: string | null
  /** The bound column or measure. */
  field?: string | null
  state?: string | null
  /** Every term, in order. */
  terms: SynonymTermOut[]
  /** The terms Q&A uses (neither suggested nor deleted), in order. */
  synonyms: string[]
}

/** The kind of object an entity binds to. */
export type SynonymKindOut = 'table' | 'column' | 'measure'

/** A term of an entity. */
export interface SynonymTermOut {
  term: string
  /**
   * `Generated`, `Authored`, `Suggested` or `Deleted` (absent when the
   * schema gives none).
   */
  state?: string | null
  weight?: number | null
}

/** Result of `model.synonyms.set`. */
export interface SynonymsEditOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The culture was added by this edit (the default culture was
   * missing).
   */
  createdCulture?: boolean
  /** The object's synonyms after the edit. */
  synonyms: string[]
  /** The culture's linguistic schema after the edit. */
  culture?: SynonymCultureOut | null
}

export interface SynonymsParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * Only this culture (its name, case-insensitive); absent: every
   * culture.
   */
  culture?: string | null
}

export interface SynonymsSetParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * The culture (its name, case-insensitive). Absent: the model's
   * default culture (`en-US` when it has none), added in the same undo
   * step when the model does not have it yet.
   */
  culture?: string | null
  /** The table, or the table of the column or measure. */
  table: string
  /** A column of `table`. */
  column?: string | null
  /** A measure of `table`. */
  measure?: string | null
  /**
   * The synonyms Q&A should use for the object, in order (an empty list
   * removes them all). Blank and repeated (ignoring case) ones are
   * ignored; at most 256 of at most 512 characters.
   */
  synonyms: string[]
}

/** Result of `model.table.create`. */
export interface TableCreateOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The calculated tables and columns the edit recomputed over the
   * loaded data, in order (absent when none); a failed one has no values
   * until an edit or a refresh computes it again.
   */
  recalculated?: RecalculatedOut[]
  tableId: number
  name: string
  /**
   * The columns, in order, with the data types inferred from the values
   * or the formula.
   */
  columns: CreatedTableColumnOut[]
}

/** Table export format. */
export type TableFormat = 'csv' | 'parquet'

export interface TableOut {
  name: string
  description?: string | null
  isHidden: boolean
  /** `regular`, `calculatedTable`, `calculationGroup` or `remote`. */
  kind: string
  dataCategory?: string | null
  columns: ColumnOut[]
  measures: MeasureOut[]
  partitions: PartitionOut[]
  hierarchies: HierarchyOut[]
}

export interface TablePermissionOut {
  table: string
  /** DAX row filter (omitted with `--no-expressions`). */
  filterExpression?: string | null
  /**
   * Object-level security of the table: `none` (hidden from the role)
   * or `read`; omitted when not set (default).
   */
  metadataPermission?: string | null
  /** Object-level security of the table's columns, in source order. */
  columnPermissions?: ColumnPermissionOut[]
}

/** A table filter of a new role. */
export interface TablePermissionParam {
  /** The filtered table. */
  table: string
  /**
   * The DAX row filter (a row is visible when it is TRUE). Give this or
   * `rules`.
   */
  filterExpression?: string | null
  /**
   * Simple rules compiled to the DAX filter, instead of
   * `filterExpression`.
   */
  rules?: FilterRuleParam[] | null
  /** How `rules` combine (default `and`). */
  ruleJoin?: RuleJoin | null
}

/** Where a table goes in a layout. */
export interface TablePlacement {
  /** The table's name (case-insensitive). */
  table: string
  /**
   * Left of the card in pixels at 100% zoom; absent keeps a placed
   * card's, and places a new card to the right of the others.
   */
  x?: number | null
  /** Top of the card; absent like `x`. */
  y?: number | null
}

/** One table of a refresh. */
export interface TableRefreshOut {
  name: string
  /** `m`, `calculated`, `pbix`, `cache`, `manual` or `skipped`. */
  kind: string
  /** Rows after the step (the previous data if it failed). */
  rows: number
  durationMs: number
  status: StatusOut
  /** Calculated columns recomputed for this table. */
  columns: ColumnRefreshOut[]
}

/** Result of `model.table.update`. */
export interface TableUpdateOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The table and what depends on it, recomputed over the loaded data,
   * in order (absent when none); a failed one has no values until an
   * edit or a refresh computes it again.
   */
  recalculated?: RecalculatedOut[]
  tableId: number
  name: string
  /** The columns after the edit, in order. */
  columns: CreatedTableColumnOut[]
  /** The columns the new expression added (absent when none). */
  addedColumns?: string[]
  /**
   * The columns the new expression no longer returns, removed (absent
   * when none).
   */
  removedColumns?: string[]
}

export interface TemplateApplyOut {
  /** The template written. */
  id: string
  /** The output folder. */
  outDir: string
  /** The project's `.pbip` file, relative to `outDir`. */
  pbip: string
  /** Files written, relative to `outDir`. */
  files: string[]
  /** Bytes written. */
  bytes: number
  /** The opened document, with `open`. */
  document?: DocSummary | null
}

export interface TemplateApplyParams {
  /** The template id from `template.list` (case-insensitive). */
  id: string
  /**
   * Output folder (created if missing; must be empty unless
   * `overwrite`).
   */
  outDir: string
  /**
   * Write into a non-empty folder (files with the same paths are
   * replaced).
   */
  overwrite?: boolean
  /**
   * Open the written project (as `doc.open` with its defaults) and
   * return its summary in `document`.
   */
  open?: boolean
}

/** A built-in report template. */
export interface TemplateInfo {
  /** The id to pass to `template.apply` (`retail`, `finance-pnl`, …). */
  id: string
  /** Category id: `sales`, `finance`, `operations`, `people` or `public`. */
  category: string
  /** Category, for people (`Sales and marketing`, …). */
  categoryName: string
  /** Template name, for people. */
  name: string
  /** What the report shows, in a sentence or two. */
  description: string
  /** Page names, in order. */
  pages: string[]
  /** The day the synthetic data runs to (ISO date). */
  asOf: string
  /** The project's `.pbip` file, relative to the output folder. */
  pbip: string
}

export interface TemplateListOut {
  source: TemplateSource
  /** Templates in gallery order. */
  templates: TemplateInfo[]
}

export interface TemplateListParams {
  /**
   * Only this category (`sales`, `finance`, `operations`, `people`,
   * `public`; case-insensitive).
   */
  category?: string | null
}

/** Where the templates come from. */
export interface TemplateSource {
  /** The project they were ported from. */
  project: string
  /** Its commit. */
  commit: string
}

/**
 * A cursor in a DAX text: `offset`, `utf16Offset`, or `line` with
 * `column`.
 */
export interface TextPositionIn {
  /** UTF-8 byte offset (rounded down to a character boundary). */
  offset?: number | null
  /** UTF-16 code-unit offset (JavaScript string index). */
  utf16Offset?: number | null
  /** 1-based line (lines end at `\n`); needs `column`. */
  line?: number | null
  /**
   * 1-based column in characters; past the end of the line means its
   * end.
   */
  column?: number | null
}

/** A position in the checked text. */
export interface TextPositionOut {
  /** UTF-8 byte offset. */
  offset: number
  /** UTF-16 code-unit offset (JavaScript string index). */
  utf16Offset: number
  /** 1-based line (lines end at `\n`). */
  line: number
  /** 1-based column, in characters. */
  column: number
}

/** A theme color swatch. */
export interface ThemeColorOut {
  colorId: number
  /** `#RRGGBB` in the report's theme. */
  hex: string
  label: string
}

export interface TmdlCompleteOut {
  /** Start of the word a chosen item replaces (the cursor when nothing is typed yet). */
  start: TextPositionOut
  /** End (exclusive) of the replaced word. */
  end: TextPositionOut
  /** The typed text the items match. */
  prefix: string
  /**
   * Best match first: the same word, then words that start with the prefix, then a word
   * part that does, then words that contain it. Keywords are those of the object the line
   * belongs to, accepted at the database's compatibility level, without properties already
   * set or properties after a child object; after `keyword:` the values of its type; after
   * a reference keyword the objects it may name. Empty inside expressions.
   */
  items: TmdlCompletionItemOut[]
  /** More items matched than `maxItems`. */
  incomplete: boolean
}

export interface TmdlCompleteParams {
  /** The TMDL text being edited. */
  text: string
  /** The cursor. */
  position: TextPositionIn
  /**
   * The text's path relative to the `definition` folder; the file of `files` with this path
   * is replaced by `text`.
   */
  path?: string | null
  /**
   * The other files of the model's `definition` folder: their tables, columns, measures and
   * other objects are suggested where a reference names one, and their `database` sets the
   * compatibility level.
   */
  files?: TmdlFileIn[]
  /** Most items returned, best first (default 100, at most 1000). */
  maxItems?: number
}

/** One suggestion. */
export interface TmdlCompletionItemOut {
  /** What is shown (`dataType`, `'Order Lines'.Quantity`). */
  label: string
  kind: TmdlItemKind
  /**
   * The text that replaces `start`..`end`: a keyword with `: `, ` ` or ` = ` after it on an
   * otherwise empty line, a name quoted as TMDL writes it.
   */
  insertText: string
  /** A keyword's forms (`dataType: <value>`), a value's enumeration, what a name is. */
  detail: string
  /** What a keyword takes and needs, or a declared object's `///` description. */
  description?: string | null
}

/** Where a referenced object is declared. */
export interface TmdlDeclarationOut {
  /** The file's `path`; `path` of the parameters (or absent) for the text itself. */
  path?: string | null
  /** 1-based line of the declaration. */
  line: number
}

/** One problem in a file. */
export interface TmdlDiagnosticOut {
  /** The file's `path`. */
  path: string
  /** `error` (Microsoft's TMDL reader rejects the files) or `warning`. */
  severity: string
  /**
   * `TMDL101` unknown keyword, `TMDL102` keyword of another object, `TMDL103` wrong form,
   * `TMDL104` above the compatibility level, `TMDL105` invalid value, `TMDL106` duplicate
   * property, `TMDL107` conflicting declarations, `TMDL108` unresolved reference, `TMDL109`
   * property after a child object, `TMDL110` syntax, `TMDL111` lines under a property,
   * `TMDL112` invalid `ref`, `TMDL113` second model; warnings: `TMDL120` `ref` to an
   * undeclared object, the parser's `TMDL006` (orphan `///`) and `TMDL007` (mixed
   * indentation).
   */
  code: string
  message: string
  /** Start of the text the problem covers. */
  start: TextPositionOut
  /** End (exclusive). */
  end: TextPositionOut
  /** A replacement for the range: the closest keyword, value or name. */
  suggestion?: string | null
}

export interface TmdlDiagnosticsOut {
  /** No errors (warnings allowed). */
  ok: boolean
  /** By file (in input order), then position; at most 1000. */
  diagnostics: TmdlDiagnosticOut[]
}

export interface TmdlDiagnosticsParams {
  /**
   * The files to check: a whole `definition` folder (references between files are then
   * resolved) or single files (only their own structure and values are checked).
   */
  files: TmdlFileIn[]
}

/** One TMDL file. */
export interface TmdlFileIn {
  /**
   * The path relative to the model's `definition` folder (`tables/Orders.tmdl`); it names
   * the file in diagnostics.
   */
  path: string
  /** The file's text. */
  text: string
}

export interface TmdlFormatOut {
  /** The text parses (else `text` is the input unchanged and `diagnostic` says why). */
  ok: boolean
  /** The formatted text; every line ends with a line ending. */
  text: string
  /** `text` differs from the input. */
  changed: boolean
  /** The syntax error (`TMDL110`) when `ok` is false. */
  diagnostic?: TmdlDiagnosticOut | null
}

export interface TmdlFormatParams {
  /** One `.tmdl` file's text. */
  text: string
  /**
   * Indent with this many spaces per level (1 to 16); absent: with tabs, as Power BI
   * Desktop does.
   */
  indentWidth?: number | null
  /** The line ending of every line; absent: the text's first one (`lf` when it has none). */
  lineEnding?: TmdlLineEnding | null
}

/** The word under the cursor. */
export interface TmdlHoverInfo {
  kind: TmdlItemKind
  /** The keyword, the value, or the object's name (`'Order Lines'.Quantity`). */
  name: string
  /** Start of the hovered word. */
  start: TextPositionOut
  /** End (exclusive). */
  end: TextPositionOut
  /**
   * A keyword's forms, value type and compatibility level; an enumeration's values; a
   * referenced object's `///` description and declaration line, as Markdown.
   */
  markdown: string
  /** Where the object a reference names is declared. */
  declaration?: TmdlDeclarationOut | null
}

export interface TmdlHoverOut {
  /** Absent when there is nothing to describe at the cursor. */
  hover?: TmdlHoverInfo | null
}

export interface TmdlHoverParams {
  /** The TMDL text. */
  text: string
  /** The cursor. */
  position: TextPositionIn
  /**
   * The text's path relative to the `definition` folder; the file of `files` with this path
   * is replaced by `text`.
   */
  path?: string | null
  /**
   * The other files of the model's `definition` folder, where referenced objects are
   * declared.
   */
  files?: TmdlFileIn[]
}

/** What a suggestion or a hovered word is. */
export type TmdlItemKind = 'table' | 'column' | 'measure' | 'hierarchy' | 'object' | 'property' | 'value' | 'objectType' | 'name'

/** A line ending. */
export type TmdlLineEnding = 'lf' | 'crlf'

/** One line of a data point tooltip. */
export interface TooltipLineOut {
  label: string
  value: string
}

export interface TooltipOut {
  /** Label/value lines; empty when the hit has no tooltip. */
  lines: TooltipLineOut[]
}

/** A report-page tooltip rendered for a hovered data point. */
export interface TooltipPageOut {
  /** Internal name of the tooltip page. */
  page: string
  displayName: string
  /** Page size (page units). */
  width: number
  height: number
  /** The rendered page. */
  svg: string
  /** Parts of the hovered point's filter context not applied. */
  notApplied?: string[]
  /** Visuals of the tooltip page that failed, as `visual: message`. */
  errors?: string[]
  durationMs: number
}

/** An object of the model that can be translated. */
export interface TranslatableObjectOut {
  kind: TranslationKindOut
  table?: string | null
  hierarchy?: string | null
  name: string
  /** Hidden in report view (the object or its table). */
  hidden?: boolean
  /**
   * It has a display folder to translate (columns, measures and
   * hierarchies).
   */
  hasDisplayFolder: boolean
}

/** The kind of a translatable object. */
export type TranslationKindOut = 'model' | 'table' | 'column' | 'measure' | 'hierarchy' | 'level'

/** The translations of one object. */
export interface TranslationOut {
  kind: TranslationKindOut
  /** The table of a column, measure, hierarchy or level. */
  table?: string | null
  /** The hierarchy of a level. */
  hierarchy?: string | null
  /** The object's name (the model's name for the model). */
  name: string
  caption?: string | null
  description?: string | null
  displayFolder?: string | null
}

export interface TranslationSetParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The culture (its name, case-insensitive). */
  culture: string
  /**
   * The table, or the table of the column, measure, hierarchy or level.
   * Absent: the model itself.
   */
  table?: string | null
  /** A column of `table`. */
  column?: string | null
  /** A measure of `table`. */
  measure?: string | null
  /** A hierarchy of `table` (with `level`: a level of it). */
  hierarchy?: string | null
  /** A level of `hierarchy`. */
  level?: string | null
  /** The translated caption (`null` or empty clears it). */
  caption?: string | null
  /** The translated description (`null` or empty clears it). */
  description?: string | null
  /**
   * The translated display folder of a column, measure or hierarchy
   * (`null` or empty clears it).
   */
  displayFolder?: string | null
}

/** A filter that could not be applied. */
export interface UnsupportedFilterOut {
  name: string
  /** `Categorical`, `Advanced`, `TopN`, `Slicer`, `CrossFilter`, … */
  kind: string
  field?: string | null
  /** Why it was not applied. */
  reason: string
}

export interface UpdateCalcGroupParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The table's id (instead of `table`). */
  tableId?: number | null
  /** The calculation group's table name. */
  table?: string | null
  /** Unique in the model. */
  precedence?: number | null
  /** The table's description (`""` clears it). */
  description?: string | null
  /**
   * Applied when several items, or none that exists, are selected
   * (`null` clears it).
   */
  multipleOrEmptySelectionExpression?: SelectionExpressionParam | null
  /** Applied when the group's column is not filtered (`null` clears it). */
  noSelectionExpression?: SelectionExpressionParam | null
}

export interface UpdateCalcItemParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The table's id (instead of `table`). */
  tableId?: number | null
  /** The calculation group's table name. */
  table?: string | null
  /** The item's current name. */
  item: string
  /**
   * A new name, unique in the group. DAX and report filters naming the
   * item's old value are not rewritten.
   */
  name?: string | null
  expression?: string | null
  /** `""` clears it. */
  description?: string | null
  /**
   * A DAX expression returning the format string of the item's results
   * (`""` clears it).
   */
  formatStringDefinition?: string | null
}

export interface UpdateColumnParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The column's id (instead of `table` and `column`). */
  columnId?: number | null
  /** The column's table. */
  table?: string | null
  /** The column's name. */
  column?: string | null
  /**
   * A calculated column's new DAX expression. Without `dataType` the data
   * type is inferred again from its values (after the automatic first
   * load), else from the formula when no rows are loaded or every value
   * is blank (kept when neither decides).
   */
  expression?: string | null
  /**
   * The data type of a calculated column, or of a data column: its
   * loaded values are converted as the next refresh loads them (numbers
   * rounded half to even to whole numbers, text read as en-US numbers and
   * dates, values written as text as M's `Text.From` writes them, whole
   * numbers with every digit) and, like Desktop, the first value that
   * does not convert refuses the change ("Cannot convert value 'x' of
   * type Text to type Number."). Undo restores the exact values. A
   * calculated table's columns get their type from its expression.
   */
  dataType?: DataTypeParam | null
  /** The format string; empty clears it. */
  formatString?: string | null
  /**
   * The format as Desktop's Formatting controls choose it (preset,
   * currency, thousands separator, decimal places; a date/time format for
   * a date column), instead of `formatString`: writes Desktop's format
   * string and its `PBI_FormatHint` annotation.
   */
  format?: FormatSpec | null
  /** The display folder; empty clears it. */
  displayFolder?: string | null
  /** The description; empty clears it. */
  description?: string | null
  isHidden?: boolean | null
  /**
   * The column of the same table it sorts by (Desktop's Sort by column),
   * by id or by name; `null` or `""` clears it. Like Desktop, it is
   * refused when the loaded data has two values of it for one value of
   * the column, and when it would make a circular sort-by chain.
   */
  sortByColumn?: SortByParam | null
  /**
   * How visuals summarize it by default; `null` clears it. Records the
   * choice as the user's (`SummarizationSetBy = User`).
   */
  summarizeBy?: SummarizeByParam | null
  /** What its values are (map roles, links, images); `null` clears it. */
  dataCategory?: DataCategoryParam | null
  /**
   * Whether it is the table's key (Desktop's Is key); a table has at most
   * one.
   */
  isKey?: boolean | null
}

export interface UpdateEnterDataParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The table's id (instead of `table`). */
  tableId?: number | null
  /** The table's name. */
  table?: string | null
  /**
   * The columns, in order (at least one). A column named like one of the
   * query's (case-insensitively) keeps its model column; others are
   * added, and model columns of query columns left out are removed
   * (refused while a relationship, hierarchy or sort order uses one).
   */
  columns: EnterDataColumnParam[]
  /** The rows: one value per column, as text (`null`: blank). */
  rows?: Array<Array<string | null>>
}

export interface UpdateFieldParameterParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The table's id (instead of `table`). */
  tableId?: number | null
  /** The field parameter's table name. */
  table?: string | null
  /**
   * The new fields, in order (at least one): they replace the
   * parameter's, numbered 0, 1, ….
   */
  fields?: FieldParameterFieldParam[] | null
  /** The table's description (`""` clears it). */
  description?: string | null
}

export interface UpdateGroupParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The group column's id (instead of `table` and `column`). */
  columnId?: number | null
  /** The group column's table. */
  table?: string | null
  /** The group column. */
  column?: string | null
  /**
   * A new name for the group column (DAX that refers to it is
   * rewritten).
   */
  name?: string | null
  /** New groups of a list group (replaces the definition, with `other`). */
  groups?: GroupParam[] | null
  /**
   * With `groups`: the name of the group of the other values (absent:
   * they keep their own value).
   */
  other?: string | null
  /** A new bin size (replaces the definition, with `unit`). */
  binSize?: number | null
  /** A new bin count (the size is computed from the loaded values). */
  binCount?: number | null
  /** The unit of `binSize` (see `model.group.create`). */
  unit?: BinUnitParam | null
}

export interface UpdateHierarchyParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The hierarchy's id (instead of `table` and `hierarchy`). */
  hierarchyId?: number | null
  /** The hierarchy's table. */
  table?: string | null
  /** The hierarchy's name. */
  hierarchy?: string | null
  /**
   * A new name: not a column, measure or other hierarchy of the table.
   * Report fields that use the hierarchy follow.
   */
  name?: string | null
  /** The description; empty clears it. */
  description?: string | null
  /** The display folder (`A\B` nests); empty clears it. */
  displayFolder?: string | null
  isHidden?: boolean | null
  /**
   * All the levels in their new order, top first: kept levels by
   * `levelId`, new ones by column; levels left out are removed. Omitted:
   * the levels stay as they are.
   */
  levels?: UpdateLevelParam[] | null
}

/**
 * A level of `model.hierarchy.update`: one of the hierarchy's levels
 * (`levelId`), or a new one on a column of the hierarchy's table.
 */
export interface UpdateLevelParam {
  /**
   * A level of the hierarchy to keep (renamed with `name`); omitted for a
   * new level.
   */
  levelId?: number | null
  /**
   * The level's column by name: required for a new level (or
   * `columnId`), moves a kept level to another column.
   */
  column?: string | null
  /** The level's column by id, instead of `column`. */
  columnId?: number | null
  /** The level name; a new level is named after its column when omitted. */
  name?: string | null
}

export interface UpdateMeasureParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The measure's id (instead of `table` and `measure`). */
  measureId?: number | null
  /** The measure's table. */
  table?: string | null
  /** The measure's name. */
  measure?: string | null
  /** The new DAX expression. */
  expression?: string | null
  /** The static format string; empty clears it. */
  formatString?: string | null
  /**
   * The format as Desktop's Formatting controls choose it (preset,
   * currency, thousands separator, decimal places), instead of
   * `formatString`: writes Desktop's format string and its
   * `PBI_FormatHint` annotation. On a measure with a dynamic format
   * string, also give `formatStringDefinition: ""`.
   */
  format?: FormatSpec | null
  /**
   * The DAX of a dynamic format string (Desktop's Format: Dynamic),
   * evaluated for each value; replaces the static format string. Empty
   * clears it.
   */
  formatStringDefinition?: string | null
  /** The display folder; empty clears it. */
  displayFolder?: string | null
  /** The description; empty clears it. */
  description?: string | null
  isHidden?: boolean | null
}

export interface UpdateRelationshipParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The relationship's id from `model.relationships` (instead of `name`). */
  relationshipId?: number | null
  /** The relationship's name (case-insensitive). */
  name?: string | null
  fromCardinality?: CardinalityParam | null
  toCardinality?: CardinalityParam | null
  crossFilteringBehavior?: CrossFilterParam | null
  /**
   * How row-level security filters cross it; `bothDirections` needs
   * `crossFilteringBehavior: bothDirections`.
   */
  securityFilteringBehavior?: SecurityFilterParam | null
  /**
   * Two tables have at most one active relationship: deactivate the
   * other one first (both in one `doc.applyEdits` for one undo step).
   */
  isActive?: boolean | null
}

export interface UpdateTableParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The table's id (instead of `table`). */
  tableId?: number | null
  /** The table's name. */
  table?: string | null
  /**
   * A calculated table's new DAX expression. A column its result still
   * has (the same source column, else the same name) keeps its ID, name
   * and properties; the result's other columns are added and the ones
   * it no longer has are removed (refused while a relationship,
   * hierarchy or sort order uses one).
   */
  expression?: string | null
  /** The description; empty clears it. */
  description?: string | null
  isHidden?: boolean | null
}

export interface UpdateWhatIfParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The table's id (instead of `table`). */
  tableId?: number | null
  /** The what-if parameter's table name. */
  table?: string | null
  /** The new data type (default: unchanged). */
  dataType?: WhatIfDataTypeArg | null
  minimum?: number | null
  maximum?: number | null
  increment?: number | null
  /** The new default. */
  default?: number | null
  /**
   * Remove the default (the measure returns blank without a single
   * selection).
   */
  clearDefault?: boolean
  /** The table's description (`""` clears it). */
  description?: string | null
}

/** Token counts reported by the provider. */
export interface Usage {
  promptTokens?: number | null
  completionTokens?: number | null
}

export interface ValidateRelationshipParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /**
   * The edit to check, as `model.relationship.create`, `.update` or
   * `.delete` would make it.
   */
  edit: RelationshipEditParam
}

/** The "View as" state of a document. */
export interface ViewAsOut {
  /**
   * A view is applied: queries see only the rows `roles` allow, as
   * `userName`, and/or the Data pane lists only `perspective`'s objects.
   */
  active: boolean
  /** The roles applied (model spelling); empty when only a user is set. */
  roles: string[]
  /** What `USERPRINCIPALNAME()` and `USERNAME()` return. */
  userName?: string | null
  /** What `CUSTOMDATA()` returns. */
  customData?: string | null
  /**
   * Why the view shows no rows at all: its role filters could not be
   * re-applied after a refresh or a derived column change (it fails
   * closed).
   */
  error?: string | null
  /**
   * What the roles' object-level security hides (absent when nothing):
   * these objects do not exist for the view's queries, and the Data pane
   * leaves them out.
   */
  hiddenObjects?: HiddenObjectsOut | null
  /**
   * The perspective the view shows (model spelling; absent when none).
   * It restricts no query: perspectives are not security.
   */
  perspective?: string | null
  /**
   * The objects of `perspective` that exist in the model, in model order
   * (a table including all lists all its columns, measures and
   * hierarchies): the Data pane lists only these. Absent without a
   * perspective.
   */
  perspectiveObjects?: PerspectiveTableOut[] | null
  /**
   * The culture whose translated captions the Data pane and the visuals
   * show (model spelling; absent when none). It restricts no query.
   */
  culture?: string | null
  /**
   * The translations of culture, in file order (absent without a
   * culture): the Data pane shows an object's caption instead of its
   * name.
   */
  translations?: TranslationOut[] | null
}

/** A viewport in CSS pixels. */
export interface ViewportParam {
  width: number
  height: number
}

/** Rows of one table under the view. */
export interface VisibleTableOut {
  name: string
  /** Rows visible under the view (all rows when no view is active). */
  rows: number
  /**
   * Rows loaded by the last refresh or CSV load, before row-level
   * security (absent before the first load).
   */
  totalRows?: number | null
  /** Data has been loaded. */
  loaded: boolean
}

/** Visual counts of a render. */
export interface VisualCounts {
  visuals: number
  ok: number
  /** Rendered with filters not applied (or applied approximately). */
  warnings: number
  errors: number
  hidden: number
  /** Data cut at the query limits. */
  truncated: number
}

/** What `export.visualData` exports. */
export type VisualDataMode = 'summarized' | 'underlying'

export interface VisualDataRoleOut {
  name: string
  displayName?: string | null
  kind?: string | null
}

/** Result of visual authoring commands (`visual.add`, `changeType`, field edits). */
export interface VisualEditOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  page: string
  visual: string
  visualType: string
  fields: BoundFieldOut[]
}

/**
 * A visual header's formatting (`visualHeader`): the hover toolbar with
 * Focus mode, drill and More options.
 */
export interface VisualHeaderOut {
  /**
   * `visualHeader.show`: `false` hides the header in reading view
   * (authoring keeps it, as Desktop does).
   */
  show: boolean
  /** Background color (`#RRGGBB`). */
  background?: string | null
  /** Icon color (`#RRGGBB`). */
  foreground?: string | null
}

export interface VisualOut {
  /** Internal name (PBIR folder name / ID). */
  name: string
  /** E.g. `cardVisual`, `slicer`, `tableEx`; `group` for visual groups. */
  visualType: string
  isGroup: boolean
  /** Group display name. */
  displayName?: string | null
  isHidden: boolean
  parentGroupName?: string | null
  position: PositionOut
  /** Bound fields (`queryState` projections), in role order. */
  fields: FieldOut[]
  /** Visual-level filters. */
  filters: FilterOut[]
}

/** Result of `report.visual.move` and `report.visual.resize`. */
export interface VisualPositionOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /** The visual's name. */
  visual: string
  /**
   * The visual's position after the edit (page units, as in
   * `report.visuals`).
   */
  position: PositionOut
  /**
   * For a visual group: the visuals in it whose position changed with
   * it, with their new positions (as in `report.visuals`: stored relative
   * to their group when the file does so).
   */
  members: MemberPositionOut[]
}

/** The sort of a visual (the visual header's "Sort axis"). */
export interface VisualSortOut {
  fields: SortFieldOut[]
  /** Current sort keys, first first (empty: the visual's default order). */
  current: SortKeyOut[]
  /**
   * Sorted differently from the saved report (by `canvas.sortVisual` or
   * a bookmark).
   */
  changed: boolean
}

/** Status of one visual. */
export interface VisualStatusOut {
  name: string
  visualType: string
  /** `ok`, `warning`, `error` or `hidden`. */
  status: string
  /** The query error (the visual shows ⚠). */
  error?: string | null
  warnings?: string[]
  truncated: boolean
  queryMicros: number
  renderMicros: number
}

/** Capability metadata for one data role on a visual type. */
export interface VisualWellOut {
  role: string
  displayName: string
  maxFields: number
  acceptsMeasures: boolean
}

/** Result of `report.visual.wells`. */
export interface VisualWellsOut {
  visualType: string
  hasSeriesYExclusion: boolean
  wells: VisualWellOut[]
}

export interface VisualWellsParams {
  /** PBIR `visualType` (e.g. `clusteredColumnChart`, `card`, `slicer`). */
  visualType: string
}

export interface VpaxColumnOut {
  name: string
  dataType?: string | null
  /** `HASH` or `VALUE`. */
  encoding?: string | null
  cardinality: number
  dataSize: number
  dictionarySize: number
  hierarchiesSize: number
  totalSize: number
  segments: number
  isHidden: boolean
}

export interface VpaxRelationshipOut {
  from: ColumnRefOut
  to: ColumnRefOut
  usedSize: number
  missingKeys: number
  invalidRows: number
}

export interface VpaxStatsOut {
  /** `DaxModel.json` or `DaxVpaView.json`. */
  source: string
  modelName?: string | null
  compatibilityLevel?: number | null
  extractor?: string | null
  extractionDate?: string | null
  lastDataRefresh?: string | null
  /** Bytes. */
  totalSize: number
  tables: VpaxTableOut[]
  relationships: VpaxRelationshipOut[]
}

export interface VpaxTableOut {
  name: string
  rowsCount: number
  columnsSize: number
  userHierarchiesSize: number
  relationshipsSize: number
  tableSize: number
  isHidden: boolean
  columns: VpaxColumnOut[]
}

/** The data type of a what-if parameter. */
export type WhatIfDataTypeArg = 'whole' | 'decimal' | 'fixed'

/** Result of a what-if edit. */
export interface WhatIfEditOut {
  changed: boolean
  revision: number
  dirty: boolean
  changedObjectIds: number[]
  /**
   * The calculated tables and columns the edit recomputed over the
   * loaded data, in order (absent when none).
   */
  recalculated?: RecalculatedOut[]
  /** The parameter after the edit. */
  parameter: WhatIfOut
  /** The single value slider `model.whatIf.create` added. */
  slicer?: WhatIfSlicerOut | null
  /**
   * Notes that did not stop the edit (more values than Power BI Desktop
   * shows in a slicer); absent when none.
   */
  warnings?: string[]
}

/** A what-if parameter: its table, column, measure and range. */
export interface WhatIfOut {
  tableId: number
  /** The table's name. */
  name: string
  description?: string | null
  /** The value column (the one to put on a slicer). */
  column: string
  /**
   * The measure returning the selected value (absent when the model has
   * none).
   */
  measure?: string | null
  /** The measure's home table. */
  measureTable?: string | null
  dataType: WhatIfDataTypeArg
  minimum: number
  maximum: number
  increment: number
  /** The measure's value when no single value is selected (absent: blank). */
  default?: number | null
  /** How many values the table holds. */
  valueCount: number
}

/** The slicer a create added. */
export interface WhatIfSlicerOut {
  /** The report's name. */
  report: string
  /** The page's name. */
  page: string
  /** The slicer's name. */
  visual: string
}

export interface WhatIfTargetParams {
  /** The document id from `doc.open` (`d1`, …). */
  docId: string
  /** The table's id (instead of `table`). */
  tableId?: number | null
  /** The what-if parameter's table name. */
  table?: string | null
}

export interface WorkbookItemOut {
  name: string
  item: string
  /** `sheet` or `table`. */
  kind: string
  hidden: boolean
  columnNames: string[]
  rowCountHint?: number | null
}

/** XLSX reading options. */
export interface XlsxParams {
  /** Worksheet or named Excel table to load (default: first visible item). */
  item?: string | null
  /** Whether worksheet row 1 holds column headers (default `true`). */
  useHeaders?: boolean | null
}

/** Every command: its parameters and result. */
export interface OpsCommands {
  /** Lists every command with its metadata (and JSON Schemas with `schemas`). */
  'commands.list': { params: CommandsListParams; output: CommandsListOut }
  /** One command's metadata, examples and parameter/result JSON Schemas. */
  'commands.describe': { params: CommandsDescribeParams; output: CommandInfo }
  /** Runs ordered steps on the shared workspace; strings like "${d.docId}" reference earlier results named with "as". */
  'commands.batch': { params: CommandsBatchParams; output: CommandsBatchOut }
  /** Content-based format detection of a file or folder (signals, models, reports) without reading it fully. */
  'doc.detect': { params: PathParams; output: DetectOut }
  /** Opens a Power BI file or folder into the workspace (no data loaded yet) and returns its docId and summary. */
  'doc.open': { params: DocOpenParams; output: DocSummary }
  /** Closes an open document and frees its data; unsaved edits require explicit discardChanges. */
  'doc.close': { params: DocCloseParams; output: DocCloseOut }
  /** The open documents of the workspace with their summaries. */
  'doc.list': { params: NoParams; output: DocListOut }
  /** Revision, unsaved edits, undo/redo, whether doc.save can save in place, and the project files changed on disk by other programs since the open or last save. */
  'doc.status': { params: DocParams; output: DocStatusOut }
  /** The project files added, changed or removed on disk by other programs (Git, editors, Power BI Desktop) since the open or last save. */
  'doc.externalChanges': { params: DocParams; output: DocExternalChangesOut }
  /** Rereads an open document from its files (e.g. after external changes), keeping its docId; drops its undo history, loaded data and canvas state. Unsaved edits require explicit discardChanges. */
  'doc.reload': { params: DocReloadParams; output: DocReloadOut }
  /** Semantic diff of a document against its files on disk, another open document or a path: the objects added, removed and changed, with the differing properties. */
  'doc.diff': { params: DocDiffParams; output: DocDiffOut }
  /** Three-way merge of one PBIP file (.tmdl, model.bim, PBIR JSON) by object, as a git merge driver; lists the conflicts. */
  'merge.file': { params: MergeFileParams; output: MergeFileOut }
  /** The recovery journals of unsaved edits left by documents that were not saved or closed (e.g. after a crash). */
  'doc.recovery.list': { params: NoParams; output: RecoveryListOut }
  /** Reopens the document of a recovery journal and replays its unsaved edits; the result is unsaved until doc.save. */
  'doc.recovery.restore': { params: RecoveryIdParams; output: RecoveryRestoreOut }
  /** Deletes a recovery journal and the unsaved edits it holds. */
  'doc.recovery.discard': { params: RecoveryIdParams; output: RecoveryDiscardOut }
  /** Lists the built-in report templates (ready-made PBIP projects on synthetic data) with their category, description and pages. */
  'template.list': { params: TemplateListParams; output: TemplateListOut }
  /** Writes a built-in report template as a PBIP project (TMDL model with synthetic data, PBIR report, theme) into a folder, and optionally opens it. */
  'template.apply': { params: TemplateApplyParams; output: TemplateApplyOut }
  /** The full model, reports and reader diagnostics: the `dashcraft inspect --json` schema (schemaVersion 1). */
  'doc.inspect': { params: DocInspectParams; output: Inspect }
  /** Every model table with its columns, measure names, partitions, hierarchies and loaded row count. */
  'model.tables': { params: ModelParams; output: ModelTablesOut }
  /** Every measure with its table, DAX, format string, description and display folder. */
  'model.measures': { params: ModelMeasuresParams; output: ModelMeasuresOut }
  /** Every relationship: id, from/to columns, cardinalities, cross-filter direction, active flag. */
  'model.relationships': { params: DocParams; output: ModelRelationshipsOut }
  /** Lists the Model view layouts of the semantic model (diagramLayout.json): each layout's table cards with their position, size and collapsed state, the default and the selected layout. */
  'model.diagram': { params: DocParams; output: ModelDiagramOut }
  /** The model's objects in the Model explorer's sections: calculation groups, cultures, expressions, functions, measures, perspectives, relationships, roles, tables. */
  'model.explorer': { params: DocParams; output: ModelExplorerOut }
  /** The document's reports: name, dataset reference, theme, page and visual counts, report filters. */
  'report.list': { params: DocParams; output: ReportListOut }
  /** The pages of a report: names, size, visibility, visual and filter counts. */
  'report.pages': { params: ReportParams; output: ReportPagesOut }
  /** The bookmarks of a report in pane order: group, page shown, Data/Display/Current page options and target visuals. */
  'report.bookmarks': { params: ReportParams; output: ReportBookmarksOut }
  /** The visuals of a page: type, title, position, bound fields and visual filters. */
  'report.visuals': { params: PageParams; output: ReportVisualsOut }
  /** A report's filters (plus a page's) translated to column filters, with the ones that cannot be applied (Top N, relative date…). */
  'report.filters': { params: ReportFiltersParams; output: ReportFiltersOut }
  /** The model's row-level security roles (permission, DAX table filters, members, dynamic or not) and the current "View as" state. */
  'security.roles': { params: DocParams; output: SecurityRolesOut }
  /** The model's perspectives with their tables, columns, measures and hierarchies (a perspective lists objects; it is not security). */
  'model.perspectives': { params: DocParams; output: ModelPerspectivesOut }
  /** The model's cultures with their translated captions, descriptions and display folders, and the objects that can be translated. */
  'model.cultures': { params: DocParams; output: ModelCulturesOut }
  /** The Q&A synonyms of tables, columns and measures per culture: the entities of each culture's linguistic schema with their terms and states. */
  'model.synonyms': { params: SynonymsParams; output: ModelSynonymsOut }
  /** Replaces a measure's DAX expression as one undoable document edit. */
  'model.setMeasureExpression': { params: SetMeasureExpressionParams; output: DocumentEditOut }
  /** Renames a table, column, measure or M query/parameter as one undoable edit; DAX, M and report references follow and loaded data is kept. dryRun previews it. */
  'model.object.rename': { params: RenameObjectParams; output: RenameObjectOut }
  /** Sets or clears the description of a table, column, measure or other model object as one undoable edit. */
  'model.object.setDescription': { params: SetObjectDescriptionParams; output: DocumentEditOut }
  /** Adds a DAX measure to a table as one undoable edit and returns its id. */
  'model.measure.create': { params: CreateMeasureParams; output: MeasureEditOut }
  /** Changes a measure's expression, format (a format string, Desktop's format presets and currencies, or a dynamic format string), display folder, description or visibility as one undoable edit. */
  'model.measure.update': { params: UpdateMeasureParams; output: MeasureEditOut }
  /** Deletes a measure as one undoable edit and lists what referred to it (DAX, report fields); dryRun only lists them. */
  'model.measure.delete': { params: DeleteMeasureParams; output: MeasureEditOut }
  /** Moves a measure to another home table as one undoable edit; DAX and report fields naming it with its old table follow, and its own DAX keeps its value. dryRun previews it. */
  'model.measure.move': { params: MoveMeasureParams; output: MoveMeasureOut }
  /** A measure's KPI: target, status (expression, thresholds, graphic) and trend. */
  'model.measure.kpi.get': { params: KpiGetParams; output: KpiGetOut }
  /** Sets (replaces) or removes a measure's KPI as one undoable edit: a target (a measure, a value or DAX), a status from thresholds of the value-to-target ratio or from DAX with its graphic, and a trend. */
  'model.measure.kpi.set': { params: KpiSetParams; output: KpiSetOut }
  /** Lists the presets, currencies and date/time formats of Desktop's Format controls for measures and columns. */
  'model.format.catalog': { params: NumberFormatCatalogParams; output: NumberFormatCatalogOut }
  /** Reads a format string into Desktop's Format controls (preset, currency, thousands separator, decimal places), or builds the format string and PBI_FormatHint of such controls. */
  'model.format.describe': { params: FormatDescribeParams; output: FormatDescription }
  /** Adds a relationship as one undoable edit; refuses a second active filter path and one-side keys with duplicates or blanks in the loaded data. Filters follow it at once. */
  'model.relationship.create': { params: CreateRelationshipParams; output: RelationshipEditOut }
  /** Changes a relationship's cardinality, cross-filter direction, security filtering or active state as one undoable edit; filters follow it at once. */
  'model.relationship.update': { params: UpdateRelationshipParams; output: RelationshipEditOut }
  /** Deletes a relationship as one undoable edit and lists the DAX that names it and the visuals that lose their only filter path; dryRun only lists them. */
  'model.relationship.delete': { params: DeleteRelationshipParams; output: RelationshipEditOut }
  /** Checks a relationship create, update or delete without applying it (model rules, ambiguous paths, duplicate or blank one-side keys); suggests a cardinality from the data. */
  'model.relationship.validate': { params: ValidateRelationshipParams; output: RelationshipValidateOut }
  /** Finds relationships as Desktop's Autodetect: same-named columns, one side unique and non-blank in the loaded data, no ambiguous path; apply creates them as one undo step. */
  'model.relationship.detect': { params: DetectRelationshipsParams; output: RelationshipDetectOut }
  /** Adds a DAX calculated column to a table as one undoable edit, computes it over the loaded data and infers its data type unless dataType is given. */
  'model.column.create': { params: CreateColumnParams; output: ColumnCreateOut }
  /** Changes a column's expression, type (converting loaded data), format, folder, description, visibility, sort-by column, summarization, category or key flag; dependants are recomputed. */
  'model.column.update': { params: UpdateColumnParams; output: ColumnUpdateOut }
  /** Deletes a calculated column as one undoable edit and lists what referred to it; refuses data columns, and ones relationships, levels or sort orders use unless cascade deletes those too. */
  'model.column.delete': { params: DeleteColumnParams; output: ObjectDeleteOut }
  /** Adds a DAX calculated table as one undoable edit: its columns and their data types come from the expression's result over the loaded data (else its formula), and it is computed at once. */
  'model.table.create': { params: CreateTableParams; output: TableCreateOut }
  /** Changes a calculated table's DAX expression, its columns following the result, or a table's description or visibility; the table and what depends on it are recomputed. */
  'model.table.update': { params: UpdateTableParams; output: TableUpdateOut }
  /** Marks a table as the date table with its date column after Desktop's checks over the loaded data, changes the date column, or unmarks it; one undo step. */
  'model.table.markAsDate': { params: MarkAsDateParams; output: MarkAsDateOut }
  /** The file's auto date/time option, the hidden local date table of each date column and the date columns turning it on would cover. */
  'model.autoDateTime.get': { params: AutoDateTimeGetParams; output: AutoDateTimeOut }
  /** Turns the file's auto date/time option on or off as one undoable edit: on adds a hidden local date table, relationship and variation for every eligible date column; off removes them. */
  'model.autoDateTime.set': { params: AutoDateTimeSetParams; output: AutoDateTimeSetOut }
  /** The model's settings: discourage implicit measures, compatibility level (needed and raisable levels), culture, locale for import and auto date/time. */
  'model.settings.get': { params: ModelSettingsGetParams; output: ModelSettingsOut }
  /** Sets model settings as one undo step: discourage implicit measures, compatibility level (raise only), culture, locale for import and auto date/time; others are kept. */
  'model.settings.update': { params: ModelSettingsUpdateParams; output: ModelSettingsUpdateOut }
  /** Deletes a table with its columns, measures, relationships and role row filters as one undoable edit and lists what referred to it (DAX, report fields); dryRun only lists them. */
  'model.table.delete': { params: DeleteTableParams; output: ObjectDeleteOut }
  /** Creates a static import table from typed-in rows as one undoable edit, with the M query of Power BI Desktop's Create Table dialog (compressed rows, Changed Type), and loads it. */
  'model.enterData': { params: EnterDataParams; output: EnterDataOut }
  /** Replaces the columns and rows of a table created with Enter data as one undoable edit; kept columns keep their identity, lineage tags, measures and relationships, and the table is loaded again. */
  'model.enterData.update': { params: UpdateEnterDataParams; output: EnterDataOut }
  /** Returns the columns, types and rows stored in the query of a table created with Enter data (to edit them again), or says that the table is not one. */
  'model.enterData.get': { params: GetEnterDataParams; output: EnterDataGetOut }
  /** Adds a group column: named lists of values (with an optional Other group) or bins by size or count of a number or date column; one undoable edit. */
  'model.group.create': { params: CreateGroupParams; output: GroupOut }
  /** Redefines a group or bin column (its groups, Other group, bin size or count) and optionally renames it, as one undoable edit. */
  'model.group.update': { params: UpdateGroupParams; output: GroupOut }
  /** Returns a group or bin column's definition, or a column's distinct values, range and suggested bin size for a new group. */
  'model.group.get': { params: GetGroupParams; output: GroupGetOut }
  /** Adds a calculation group in Power BI Desktop's shape (Name column sorted by a hidden Ordinal) with its items; turns on discourage implicit measures in the same undo step. */
  'model.calcGroup.create': { params: CreateCalcGroupParams; output: CalcGroupEditOut }
  /** Sets a calculation group's precedence, description and selection expressions (multiple or empty, no selection; null clears) as one undoable edit. */
  'model.calcGroup.update': { params: UpdateCalcGroupParams; output: CalcGroupEditOut }
  /** A calculation group's column, precedence, items (with their expressions, ordinals and format string expressions) and selection expressions. */
  'model.calcGroup.get': { params: CalcGroupTargetParams; output: CalcGroupOut }
  /** Deletes a calculation group with its items as one undoable edit and lists what referred to it; dryRun only lists them. Discourage implicit measures stays on, as in Desktop. */
  'model.calcGroup.delete': { params: DeleteCalcGroupParams; output: ObjectDeleteOut }
  /** Adds a calculation item as one undoable edit and renumbers the items; the group's column has the row at once. DAX that does not parse is kept with a warning. */
  'model.calcItem.create': { params: CreateCalcItemParams; output: CalcGroupEditOut }
  /** Renames a calculation item or sets its expression, description or format string expression ("" clears) as one undoable edit; DAX that does not parse is kept with a warning. */
  'model.calcItem.update': { params: UpdateCalcItemParams; output: CalcGroupEditOut }
  /** Deletes a calculation item as one undoable edit and numbers the others again in order; the group's column loses the row at once. */
  'model.calcItem.delete': { params: CalcItemTargetParams; output: CalcGroupEditOut }
  /** Moves a calculation item to another position as one undoable edit and numbers the items again in order (the group's column sorts by them). */
  'model.calcItem.move': { params: MoveCalcItemParams; output: CalcGroupEditOut }
  /** Adds a field parameter (Modeling → New parameter → Fields) in Power BI Desktop's shape: a calculated table of NAMEOF references with display names and an order, computed at once; one undo step. */
  'model.fieldParameter.create': { params: CreateFieldParameterParams; output: FieldParameterEditOut }
  /** Sets a field parameter's fields (which, their order and display names) and description as one undoable edit; the table is computed again at once, its columns and lineage tags kept. */
  'model.fieldParameter.update': { params: UpdateFieldParameterParams; output: FieldParameterEditOut }
  /** A field parameter's columns and fields in order: display name, table, measure or column, and order. */
  'model.fieldParameter.get': { params: FieldParameterTargetParams; output: FieldParameterOut }
  /** Adds a what-if parameter in Power BI Desktop's shape: a GENERATESERIES table, a `<Name> Value` measure and optionally a single value slider on a page; one undo step. */
  'model.whatIf.create': { params: CreateWhatIfParams; output: WhatIfEditOut }
  /** Sets a what-if parameter's data type, range, increment, default and description as one undo step; the table is computed again, columns and lineage tags kept. */
  'model.whatIf.update': { params: UpdateWhatIfParams; output: WhatIfEditOut }
  /** A what-if parameter's column, measure, data type, range, increment, default and value count. */
  'model.whatIf.get': { params: WhatIfTargetParams; output: WhatIfOut }
  /** Adds a row-level security role (Modeling → Manage roles → New) with its table filters (DAX or simple rules) and members as text. */
  'security.role.create': { params: RoleCreateParams; output: RoleEditOut }
  /** Renames a row-level security role or changes its description, model permission or members (as text) in one undo step; "View as" follows a rename. */
  'security.role.update': { params: RoleUpdateParams; output: RoleEditOut }
  /** Deletes a row-level security role with its table filters (undoable); it leaves an active "View as". */
  'security.role.delete': { params: RoleDeleteParams; output: RoleEditOut }
  /** Sets or clears a role's DAX row filter on one table, given as DAX or as simple rules (column, operator, values) compiled to DAX; object-level security on the table is kept. */
  'security.role.setTablePermission': { params: SetTablePermissionParams; output: RoleEditOut }
  /** Hides a table or columns from a role's users (object-level security, metadataPermission none) or shows them again (read or default); the table's row filter is kept. */
  'security.role.setObjectPermission': { params: SetObjectPermissionParams; output: RoleEditOut }
  /** Adds a perspective: tables with all or selected columns, measures and hierarchies (a DashCraft addition; Desktop has no perspective editor). */
  'model.perspective.create': { params: PerspectiveCreateParams; output: PerspectiveEditOut }
  /** Renames a perspective, changes its description or sets its tables, columns, measures and hierarchies in one undo step; "View as" follows a rename. */
  'model.perspective.update': { params: PerspectiveUpdateParams; output: PerspectiveEditOut }
  /** Deletes a perspective (undoable); it leaves an active "View as". */
  'model.perspective.delete': { params: PerspectiveDeleteParams; output: PerspectiveEditOut }
  /** Adds a culture (a language such as pt-PT) to translate captions, descriptions and display folders into (a DashCraft addition; Desktop has no translation editor). */
  'model.culture.create': { params: CultureCreateParams; output: CultureEditOut }
  /** Deletes a culture with its translations (undoable); it leaves an active "View as". */
  'model.culture.delete': { params: CultureDeleteParams; output: CultureEditOut }
  /** Sets or clears the translated caption, description and/or display folder of the model, a table, column, measure, hierarchy or level in a culture, in one undo step. */
  'model.translation.set': { params: TranslationSetParams; output: CultureEditOut }
  /** Sets the Q&A synonyms of a table, column or measure in a culture's linguistic schema (the default culture when none is named), in one undo step; other terms and the rest of the schema are kept. */
  'model.synonyms.set': { params: SynonymsSetParams; output: SynonymsEditOut }
  /** Adds a user-defined DAX function to the model, `(params) => body`, that measures, calculated columns and queries call by name. */
  'model.function.create': { params: FunctionCreateParams; output: FunctionEditOut }
  /** Renames a user-defined function or changes its definition or description in one undo step; the calculated columns that call it are recomputed. */
  'model.function.update': { params: FunctionUpdateParams; output: FunctionEditOut }
  /** Deletes a user-defined function (undoable) and lists the measures, columns, tables and functions that call it, which fail until they are changed; `dryRun` only lists them. */
  'model.function.delete': { params: FunctionDeleteParams; output: FunctionEditOut }
  /** Adds a user hierarchy over columns of a table as one undoable edit; levels are listed top first and named after their columns unless named. */
  'model.hierarchy.create': { params: CreateHierarchyParams; output: HierarchyCreateOut }
  /** Deletes a user hierarchy with its levels as one undoable edit and lists the report fields that used it; dryRun only lists them. */
  'model.hierarchy.delete': { params: DeleteHierarchyParams; output: ObjectDeleteOut }
  /** Renames a user hierarchy, sets its description, display folder or hidden flag, and adds, removes, reorders or renames its levels as one undoable edit; report fields follow renamed levels. */
  'model.hierarchy.update': { params: UpdateHierarchyParams; output: HierarchyCreateOut }
  /** Lists what refers to a table, column, measure, hierarchy, level or relationship: DAX, relationships, hierarchies, sort-by columns, roles and report fields. */
  'model.dependencies': { params: DependenciesParams; output: DependenciesOut }
  /** Moves table cards, adds and removes tables (with their related tables), and creates, renames and deletes Model view layouts, as one undo step; saved in diagramLayout.json. */
  'model.diagram.update': { params: DiagramUpdateParams; output: DiagramUpdateOut }
  /** Moves a visual or a visual group (with the visuals in it) on its page as one undoable edit. */
  'report.visual.move': { params: MoveVisualParams; output: VisualPositionOut }
  /** Resizes a visual or a visual group (top-left corner fixed unless x or y is given; the visuals in a group scale with it unless it scrolls) as one undoable edit. */
  'report.visual.resize': { params: ResizeVisualParams; output: VisualPositionOut }
  /** Returns the data roles, limits and measure support of a visual type. */
  'report.visual.wells': { params: VisualWellsParams; output: VisualWellsOut }
  /** Adds a new visual container to a report page as one undoable edit. */
  'report.visual.add': { params: AddVisualParams; output: VisualEditOut }
  /** Removes a visual from a report page as one undoable edit. */
  'report.visual.delete': { params: DeleteVisualParams; output: DocumentEditOut }
  /** Switches a visual's visualType and prunes incompatible wells as one undoable edit. */
  'report.visual.changeType': { params: ChangeVisualTypeParams; output: VisualEditOut }
  /** Adds a model column or measure to a visual's data well as one undoable edit. */
  'report.visual.addField': { params: AddVisualFieldParams; output: VisualEditOut }
  /** Unbinds a field from a visual's data well as one undoable edit. */
  'report.visual.removeField': { params: RemoveVisualFieldParams; output: VisualEditOut }
  /** Reorders a bound field within its well or moves it across wells as one undoable edit. */
  'report.visual.moveField': { params: MoveVisualFieldParams; output: VisualEditOut }
  /** Returns the Format pane properties of a visual (or visual type): type, default, selector, renderer status, and the visual's current and effective values. */
  'report.visual.formatCatalog': { params: FormatCatalogParams; output: FormatCatalogOut }
  /** Sets one Format pane property of a visual (in objects or visualContainerObjects, as Desktop encodes it) as one undoable edit. */
  'report.visual.setProperty': { params: SetPropertyParams; output: FormatEditOut }
  /** Removes one Format pane property from a visual so the theme or built-in default applies, as one undoable edit. */
  'report.visual.resetProperty': { params: ResetPropertyParams; output: FormatEditOut }
  /** Adds a new blank page to a report as one undoable edit. */
  'report.page.add': { params: AddPageParams; output: PageEditOut }
  /** Changes a report page's display name as one undoable edit. */
  'report.page.rename': { params: RenamePageParams; output: PageEditOut }
  /** Removes a page from a report as one undoable edit. */
  'report.page.delete': { params: DeletePageParams; output: DocumentEditOut }
  /** Writes the applied slicer selections and changed filters into the report as one undoable edit, so a save keeps them; refused when persistent filters are off. */
  'report.state.persist': { params: PersistStateParams; output: PersistStateOut }
  /** Applies a group of document edits atomically as one undoable history step. */
  'doc.applyEdits': { params: ApplyEditsParams; output: DocumentEditOut }
  /** Undoes the latest document edit. */
  'doc.undo': { params: DocumentParams; output: DocumentEditOut }
  /** Reapplies the latest undone document edit. */
  'doc.redo': { params: DocumentParams; output: DocumentEditOut }
  /** Returns the document revision, dirty state and undo/redo availability. */
  'doc.history': { params: DocumentParams; output: DocumentHistoryOut }
  /** Saves the edits into the opened PBIP project, writing only changed files; files changed on disk since the open are a conflict unless overwrite. */
  'doc.save': { params: DocumentSaveParams; output: DocumentSaveOut }
  /** Saves the document, edits included, as a new PBIP project from any format and continues editing there: later doc.save writes to it; imported data is not carried over. */
  'doc.saveAs': { params: DocumentSaveAsParams; output: DocumentSaveAsOut }
  /** Broken-reference and model checks (visual fields, queryRefs, filters, DAX/M, relationships and filter paths, sort-by columns, layout) of the document as edited, as the `lint --json` report. */
  'doc.lint': { params: DocLintParams; output: LintOut }
  /** Runs Best Practice Analyzer rules (the 71 built-in rules and rule files) on the model as edited; rules the interpreter cannot evaluate are reported, not skipped. */
  'model.analyze': { params: ModelAnalyzeParams; output: ModelAnalyzeOut }
  /** Loads the data offline (PBIP cache, M partitions with the blob map, embedded PBIX data, calculated objects); per-table rows, time and status. */
  'data.refresh': { params: DataRefreshParams; output: RefreshOut }
  /** Loaded rows, columns and last refresh status of every table, the derived columns and the local data cache. */
  'data.tables': { params: DocParams; output: DataTablesOut }
  /** One page of a table's rows (sorted, SQL-filtered), raw or formatted; loads the data on first use. */
  'data.page': { params: DataPageParams; output: DataPageOut }
  /** Rows, blanks, distinct count, min and max of one column, optionally of the rows passing a SQL filter; loads the data on first use. */
  'data.columnStats': { params: ColumnParams; output: ColumnStatsOut }
  /** Replaces a table's data with a CSV ("Load CSV manually…") and recomputes what depends on it. */
  'data.loadCsv': { params: DataLoadCsvParams; output: RefreshOut }
  /** Lists worksheets, defined Excel tables, columns and row estimates inside an .xlsx workbook. */
  'data.inspectXlsx': { params: DataInspectXlsxParams; output: DataInspectXlsxOut }
  /** Replaces a table's data with a sheet or table from an .xlsx workbook and recomputes what depends on it. */
  'data.loadXlsx': { params: DataLoadXlsxParams; output: RefreshOut }
  /** Adds a session-only column (people parsing or a DAX expression), re-applied after every refresh; never saved to the model. */
  'data.addDerivedColumn': { params: DataAddDerivedColumnParams; output: DerivedColumnOut }
  /** Removes a session derived column from the table data and the session model. */
  'data.removeDerivedColumn': { params: DerivedRefParams; output: DerivedColumnOut }
  /** Views the data as roles and/or a user (row-level security), a perspective or a culture (translated captions; neither is security). None stops it. */
  'security.viewAs': { params: SecurityViewAsParams; output: SecurityViewAsOut }
  /** Evaluates a DAX query (EVALUATE …) and returns columns and rows per result table; loads the data on first use. */
  'dax.query': { params: DaxQueryParams; output: DaxQueryOut }
  /** One measure's value (raw and formatted, or ⚠ error with its DAX) under report/page and column filters. */
  'dax.evaluateMeasure': { params: EvaluateMeasureParams; output: EvaluateMeasureOut }
  /** Every measure's formatted value under optional report/page filters; failed measures show ⚠ and their DAX. */
  'measures.values': { params: MeasuresValuesParams; output: MeasuresValuesOut }
  /** Syntax errors, unknown tables, columns and measures (with a did-you-mean suggestion), wrong argument counts and functions DashCraft cannot evaluate, for a DAX expression or query; no data is loaded. */
  'dax.diagnostics': { params: DaxDiagnosticsParams; output: DaxDiagnosticsOut }
  /** The DAX function call around a cursor: its signature, parameters, return type, description and the parameter the cursor is in; works on text that does not parse yet. */
  'dax.signatureHelp': { params: DaxSignatureHelpParams; output: DaxSignatureHelpOut }
  /** Describes the DAX function, table, column, measure, variable or keyword at a cursor: signature and description, data type, expression, format string; no data is loaded. */
  'dax.hover': { params: DaxHoverParams; output: DaxHoverOut }
  /** The DAX functions, tables, columns, measures, variables and keywords that fit at a cursor, best match first, with the text to insert; works on text that does not parse yet. */
  'dax.complete': { params: DaxCompleteParams; output: DaxCompleteOut }
  /** What every token of a DAX text is (keyword, function, table, column, measure, variable, parameter, literal, comment) for highlighting, with declarations and unknown names marked. */
  'dax.tokens': { params: DaxTokensParams; output: DaxTokensOut }
  /** The symbol at a cursor in a DAX text, where the text declares it and every place it occurs (go to definition, find references); model objects carry their objectId. */
  'dax.references': { params: DaxReferencesParams; output: DaxReferencesOut }
  /** Lays out a DAX expression or query within a line width, keeping comments and meaning (only whitespace and keyword/function case change); idempotent, no data is loaded. */
  'dax.format': { params: DaxFormatParams; output: DaxFormatOut }
  /** Syntax errors, unknown names, wrong argument counts and unsupported names in an M query or section, with Power BI Desktop's messages. */
  'm.diagnostics': { params: MDiagnosticsParams; output: MDiagnosticsOut }
  /** Describes the M name at a cursor as Power BI Desktop binds it: step, parameter or field of the text, query, parameter or table of the model, library name or keyword. */
  'm.hover': { params: MHoverParams; output: MHoverOut }
  /** The M function call around a cursor: library function, #date-style constructor, function step or function query, its parameters and the one the cursor is in; works on unparsed text. */
  'm.signatureHelp': { params: MSignatureHelpParams; output: MSignatureHelpOut }
  /** The M names that fit at a cursor, best match first, with the text to insert: steps and parameters in scope, the model's queries, keywords, library names, or types after as. */
  'm.complete': { params: MCompleteParams; output: MCompleteOut }
  /** Lays out an M query or section within a line width, one let step per line, keeping comments and meaning (only whitespace changes); idempotent, nothing is evaluated. */
  'm.format': { params: MFormatParams; output: MFormatOut }
  /** Extracts ordered let steps from an M query and evaluates the selected step to a bounded table or value preview. */
  'm.preview': { params: MPreviewParams; output: MPreviewOut }
  /** What Microsoft's TMDL reader rejects in TMDL files: unknown keywords, wrong forms and values, levels, duplicates and unresolved references, with the closest name. */
  'tmdl.diagnostics': { params: TmdlDiagnosticsParams; output: TmdlDiagnosticsOut }
  /** The TMDL keywords, values and object names that fit at a cursor, as Microsoft's TMDL reader accepts them there, best match first, with the text to insert. */
  'tmdl.complete': { params: TmdlCompleteParams; output: TmdlCompleteOut }
  /** Describes the TMDL word at a cursor: a keyword's forms, value and level, an enumeration value, or the object a reference names and where it is declared. */
  'tmdl.hover': { params: TmdlHoverParams; output: TmdlHoverOut }
  /** Lays out a TMDL file as Power BI Desktop writes it: indentation, spacing, blank lines, expression blocks; only white space changes, checked by reading the result back. */
  'tmdl.format': { params: TmdlFormatParams; output: TmdlFormatOut }
  /** Renders a report page to SVG or PNG (inline, base64 for PNG, or to outputPath) with per-visual status; loads the data on first use. */
  'render.page': { params: RenderPageParams; output: RenderOut }
  /** Renders one visual of a page, cropped to its container, to SVG or PNG (with the page's filters, slicers and interactions). */
  'render.visual': { params: RenderVisualParams; output: RenderOut }
  /** Renders a page with its current interaction state: SVG, hit regions, visuals, slicer/cross-filter selections and effective filters. */
  'canvas.render': { params: CanvasRenderParams; output: CanvasPageOut }
  /** Applies a click on a hit region (slicer item, data point, button, dropdown) and returns the re-rendered page and any button action. */
  'canvas.click': { params: CanvasClickParams; output: CanvasChangeOut }
  /** Scrolls a table, matrix, slicer or card by a delta (clamped to its range) and returns the re-rendered page. */
  'canvas.scroll': { params: CanvasScrollParams; output: CanvasChangeOut }
  /** Replaces a slicer's selection by value (no hit ids needed) and returns the re-rendered page. */
  'canvas.setSlicer': { params: CanvasSetSlicerParams; output: CanvasPageOut }
  /** Filters a numeric or date range slicer to a lower and/or upper bound (a date includes the whole day), or a single value slider to the value `low`, and returns the re-rendered page. */
  'canvas.setRange': { params: CanvasSetRangeParams; output: CanvasPageOut }
  /** Filters a date slicer to a relative period ("Last 3 months", "This year", "Next 2 hours") of the session clock and returns the re-rendered page. */
  'canvas.setRelativeDate': { params: CanvasSetRelativeDateParams; output: CanvasPageOut }
  /** Shows one visual filling the page (focus mode), optionally with its data as a table below it; without a visual goes back to the report. */
  'canvas.focus': { params: CanvasFocusParams; output: CanvasPageOut }
  /** Shows a visual with its data as a table below it, filling the page (focus mode); without a visual goes back to the report. */
  'canvas.showAsTable': { params: CanvasVisualParams; output: CanvasPageOut }
  /** Spotlights a visual (the other visuals fade); without a visual ends the spotlight. */
  'canvas.setSpotlight': { params: CanvasVisualParams; output: CanvasPageOut }
  /** Sorts a visual by one of its fields (the header's "Sort axis"), changes the sort direction or restores the saved sort. */
  'canvas.sortVisual': { params: CanvasSortVisualParams; output: CanvasPageOut }
  /** Clears a slicer's selection ("Clear selections") or the page's cross-filter, and returns the re-rendered page. */
  'canvas.clearSelections': { params: CanvasClearParams; output: CanvasPageOut }
  /** Applies pending slicer selections (made while the page has an "Apply all slicers" button or the report adds an Apply button to slicers), and returns the re-rendered page. */
  'canvas.applySlicers': { params: CanvasApplySlicersParams; output: CanvasPageOut }
  /** Filters a slicer's list (or open dropdown) by a search text and returns the re-rendered page. */
  'canvas.setSlicerSearch': { params: CanvasSearchParams; output: CanvasPageOut }
  /** Expands or collapses the matrix row of a cell hit, or the row of a slicer over several fields, and returns the re-rendered page. */
  'canvas.toggleMatrixRow': { params: CanvasHitParams; output: CanvasPageOut }
  /** Closes the open slicer dropdowns of a page. */
  'canvas.closePopups': { params: CanvasClosePopupsParams; output: CanvasChangeOut }
  /** Back to the report's saved slicer selections, no cross-filter, scroll and dropdowns reset; returns the re-rendered page. */
  'canvas.reset': { params: CanvasPageParams; output: CanvasPageOut }
  /** Applies a report bookmark to the canvas (page, slicers, filters, visibility, sort, drill and spotlight; all or only its target visuals) and renders the page it shows; lists the parts not applied yet. */
  'canvas.applyBookmark': { params: CanvasBookmarkParams; output: CanvasBookmarkOut }
  /** The hover tooltip (category, series, values) of a data point hit, from the last render. */
  'canvas.tooltip': { params: CanvasHitParams; output: TooltipOut }
  /** Renders the report-page tooltip of a data point hit, filtered by the point and the page's filters and slicers. */
  'canvas.tooltipPage': { params: CanvasHitParams; output: CanvasTooltipPageOut }
  /** What a data point's context menu can copy ("Copy value", "Copy selection"), from the last render. */
  'canvas.contextMenu': { params: CanvasHitParams; output: ContextMenuOut }
  /** Drills a visual with several axis (or matrix row) fields: down on a data point, up, to the next level or expanded one level; returns the re-rendered page. */
  'canvas.drill': { params: CanvasDrillParams; output: CanvasPageOut }
  /** The drillthrough pages a data point hit can drill through to (the "Drill through" menu). */
  'canvas.drillthroughTargets': { params: CanvasHitParams; output: DrillthroughTargetsOut }
  /** Drills through from a data point (or the page's selection) to a drillthrough page (also of another report): filters it on the point's values, keeps the source's filters if set and renders it. */
  'canvas.drillthrough': { params: CanvasDrillthroughParams; output: CanvasDrillthroughOut }
  /** The page's current interaction state (slicer selections, cross-filter) and view state, as JSON. */
  'canvas.state': { params: CanvasPageParams; output: CanvasStateOut }
  /** Writes one table's data as CSV or Parquet (with model metadata); loads the data on first use. */
  'export.table': { params: ExportTableParams; output: ExportTableOut }
  /** Exports a visual's summarized data or its underlying rows as CSV, with the page's filters, slicers and selections applied. */
  'export.visualData': { params: ExportVisualDataParams; output: ExportVisualDataOut }
  /** The model documentation as JSON (model doc) or a Markdown data dictionary, inline or to a file; no data needed. */
  'export.model': { params: ExportModelParams; output: ExportModelOut }
  /** Exports one, selected, or all report pages to a deterministic vector PDF (inline base64 or to outputPath); loads data on first use. */
  'export.pdf': { params: ExportPdfParams; output: ExportPdfOut }
  /** Writes the document, unsaved edits included, as a PBIP project (TMDL + PBIR) into a folder; the open document keeps its source (doc.saveAs moves it). */
  'convert.pbip': { params: ConvertPbipParams; output: ConvertPbipOut }
  /** Writes a PBIT template (model schema and one report, no data), unsaved edits included. */
  'convert.pbit': { params: ConvertPbitParams; output: ConvertPbitOut }
  /** Writes a PBIX: an opened PBIX repacked with its edits, a PBIX built from scratch with the model and its loaded data (mode full), or a thin report live-connected to a model. */
  'convert.pbix': { params: ConvertPbixParams; output: ConvertPbixOut }
  /** Parses one people-picker cell (a Python-style list of dicts) into `First Last` names (the "Parse people field" transform). */
  'text.parsePeople': { params: ParsePeopleParams; output: ParsePeopleOut }
  /** Parses every cell of a text column as a people list: outcome counts and distinct samples with their parsed form (before data.addDerivedColumn). */
  'text.previewPeople': { params: PreviewPeopleParams; output: PeoplePreviewOut }
  /** Whether AI is enabled, configured providers (never keys), recorded consents, limits and which capabilities are implemented. No network. */
  'ai.status': { params: NoParams; output: AiStatusOut }
  /** The exact request an AI capability would send (key redacted), its data-exposure class and consent status. Never sends anything; works while AI is disabled. */
  'ai.preview': { params: AiPreviewParams; output: AiPreviewOut }
  /** Explains a measure with an AI model: summary, Markdown explanation, filter-context notes, dependencies, caveats. Sends model metadata only; needs AI enabled and consent. */
  'ai.explainMeasure': { params: ExplainMeasureParams; output: ExplainMeasureOut }
  /** Natural language → a DAX measure suggestion, parsed locally with diagnostics and optionally evaluated; never written to the model. Needs AI enabled and consent. */
  'ai.generateMeasure': { params: GenerateMeasureParams; output: GenerateMeasureOut }
  /** Records a person's consent to send one capability's data (metadata or sample) to one provider endpoint. Not available to agents. */
  'ai.consent.grant': { params: ConsentGrantParams; output: ConsentGrantOut }
  /** Removes recorded consents of a provider (one capability or all). Not available to agents. */
  'ai.consent.revoke': { params: ConsentRevokeParams; output: ConsentRevokeOut }
  /** Changes the AI settings (enable, providers, default provider, limits, sample rows); never holds keys. Not available to agents. */
  'ai.settings.set': { params: SettingsSetParams; output: SettingsSetOut }
  /** Stores a provider's API key in the OS keychain. Desktop app only (the key travels in the parameters); use `dashcraft ai login` on the command line. */
  'ai.apiKey.set': { params: ApiKeySetParams; output: ApiKeyOut }
  /** Deletes a provider's API key from the OS keychain (DASHCRAFT_AI_API_KEY is not affected). Not available to agents. */
  'ai.apiKey.clear': { params: ApiKeyClearParams; output: ApiKeyOut }
}

export type OpsId = keyof OpsCommands
export type OpsParams<K extends OpsId> = OpsCommands[K]['params']
export type OpsOutput<K extends OpsId> = OpsCommands[K]['output']

/** Catalog metadata of every command (`commands.describe` without schemas). */
export const OPS_META = {
  'commands.list': { category: 'meta', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'commands.describe': { category: 'meta', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'commands.batch': { category: 'meta', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'doc.detect': { category: 'workspace', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'doc.open': { category: 'workspace', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'doc.close': { category: 'workspace', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'doc.list': { category: 'workspace', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'doc.status': { category: 'workspace', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'doc.externalChanges': { category: 'workspace', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'doc.reload': { category: 'workspace', mutatesDocument: true, longRunning: false, agentSafe: false, writesFiles: false },
  'doc.diff': { category: 'workspace', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'merge.file': { category: 'workspace', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: true },
  'doc.recovery.list': { category: 'workspace', mutatesDocument: false, longRunning: false, agentSafe: false, writesFiles: false },
  'doc.recovery.restore': { category: 'workspace', mutatesDocument: false, longRunning: false, agentSafe: false, writesFiles: false },
  'doc.recovery.discard': { category: 'workspace', mutatesDocument: false, longRunning: false, agentSafe: false, writesFiles: true },
  'template.list': { category: 'workspace', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'template.apply': { category: 'workspace', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: true },
  'doc.inspect': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.tables': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.measures': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.relationships': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.diagram': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.explorer': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'report.list': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'report.pages': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'report.bookmarks': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'report.visuals': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'report.filters': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'security.roles': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.perspectives': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.cultures': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.synonyms': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.setMeasureExpression': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.object.rename': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.object.setDescription': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.measure.create': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.measure.update': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.measure.delete': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.measure.move': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.measure.kpi.get': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.measure.kpi.set': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.format.catalog': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.format.describe': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.relationship.create': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.relationship.update': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.relationship.delete': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.relationship.validate': { category: 'edit', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.relationship.detect': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.column.create': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.column.update': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.column.delete': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.table.create': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.table.update': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.table.markAsDate': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.autoDateTime.get': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.autoDateTime.set': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.settings.get': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.settings.update': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.table.delete': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.enterData': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.enterData.update': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.enterData.get': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.group.create': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.group.update': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.group.get': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.calcGroup.create': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.calcGroup.update': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.calcGroup.get': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.calcGroup.delete': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.calcItem.create': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.calcItem.update': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.calcItem.delete': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.calcItem.move': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.fieldParameter.create': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.fieldParameter.update': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.fieldParameter.get': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.whatIf.create': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.whatIf.update': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.whatIf.get': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'security.role.create': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'security.role.update': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'security.role.delete': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'security.role.setTablePermission': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'security.role.setObjectPermission': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.perspective.create': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.perspective.update': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.perspective.delete': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.culture.create': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.culture.delete': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.translation.set': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.synonyms.set': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.function.create': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.function.update': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.function.delete': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.hierarchy.create': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.hierarchy.delete': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.hierarchy.update': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'model.dependencies': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.diagram.update': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'report.visual.move': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'report.visual.resize': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'report.visual.wells': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'report.visual.add': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'report.visual.delete': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'report.visual.changeType': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'report.visual.addField': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'report.visual.removeField': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'report.visual.moveField': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'report.visual.formatCatalog': { category: 'inspect', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'report.visual.setProperty': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'report.visual.resetProperty': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'report.page.add': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'report.page.rename': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'report.page.delete': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'report.state.persist': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'doc.applyEdits': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'doc.undo': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'doc.redo': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'doc.history': { category: 'edit', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'doc.save': { category: 'edit', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: true },
  'doc.saveAs': { category: 'edit', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: true },
  'doc.lint': { category: 'lint', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'model.analyze': { category: 'lint', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'data.refresh': { category: 'data', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'data.tables': { category: 'data', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'data.page': { category: 'data', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'data.columnStats': { category: 'data', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'data.loadCsv': { category: 'data', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'data.inspectXlsx': { category: 'data', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'data.loadXlsx': { category: 'data', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'data.addDerivedColumn': { category: 'data', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'data.removeDerivedColumn': { category: 'data', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'security.viewAs': { category: 'data', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'dax.query': { category: 'dax', mutatesDocument: false, longRunning: true, agentSafe: true, writesFiles: false },
  'dax.evaluateMeasure': { category: 'dax', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'measures.values': { category: 'dax', mutatesDocument: false, longRunning: true, agentSafe: true, writesFiles: false },
  'dax.diagnostics': { category: 'dax', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'dax.signatureHelp': { category: 'dax', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'dax.hover': { category: 'dax', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'dax.complete': { category: 'dax', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'dax.tokens': { category: 'dax', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'dax.references': { category: 'dax', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'dax.format': { category: 'dax', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'm.diagnostics': { category: 'm', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'm.hover': { category: 'm', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'm.signatureHelp': { category: 'm', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'm.complete': { category: 'm', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'm.format': { category: 'm', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'm.preview': { category: 'm', mutatesDocument: false, longRunning: true, agentSafe: true, writesFiles: false },
  'tmdl.diagnostics': { category: 'tmdl', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'tmdl.complete': { category: 'tmdl', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'tmdl.hover': { category: 'tmdl', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'tmdl.format': { category: 'tmdl', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'render.page': { category: 'render', mutatesDocument: false, longRunning: true, agentSafe: true, writesFiles: true },
  'render.visual': { category: 'render', mutatesDocument: false, longRunning: true, agentSafe: true, writesFiles: true },
  'canvas.render': { category: 'canvas', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'canvas.click': { category: 'canvas', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'canvas.scroll': { category: 'canvas', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'canvas.setSlicer': { category: 'canvas', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'canvas.setRange': { category: 'canvas', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'canvas.setRelativeDate': { category: 'canvas', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'canvas.focus': { category: 'canvas', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'canvas.showAsTable': { category: 'canvas', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'canvas.setSpotlight': { category: 'canvas', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'canvas.sortVisual': { category: 'canvas', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'canvas.clearSelections': { category: 'canvas', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'canvas.applySlicers': { category: 'canvas', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'canvas.setSlicerSearch': { category: 'canvas', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'canvas.toggleMatrixRow': { category: 'canvas', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'canvas.closePopups': { category: 'canvas', mutatesDocument: true, longRunning: false, agentSafe: true, writesFiles: false },
  'canvas.reset': { category: 'canvas', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'canvas.applyBookmark': { category: 'canvas', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'canvas.tooltip': { category: 'canvas', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'canvas.tooltipPage': { category: 'canvas', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'canvas.contextMenu': { category: 'canvas', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'canvas.drill': { category: 'canvas', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'canvas.drillthroughTargets': { category: 'canvas', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'canvas.drillthrough': { category: 'canvas', mutatesDocument: true, longRunning: true, agentSafe: true, writesFiles: false },
  'canvas.state': { category: 'canvas', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'export.table': { category: 'export', mutatesDocument: false, longRunning: true, agentSafe: true, writesFiles: true },
  'export.visualData': { category: 'export', mutatesDocument: false, longRunning: true, agentSafe: true, writesFiles: true },
  'export.model': { category: 'export', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: true },
  'export.pdf': { category: 'export', mutatesDocument: false, longRunning: true, agentSafe: true, writesFiles: true },
  'convert.pbip': { category: 'convert', mutatesDocument: false, longRunning: true, agentSafe: true, writesFiles: true },
  'convert.pbit': { category: 'convert', mutatesDocument: false, longRunning: true, agentSafe: true, writesFiles: true },
  'convert.pbix': { category: 'convert', mutatesDocument: false, longRunning: true, agentSafe: true, writesFiles: true },
  'text.parsePeople': { category: 'transform', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'text.previewPeople': { category: 'transform', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'ai.status': { category: 'ai', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'ai.preview': { category: 'ai', mutatesDocument: false, longRunning: false, agentSafe: true, writesFiles: false },
  'ai.explainMeasure': { category: 'ai', mutatesDocument: false, longRunning: true, agentSafe: true, writesFiles: false },
  'ai.generateMeasure': { category: 'ai', mutatesDocument: false, longRunning: true, agentSafe: true, writesFiles: false },
  'ai.consent.grant': { category: 'ai', mutatesDocument: false, longRunning: false, agentSafe: false, writesFiles: true },
  'ai.consent.revoke': { category: 'ai', mutatesDocument: false, longRunning: false, agentSafe: false, writesFiles: true },
  'ai.settings.set': { category: 'ai', mutatesDocument: false, longRunning: false, agentSafe: false, writesFiles: true },
  'ai.apiKey.set': { category: 'ai', mutatesDocument: false, longRunning: false, agentSafe: false, writesFiles: true },
  'ai.apiKey.clear': { category: 'ai', mutatesDocument: false, longRunning: false, agentSafe: false, writesFiles: true },
} as const satisfies Record<OpsId, unknown>

/** The outcome of a command: its result, or a failure with the error code (`backend`: the IPC call itself failed). */
export type OpsResult<T> = { ok: true; value: T } | { ok: false; error: string; kind: OpErrorCode | 'backend'; data?: unknown }

/** Runs command `id` (the app's `ops_execute` IPC command). */
export type OpsRunner<O> = <K extends OpsId>(id: K, params: OpsParams<K>, options?: O) => Promise<OpsResult<OpsOutput<K>>>

/** Typed wrappers over a runner: `ops.docOpen(params)`. */
export function makeOps<O = undefined>(run: OpsRunner<O>) {
  return {
    /** Lists every command with its metadata (and JSON Schemas with `schemas`). */
    commandsList: (params: CommandsListParams = {}, options?: O) => run('commands.list', params, options),
    /** One command's metadata, examples and parameter/result JSON Schemas. */
    commandsDescribe: (params: CommandsDescribeParams, options?: O) => run('commands.describe', params, options),
    /** Runs ordered steps on the shared workspace; strings like "${d.docId}" reference earlier results named with "as". */
    commandsBatch: (params: CommandsBatchParams, options?: O) => run('commands.batch', params, options),
    /** Content-based format detection of a file or folder (signals, models, reports) without reading it fully. */
    docDetect: (params: PathParams, options?: O) => run('doc.detect', params, options),
    /** Opens a Power BI file or folder into the workspace (no data loaded yet) and returns its docId and summary. */
    docOpen: (params: DocOpenParams, options?: O) => run('doc.open', params, options),
    /** Closes an open document and frees its data; unsaved edits require explicit discardChanges. */
    docClose: (params: DocCloseParams, options?: O) => run('doc.close', params, options),
    /** The open documents of the workspace with their summaries. */
    docList: (params: NoParams = {}, options?: O) => run('doc.list', params, options),
    /** Revision, unsaved edits, undo/redo, whether doc.save can save in place, and the project files changed on disk by other programs since the open or last save. */
    docStatus: (params: DocParams, options?: O) => run('doc.status', params, options),
    /** The project files added, changed or removed on disk by other programs (Git, editors, Power BI Desktop) since the open or last save. */
    docExternalChanges: (params: DocParams, options?: O) => run('doc.externalChanges', params, options),
    /** Rereads an open document from its files (e.g. after external changes), keeping its docId; drops its undo history, loaded data and canvas state. Unsaved edits require explicit discardChanges. */
    docReload: (params: DocReloadParams, options?: O) => run('doc.reload', params, options),
    /** Semantic diff of a document against its files on disk, another open document or a path: the objects added, removed and changed, with the differing properties. */
    docDiff: (params: DocDiffParams, options?: O) => run('doc.diff', params, options),
    /** Three-way merge of one PBIP file (.tmdl, model.bim, PBIR JSON) by object, as a git merge driver; lists the conflicts. */
    mergeFile: (params: MergeFileParams, options?: O) => run('merge.file', params, options),
    /** The recovery journals of unsaved edits left by documents that were not saved or closed (e.g. after a crash). */
    docRecoveryList: (params: NoParams = {}, options?: O) => run('doc.recovery.list', params, options),
    /** Reopens the document of a recovery journal and replays its unsaved edits; the result is unsaved until doc.save. */
    docRecoveryRestore: (params: RecoveryIdParams, options?: O) => run('doc.recovery.restore', params, options),
    /** Deletes a recovery journal and the unsaved edits it holds. */
    docRecoveryDiscard: (params: RecoveryIdParams, options?: O) => run('doc.recovery.discard', params, options),
    /** Lists the built-in report templates (ready-made PBIP projects on synthetic data) with their category, description and pages. */
    templateList: (params: TemplateListParams = {}, options?: O) => run('template.list', params, options),
    /** Writes a built-in report template as a PBIP project (TMDL model with synthetic data, PBIR report, theme) into a folder, and optionally opens it. */
    templateApply: (params: TemplateApplyParams, options?: O) => run('template.apply', params, options),
    /** The full model, reports and reader diagnostics: the `dashcraft inspect --json` schema (schemaVersion 1). */
    docInspect: (params: DocInspectParams, options?: O) => run('doc.inspect', params, options),
    /** Every model table with its columns, measure names, partitions, hierarchies and loaded row count. */
    modelTables: (params: ModelParams, options?: O) => run('model.tables', params, options),
    /** Every measure with its table, DAX, format string, description and display folder. */
    modelMeasures: (params: ModelMeasuresParams, options?: O) => run('model.measures', params, options),
    /** Every relationship: id, from/to columns, cardinalities, cross-filter direction, active flag. */
    modelRelationships: (params: DocParams, options?: O) => run('model.relationships', params, options),
    /** Lists the Model view layouts of the semantic model (diagramLayout.json): each layout's table cards with their position, size and collapsed state, the default and the selected layout. */
    modelDiagram: (params: DocParams, options?: O) => run('model.diagram', params, options),
    /** The model's objects in the Model explorer's sections: calculation groups, cultures, expressions, functions, measures, perspectives, relationships, roles, tables. */
    modelExplorer: (params: DocParams, options?: O) => run('model.explorer', params, options),
    /** The document's reports: name, dataset reference, theme, page and visual counts, report filters. */
    reportList: (params: DocParams, options?: O) => run('report.list', params, options),
    /** The pages of a report: names, size, visibility, visual and filter counts. */
    reportPages: (params: ReportParams, options?: O) => run('report.pages', params, options),
    /** The bookmarks of a report in pane order: group, page shown, Data/Display/Current page options and target visuals. */
    reportBookmarks: (params: ReportParams, options?: O) => run('report.bookmarks', params, options),
    /** The visuals of a page: type, title, position, bound fields and visual filters. */
    reportVisuals: (params: PageParams, options?: O) => run('report.visuals', params, options),
    /** A report's filters (plus a page's) translated to column filters, with the ones that cannot be applied (Top N, relative date…). */
    reportFilters: (params: ReportFiltersParams, options?: O) => run('report.filters', params, options),
    /** The model's row-level security roles (permission, DAX table filters, members, dynamic or not) and the current "View as" state. */
    securityRoles: (params: DocParams, options?: O) => run('security.roles', params, options),
    /** The model's perspectives with their tables, columns, measures and hierarchies (a perspective lists objects; it is not security). */
    modelPerspectives: (params: DocParams, options?: O) => run('model.perspectives', params, options),
    /** The model's cultures with their translated captions, descriptions and display folders, and the objects that can be translated. */
    modelCultures: (params: DocParams, options?: O) => run('model.cultures', params, options),
    /** The Q&A synonyms of tables, columns and measures per culture: the entities of each culture's linguistic schema with their terms and states. */
    modelSynonyms: (params: SynonymsParams, options?: O) => run('model.synonyms', params, options),
    /** Replaces a measure's DAX expression as one undoable document edit. */
    modelSetMeasureExpression: (params: SetMeasureExpressionParams, options?: O) => run('model.setMeasureExpression', params, options),
    /** Renames a table, column, measure or M query/parameter as one undoable edit; DAX, M and report references follow and loaded data is kept. dryRun previews it. */
    modelObjectRename: (params: RenameObjectParams, options?: O) => run('model.object.rename', params, options),
    /** Sets or clears the description of a table, column, measure or other model object as one undoable edit. */
    modelObjectSetDescription: (params: SetObjectDescriptionParams, options?: O) => run('model.object.setDescription', params, options),
    /** Adds a DAX measure to a table as one undoable edit and returns its id. */
    modelMeasureCreate: (params: CreateMeasureParams, options?: O) => run('model.measure.create', params, options),
    /** Changes a measure's expression, format (a format string, Desktop's format presets and currencies, or a dynamic format string), display folder, description or visibility as one undoable edit. */
    modelMeasureUpdate: (params: UpdateMeasureParams, options?: O) => run('model.measure.update', params, options),
    /** Deletes a measure as one undoable edit and lists what referred to it (DAX, report fields); dryRun only lists them. */
    modelMeasureDelete: (params: DeleteMeasureParams, options?: O) => run('model.measure.delete', params, options),
    /** Moves a measure to another home table as one undoable edit; DAX and report fields naming it with its old table follow, and its own DAX keeps its value. dryRun previews it. */
    modelMeasureMove: (params: MoveMeasureParams, options?: O) => run('model.measure.move', params, options),
    /** A measure's KPI: target, status (expression, thresholds, graphic) and trend. */
    modelMeasureKpiGet: (params: KpiGetParams, options?: O) => run('model.measure.kpi.get', params, options),
    /** Sets (replaces) or removes a measure's KPI as one undoable edit: a target (a measure, a value or DAX), a status from thresholds of the value-to-target ratio or from DAX with its graphic, and a trend. */
    modelMeasureKpiSet: (params: KpiSetParams, options?: O) => run('model.measure.kpi.set', params, options),
    /** Lists the presets, currencies and date/time formats of Desktop's Format controls for measures and columns. */
    modelFormatCatalog: (params: NumberFormatCatalogParams = {}, options?: O) => run('model.format.catalog', params, options),
    /** Reads a format string into Desktop's Format controls (preset, currency, thousands separator, decimal places), or builds the format string and PBI_FormatHint of such controls. */
    modelFormatDescribe: (params: FormatDescribeParams = {}, options?: O) => run('model.format.describe', params, options),
    /** Adds a relationship as one undoable edit; refuses a second active filter path and one-side keys with duplicates or blanks in the loaded data. Filters follow it at once. */
    modelRelationshipCreate: (params: CreateRelationshipParams, options?: O) => run('model.relationship.create', params, options),
    /** Changes a relationship's cardinality, cross-filter direction, security filtering or active state as one undoable edit; filters follow it at once. */
    modelRelationshipUpdate: (params: UpdateRelationshipParams, options?: O) => run('model.relationship.update', params, options),
    /** Deletes a relationship as one undoable edit and lists the DAX that names it and the visuals that lose their only filter path; dryRun only lists them. */
    modelRelationshipDelete: (params: DeleteRelationshipParams, options?: O) => run('model.relationship.delete', params, options),
    /** Checks a relationship create, update or delete without applying it (model rules, ambiguous paths, duplicate or blank one-side keys); suggests a cardinality from the data. */
    modelRelationshipValidate: (params: ValidateRelationshipParams, options?: O) => run('model.relationship.validate', params, options),
    /** Finds relationships as Desktop's Autodetect: same-named columns, one side unique and non-blank in the loaded data, no ambiguous path; apply creates them as one undo step. */
    modelRelationshipDetect: (params: DetectRelationshipsParams, options?: O) => run('model.relationship.detect', params, options),
    /** Adds a DAX calculated column to a table as one undoable edit, computes it over the loaded data and infers its data type unless dataType is given. */
    modelColumnCreate: (params: CreateColumnParams, options?: O) => run('model.column.create', params, options),
    /** Changes a column's expression, type (converting loaded data), format, folder, description, visibility, sort-by column, summarization, category or key flag; dependants are recomputed. */
    modelColumnUpdate: (params: UpdateColumnParams, options?: O) => run('model.column.update', params, options),
    /** Deletes a calculated column as one undoable edit and lists what referred to it; refuses data columns, and ones relationships, levels or sort orders use unless cascade deletes those too. */
    modelColumnDelete: (params: DeleteColumnParams, options?: O) => run('model.column.delete', params, options),
    /** Adds a DAX calculated table as one undoable edit: its columns and their data types come from the expression's result over the loaded data (else its formula), and it is computed at once. */
    modelTableCreate: (params: CreateTableParams, options?: O) => run('model.table.create', params, options),
    /** Changes a calculated table's DAX expression, its columns following the result, or a table's description or visibility; the table and what depends on it are recomputed. */
    modelTableUpdate: (params: UpdateTableParams, options?: O) => run('model.table.update', params, options),
    /** Marks a table as the date table with its date column after Desktop's checks over the loaded data, changes the date column, or unmarks it; one undo step. */
    modelTableMarkAsDate: (params: MarkAsDateParams, options?: O) => run('model.table.markAsDate', params, options),
    /** The file's auto date/time option, the hidden local date table of each date column and the date columns turning it on would cover. */
    modelAutoDateTimeGet: (params: AutoDateTimeGetParams, options?: O) => run('model.autoDateTime.get', params, options),
    /** Turns the file's auto date/time option on or off as one undoable edit: on adds a hidden local date table, relationship and variation for every eligible date column; off removes them. */
    modelAutoDateTimeSet: (params: AutoDateTimeSetParams, options?: O) => run('model.autoDateTime.set', params, options),
    /** The model's settings: discourage implicit measures, compatibility level (needed and raisable levels), culture, locale for import and auto date/time. */
    modelSettingsGet: (params: ModelSettingsGetParams, options?: O) => run('model.settings.get', params, options),
    /** Sets model settings as one undo step: discourage implicit measures, compatibility level (raise only), culture, locale for import and auto date/time; others are kept. */
    modelSettingsUpdate: (params: ModelSettingsUpdateParams, options?: O) => run('model.settings.update', params, options),
    /** Deletes a table with its columns, measures, relationships and role row filters as one undoable edit and lists what referred to it (DAX, report fields); dryRun only lists them. */
    modelTableDelete: (params: DeleteTableParams, options?: O) => run('model.table.delete', params, options),
    /** Creates a static import table from typed-in rows as one undoable edit, with the M query of Power BI Desktop's Create Table dialog (compressed rows, Changed Type), and loads it. */
    modelEnterData: (params: EnterDataParams, options?: O) => run('model.enterData', params, options),
    /** Replaces the columns and rows of a table created with Enter data as one undoable edit; kept columns keep their identity, lineage tags, measures and relationships, and the table is loaded again. */
    modelEnterDataUpdate: (params: UpdateEnterDataParams, options?: O) => run('model.enterData.update', params, options),
    /** Returns the columns, types and rows stored in the query of a table created with Enter data (to edit them again), or says that the table is not one. */
    modelEnterDataGet: (params: GetEnterDataParams, options?: O) => run('model.enterData.get', params, options),
    /** Adds a group column: named lists of values (with an optional Other group) or bins by size or count of a number or date column; one undoable edit. */
    modelGroupCreate: (params: CreateGroupParams, options?: O) => run('model.group.create', params, options),
    /** Redefines a group or bin column (its groups, Other group, bin size or count) and optionally renames it, as one undoable edit. */
    modelGroupUpdate: (params: UpdateGroupParams, options?: O) => run('model.group.update', params, options),
    /** Returns a group or bin column's definition, or a column's distinct values, range and suggested bin size for a new group. */
    modelGroupGet: (params: GetGroupParams, options?: O) => run('model.group.get', params, options),
    /** Adds a calculation group in Power BI Desktop's shape (Name column sorted by a hidden Ordinal) with its items; turns on discourage implicit measures in the same undo step. */
    modelCalcGroupCreate: (params: CreateCalcGroupParams, options?: O) => run('model.calcGroup.create', params, options),
    /** Sets a calculation group's precedence, description and selection expressions (multiple or empty, no selection; null clears) as one undoable edit. */
    modelCalcGroupUpdate: (params: UpdateCalcGroupParams, options?: O) => run('model.calcGroup.update', params, options),
    /** A calculation group's column, precedence, items (with their expressions, ordinals and format string expressions) and selection expressions. */
    modelCalcGroupGet: (params: CalcGroupTargetParams, options?: O) => run('model.calcGroup.get', params, options),
    /** Deletes a calculation group with its items as one undoable edit and lists what referred to it; dryRun only lists them. Discourage implicit measures stays on, as in Desktop. */
    modelCalcGroupDelete: (params: DeleteCalcGroupParams, options?: O) => run('model.calcGroup.delete', params, options),
    /** Adds a calculation item as one undoable edit and renumbers the items; the group's column has the row at once. DAX that does not parse is kept with a warning. */
    modelCalcItemCreate: (params: CreateCalcItemParams, options?: O) => run('model.calcItem.create', params, options),
    /** Renames a calculation item or sets its expression, description or format string expression ("" clears) as one undoable edit; DAX that does not parse is kept with a warning. */
    modelCalcItemUpdate: (params: UpdateCalcItemParams, options?: O) => run('model.calcItem.update', params, options),
    /** Deletes a calculation item as one undoable edit and numbers the others again in order; the group's column loses the row at once. */
    modelCalcItemDelete: (params: CalcItemTargetParams, options?: O) => run('model.calcItem.delete', params, options),
    /** Moves a calculation item to another position as one undoable edit and numbers the items again in order (the group's column sorts by them). */
    modelCalcItemMove: (params: MoveCalcItemParams, options?: O) => run('model.calcItem.move', params, options),
    /** Adds a field parameter (Modeling → New parameter → Fields) in Power BI Desktop's shape: a calculated table of NAMEOF references with display names and an order, computed at once; one undo step. */
    modelFieldParameterCreate: (params: CreateFieldParameterParams, options?: O) => run('model.fieldParameter.create', params, options),
    /** Sets a field parameter's fields (which, their order and display names) and description as one undoable edit; the table is computed again at once, its columns and lineage tags kept. */
    modelFieldParameterUpdate: (params: UpdateFieldParameterParams, options?: O) => run('model.fieldParameter.update', params, options),
    /** A field parameter's columns and fields in order: display name, table, measure or column, and order. */
    modelFieldParameterGet: (params: FieldParameterTargetParams, options?: O) => run('model.fieldParameter.get', params, options),
    /** Adds a what-if parameter in Power BI Desktop's shape: a GENERATESERIES table, a `<Name> Value` measure and optionally a single value slider on a page; one undo step. */
    modelWhatIfCreate: (params: CreateWhatIfParams, options?: O) => run('model.whatIf.create', params, options),
    /** Sets a what-if parameter's data type, range, increment, default and description as one undo step; the table is computed again, columns and lineage tags kept. */
    modelWhatIfUpdate: (params: UpdateWhatIfParams, options?: O) => run('model.whatIf.update', params, options),
    /** A what-if parameter's column, measure, data type, range, increment, default and value count. */
    modelWhatIfGet: (params: WhatIfTargetParams, options?: O) => run('model.whatIf.get', params, options),
    /** Adds a row-level security role (Modeling → Manage roles → New) with its table filters (DAX or simple rules) and members as text. */
    securityRoleCreate: (params: RoleCreateParams, options?: O) => run('security.role.create', params, options),
    /** Renames a row-level security role or changes its description, model permission or members (as text) in one undo step; "View as" follows a rename. */
    securityRoleUpdate: (params: RoleUpdateParams, options?: O) => run('security.role.update', params, options),
    /** Deletes a row-level security role with its table filters (undoable); it leaves an active "View as". */
    securityRoleDelete: (params: RoleDeleteParams, options?: O) => run('security.role.delete', params, options),
    /** Sets or clears a role's DAX row filter on one table, given as DAX or as simple rules (column, operator, values) compiled to DAX; object-level security on the table is kept. */
    securityRoleSetTablePermission: (params: SetTablePermissionParams, options?: O) => run('security.role.setTablePermission', params, options),
    /** Hides a table or columns from a role's users (object-level security, metadataPermission none) or shows them again (read or default); the table's row filter is kept. */
    securityRoleSetObjectPermission: (params: SetObjectPermissionParams, options?: O) => run('security.role.setObjectPermission', params, options),
    /** Adds a perspective: tables with all or selected columns, measures and hierarchies (a DashCraft addition; Desktop has no perspective editor). */
    modelPerspectiveCreate: (params: PerspectiveCreateParams, options?: O) => run('model.perspective.create', params, options),
    /** Renames a perspective, changes its description or sets its tables, columns, measures and hierarchies in one undo step; "View as" follows a rename. */
    modelPerspectiveUpdate: (params: PerspectiveUpdateParams, options?: O) => run('model.perspective.update', params, options),
    /** Deletes a perspective (undoable); it leaves an active "View as". */
    modelPerspectiveDelete: (params: PerspectiveDeleteParams, options?: O) => run('model.perspective.delete', params, options),
    /** Adds a culture (a language such as pt-PT) to translate captions, descriptions and display folders into (a DashCraft addition; Desktop has no translation editor). */
    modelCultureCreate: (params: CultureCreateParams, options?: O) => run('model.culture.create', params, options),
    /** Deletes a culture with its translations (undoable); it leaves an active "View as". */
    modelCultureDelete: (params: CultureDeleteParams, options?: O) => run('model.culture.delete', params, options),
    /** Sets or clears the translated caption, description and/or display folder of the model, a table, column, measure, hierarchy or level in a culture, in one undo step. */
    modelTranslationSet: (params: TranslationSetParams, options?: O) => run('model.translation.set', params, options),
    /** Sets the Q&A synonyms of a table, column or measure in a culture's linguistic schema (the default culture when none is named), in one undo step; other terms and the rest of the schema are kept. */
    modelSynonymsSet: (params: SynonymsSetParams, options?: O) => run('model.synonyms.set', params, options),
    /** Adds a user-defined DAX function to the model, `(params) => body`, that measures, calculated columns and queries call by name. */
    modelFunctionCreate: (params: FunctionCreateParams, options?: O) => run('model.function.create', params, options),
    /** Renames a user-defined function or changes its definition or description in one undo step; the calculated columns that call it are recomputed. */
    modelFunctionUpdate: (params: FunctionUpdateParams, options?: O) => run('model.function.update', params, options),
    /** Deletes a user-defined function (undoable) and lists the measures, columns, tables and functions that call it, which fail until they are changed; `dryRun` only lists them. */
    modelFunctionDelete: (params: FunctionDeleteParams, options?: O) => run('model.function.delete', params, options),
    /** Adds a user hierarchy over columns of a table as one undoable edit; levels are listed top first and named after their columns unless named. */
    modelHierarchyCreate: (params: CreateHierarchyParams, options?: O) => run('model.hierarchy.create', params, options),
    /** Deletes a user hierarchy with its levels as one undoable edit and lists the report fields that used it; dryRun only lists them. */
    modelHierarchyDelete: (params: DeleteHierarchyParams, options?: O) => run('model.hierarchy.delete', params, options),
    /** Renames a user hierarchy, sets its description, display folder or hidden flag, and adds, removes, reorders or renames its levels as one undoable edit; report fields follow renamed levels. */
    modelHierarchyUpdate: (params: UpdateHierarchyParams, options?: O) => run('model.hierarchy.update', params, options),
    /** Lists what refers to a table, column, measure, hierarchy, level or relationship: DAX, relationships, hierarchies, sort-by columns, roles and report fields. */
    modelDependencies: (params: DependenciesParams, options?: O) => run('model.dependencies', params, options),
    /** Moves table cards, adds and removes tables (with their related tables), and creates, renames and deletes Model view layouts, as one undo step; saved in diagramLayout.json. */
    modelDiagramUpdate: (params: DiagramUpdateParams, options?: O) => run('model.diagram.update', params, options),
    /** Moves a visual or a visual group (with the visuals in it) on its page as one undoable edit. */
    reportVisualMove: (params: MoveVisualParams, options?: O) => run('report.visual.move', params, options),
    /** Resizes a visual or a visual group (top-left corner fixed unless x or y is given; the visuals in a group scale with it unless it scrolls) as one undoable edit. */
    reportVisualResize: (params: ResizeVisualParams, options?: O) => run('report.visual.resize', params, options),
    /** Returns the data roles, limits and measure support of a visual type. */
    reportVisualWells: (params: VisualWellsParams, options?: O) => run('report.visual.wells', params, options),
    /** Adds a new visual container to a report page as one undoable edit. */
    reportVisualAdd: (params: AddVisualParams, options?: O) => run('report.visual.add', params, options),
    /** Removes a visual from a report page as one undoable edit. */
    reportVisualDelete: (params: DeleteVisualParams, options?: O) => run('report.visual.delete', params, options),
    /** Switches a visual's visualType and prunes incompatible wells as one undoable edit. */
    reportVisualChangeType: (params: ChangeVisualTypeParams, options?: O) => run('report.visual.changeType', params, options),
    /** Adds a model column or measure to a visual's data well as one undoable edit. */
    reportVisualAddField: (params: AddVisualFieldParams, options?: O) => run('report.visual.addField', params, options),
    /** Unbinds a field from a visual's data well as one undoable edit. */
    reportVisualRemoveField: (params: RemoveVisualFieldParams, options?: O) => run('report.visual.removeField', params, options),
    /** Reorders a bound field within its well or moves it across wells as one undoable edit. */
    reportVisualMoveField: (params: MoveVisualFieldParams, options?: O) => run('report.visual.moveField', params, options),
    /** Returns the Format pane properties of a visual (or visual type): type, default, selector, renderer status, and the visual's current and effective values. */
    reportVisualFormatCatalog: (params: FormatCatalogParams = {}, options?: O) => run('report.visual.formatCatalog', params, options),
    /** Sets one Format pane property of a visual (in objects or visualContainerObjects, as Desktop encodes it) as one undoable edit. */
    reportVisualSetProperty: (params: SetPropertyParams, options?: O) => run('report.visual.setProperty', params, options),
    /** Removes one Format pane property from a visual so the theme or built-in default applies, as one undoable edit. */
    reportVisualResetProperty: (params: ResetPropertyParams, options?: O) => run('report.visual.resetProperty', params, options),
    /** Adds a new blank page to a report as one undoable edit. */
    reportPageAdd: (params: AddPageParams, options?: O) => run('report.page.add', params, options),
    /** Changes a report page's display name as one undoable edit. */
    reportPageRename: (params: RenamePageParams, options?: O) => run('report.page.rename', params, options),
    /** Removes a page from a report as one undoable edit. */
    reportPageDelete: (params: DeletePageParams, options?: O) => run('report.page.delete', params, options),
    /** Writes the applied slicer selections and changed filters into the report as one undoable edit, so a save keeps them; refused when persistent filters are off. */
    reportStatePersist: (params: PersistStateParams, options?: O) => run('report.state.persist', params, options),
    /** Applies a group of document edits atomically as one undoable history step. */
    docApplyEdits: (params: ApplyEditsParams, options?: O) => run('doc.applyEdits', params, options),
    /** Undoes the latest document edit. */
    docUndo: (params: DocumentParams, options?: O) => run('doc.undo', params, options),
    /** Reapplies the latest undone document edit. */
    docRedo: (params: DocumentParams, options?: O) => run('doc.redo', params, options),
    /** Returns the document revision, dirty state and undo/redo availability. */
    docHistory: (params: DocumentParams, options?: O) => run('doc.history', params, options),
    /** Saves the edits into the opened PBIP project, writing only changed files; files changed on disk since the open are a conflict unless overwrite. */
    docSave: (params: DocumentSaveParams, options?: O) => run('doc.save', params, options),
    /** Saves the document, edits included, as a new PBIP project from any format and continues editing there: later doc.save writes to it; imported data is not carried over. */
    docSaveAs: (params: DocumentSaveAsParams, options?: O) => run('doc.saveAs', params, options),
    /** Broken-reference and model checks (visual fields, queryRefs, filters, DAX/M, relationships and filter paths, sort-by columns, layout) of the document as edited, as the `lint --json` report. */
    docLint: (params: DocLintParams, options?: O) => run('doc.lint', params, options),
    /** Runs Best Practice Analyzer rules (the 71 built-in rules and rule files) on the model as edited; rules the interpreter cannot evaluate are reported, not skipped. */
    modelAnalyze: (params: ModelAnalyzeParams, options?: O) => run('model.analyze', params, options),
    /** Loads the data offline (PBIP cache, M partitions with the blob map, embedded PBIX data, calculated objects); per-table rows, time and status. */
    dataRefresh: (params: DataRefreshParams, options?: O) => run('data.refresh', params, options),
    /** Loaded rows, columns and last refresh status of every table, the derived columns and the local data cache. */
    dataTables: (params: DocParams, options?: O) => run('data.tables', params, options),
    /** One page of a table's rows (sorted, SQL-filtered), raw or formatted; loads the data on first use. */
    dataPage: (params: DataPageParams, options?: O) => run('data.page', params, options),
    /** Rows, blanks, distinct count, min and max of one column, optionally of the rows passing a SQL filter; loads the data on first use. */
    dataColumnStats: (params: ColumnParams, options?: O) => run('data.columnStats', params, options),
    /** Replaces a table's data with a CSV ("Load CSV manually…") and recomputes what depends on it. */
    dataLoadCsv: (params: DataLoadCsvParams, options?: O) => run('data.loadCsv', params, options),
    /** Lists worksheets, defined Excel tables, columns and row estimates inside an .xlsx workbook. */
    dataInspectXlsx: (params: DataInspectXlsxParams, options?: O) => run('data.inspectXlsx', params, options),
    /** Replaces a table's data with a sheet or table from an .xlsx workbook and recomputes what depends on it. */
    dataLoadXlsx: (params: DataLoadXlsxParams, options?: O) => run('data.loadXlsx', params, options),
    /** Adds a session-only column (people parsing or a DAX expression), re-applied after every refresh; never saved to the model. */
    dataAddDerivedColumn: (params: DataAddDerivedColumnParams, options?: O) => run('data.addDerivedColumn', params, options),
    /** Removes a session derived column from the table data and the session model. */
    dataRemoveDerivedColumn: (params: DerivedRefParams, options?: O) => run('data.removeDerivedColumn', params, options),
    /** Views the data as roles and/or a user (row-level security), a perspective or a culture (translated captions; neither is security). None stops it. */
    securityViewAs: (params: SecurityViewAsParams, options?: O) => run('security.viewAs', params, options),
    /** Evaluates a DAX query (EVALUATE …) and returns columns and rows per result table; loads the data on first use. */
    daxQuery: (params: DaxQueryParams, options?: O) => run('dax.query', params, options),
    /** One measure's value (raw and formatted, or ⚠ error with its DAX) under report/page and column filters. */
    daxEvaluateMeasure: (params: EvaluateMeasureParams, options?: O) => run('dax.evaluateMeasure', params, options),
    /** Every measure's formatted value under optional report/page filters; failed measures show ⚠ and their DAX. */
    measuresValues: (params: MeasuresValuesParams, options?: O) => run('measures.values', params, options),
    /** Syntax errors, unknown tables, columns and measures (with a did-you-mean suggestion), wrong argument counts and functions DashCraft cannot evaluate, for a DAX expression or query; no data is loaded. */
    daxDiagnostics: (params: DaxDiagnosticsParams, options?: O) => run('dax.diagnostics', params, options),
    /** The DAX function call around a cursor: its signature, parameters, return type, description and the parameter the cursor is in; works on text that does not parse yet. */
    daxSignatureHelp: (params: DaxSignatureHelpParams, options?: O) => run('dax.signatureHelp', params, options),
    /** Describes the DAX function, table, column, measure, variable or keyword at a cursor: signature and description, data type, expression, format string; no data is loaded. */
    daxHover: (params: DaxHoverParams, options?: O) => run('dax.hover', params, options),
    /** The DAX functions, tables, columns, measures, variables and keywords that fit at a cursor, best match first, with the text to insert; works on text that does not parse yet. */
    daxComplete: (params: DaxCompleteParams, options?: O) => run('dax.complete', params, options),
    /** What every token of a DAX text is (keyword, function, table, column, measure, variable, parameter, literal, comment) for highlighting, with declarations and unknown names marked. */
    daxTokens: (params: DaxTokensParams, options?: O) => run('dax.tokens', params, options),
    /** The symbol at a cursor in a DAX text, where the text declares it and every place it occurs (go to definition, find references); model objects carry their objectId. */
    daxReferences: (params: DaxReferencesParams, options?: O) => run('dax.references', params, options),
    /** Lays out a DAX expression or query within a line width, keeping comments and meaning (only whitespace and keyword/function case change); idempotent, no data is loaded. */
    daxFormat: (params: DaxFormatParams, options?: O) => run('dax.format', params, options),
    /** Syntax errors, unknown names, wrong argument counts and unsupported names in an M query or section, with Power BI Desktop's messages. */
    mDiagnostics: (params: MDiagnosticsParams, options?: O) => run('m.diagnostics', params, options),
    /** Describes the M name at a cursor as Power BI Desktop binds it: step, parameter or field of the text, query, parameter or table of the model, library name or keyword. */
    mHover: (params: MHoverParams, options?: O) => run('m.hover', params, options),
    /** The M function call around a cursor: library function, #date-style constructor, function step or function query, its parameters and the one the cursor is in; works on unparsed text. */
    mSignatureHelp: (params: MSignatureHelpParams, options?: O) => run('m.signatureHelp', params, options),
    /** The M names that fit at a cursor, best match first, with the text to insert: steps and parameters in scope, the model's queries, keywords, library names, or types after as. */
    mComplete: (params: MCompleteParams, options?: O) => run('m.complete', params, options),
    /** Lays out an M query or section within a line width, one let step per line, keeping comments and meaning (only whitespace changes); idempotent, nothing is evaluated. */
    mFormat: (params: MFormatParams, options?: O) => run('m.format', params, options),
    /** Extracts ordered let steps from an M query and evaluates the selected step to a bounded table or value preview. */
    mPreview: (params: MPreviewParams, options?: O) => run('m.preview', params, options),
    /** What Microsoft's TMDL reader rejects in TMDL files: unknown keywords, wrong forms and values, levels, duplicates and unresolved references, with the closest name. */
    tmdlDiagnostics: (params: TmdlDiagnosticsParams, options?: O) => run('tmdl.diagnostics', params, options),
    /** The TMDL keywords, values and object names that fit at a cursor, as Microsoft's TMDL reader accepts them there, best match first, with the text to insert. */
    tmdlComplete: (params: TmdlCompleteParams, options?: O) => run('tmdl.complete', params, options),
    /** Describes the TMDL word at a cursor: a keyword's forms, value and level, an enumeration value, or the object a reference names and where it is declared. */
    tmdlHover: (params: TmdlHoverParams, options?: O) => run('tmdl.hover', params, options),
    /** Lays out a TMDL file as Power BI Desktop writes it: indentation, spacing, blank lines, expression blocks; only white space changes, checked by reading the result back. */
    tmdlFormat: (params: TmdlFormatParams, options?: O) => run('tmdl.format', params, options),
    /** Renders a report page to SVG or PNG (inline, base64 for PNG, or to outputPath) with per-visual status; loads the data on first use. */
    renderPage: (params: RenderPageParams, options?: O) => run('render.page', params, options),
    /** Renders one visual of a page, cropped to its container, to SVG or PNG (with the page's filters, slicers and interactions). */
    renderVisual: (params: RenderVisualParams, options?: O) => run('render.visual', params, options),
    /** Renders a page with its current interaction state: SVG, hit regions, visuals, slicer/cross-filter selections and effective filters. */
    canvasRender: (params: CanvasRenderParams, options?: O) => run('canvas.render', params, options),
    /** Applies a click on a hit region (slicer item, data point, button, dropdown) and returns the re-rendered page and any button action. */
    canvasClick: (params: CanvasClickParams, options?: O) => run('canvas.click', params, options),
    /** Scrolls a table, matrix, slicer or card by a delta (clamped to its range) and returns the re-rendered page. */
    canvasScroll: (params: CanvasScrollParams, options?: O) => run('canvas.scroll', params, options),
    /** Replaces a slicer's selection by value (no hit ids needed) and returns the re-rendered page. */
    canvasSetSlicer: (params: CanvasSetSlicerParams, options?: O) => run('canvas.setSlicer', params, options),
    /** Filters a numeric or date range slicer to a lower and/or upper bound (a date includes the whole day), or a single value slider to the value `low`, and returns the re-rendered page. */
    canvasSetRange: (params: CanvasSetRangeParams, options?: O) => run('canvas.setRange', params, options),
    /** Filters a date slicer to a relative period ("Last 3 months", "This year", "Next 2 hours") of the session clock and returns the re-rendered page. */
    canvasSetRelativeDate: (params: CanvasSetRelativeDateParams, options?: O) => run('canvas.setRelativeDate', params, options),
    /** Shows one visual filling the page (focus mode), optionally with its data as a table below it; without a visual goes back to the report. */
    canvasFocus: (params: CanvasFocusParams, options?: O) => run('canvas.focus', params, options),
    /** Shows a visual with its data as a table below it, filling the page (focus mode); without a visual goes back to the report. */
    canvasShowAsTable: (params: CanvasVisualParams, options?: O) => run('canvas.showAsTable', params, options),
    /** Spotlights a visual (the other visuals fade); without a visual ends the spotlight. */
    canvasSetSpotlight: (params: CanvasVisualParams, options?: O) => run('canvas.setSpotlight', params, options),
    /** Sorts a visual by one of its fields (the header's "Sort axis"), changes the sort direction or restores the saved sort. */
    canvasSortVisual: (params: CanvasSortVisualParams, options?: O) => run('canvas.sortVisual', params, options),
    /** Clears a slicer's selection ("Clear selections") or the page's cross-filter, and returns the re-rendered page. */
    canvasClearSelections: (params: CanvasClearParams, options?: O) => run('canvas.clearSelections', params, options),
    /** Applies pending slicer selections (made while the page has an "Apply all slicers" button or the report adds an Apply button to slicers), and returns the re-rendered page. */
    canvasApplySlicers: (params: CanvasApplySlicersParams, options?: O) => run('canvas.applySlicers', params, options),
    /** Filters a slicer's list (or open dropdown) by a search text and returns the re-rendered page. */
    canvasSetSlicerSearch: (params: CanvasSearchParams, options?: O) => run('canvas.setSlicerSearch', params, options),
    /** Expands or collapses the matrix row of a cell hit, or the row of a slicer over several fields, and returns the re-rendered page. */
    canvasToggleMatrixRow: (params: CanvasHitParams, options?: O) => run('canvas.toggleMatrixRow', params, options),
    /** Closes the open slicer dropdowns of a page. */
    canvasClosePopups: (params: CanvasClosePopupsParams, options?: O) => run('canvas.closePopups', params, options),
    /** Back to the report's saved slicer selections, no cross-filter, scroll and dropdowns reset; returns the re-rendered page. */
    canvasReset: (params: CanvasPageParams, options?: O) => run('canvas.reset', params, options),
    /** Applies a report bookmark to the canvas (page, slicers, filters, visibility, sort, drill and spotlight; all or only its target visuals) and renders the page it shows; lists the parts not applied yet. */
    canvasApplyBookmark: (params: CanvasBookmarkParams, options?: O) => run('canvas.applyBookmark', params, options),
    /** The hover tooltip (category, series, values) of a data point hit, from the last render. */
    canvasTooltip: (params: CanvasHitParams, options?: O) => run('canvas.tooltip', params, options),
    /** Renders the report-page tooltip of a data point hit, filtered by the point and the page's filters and slicers. */
    canvasTooltipPage: (params: CanvasHitParams, options?: O) => run('canvas.tooltipPage', params, options),
    /** What a data point's context menu can copy ("Copy value", "Copy selection"), from the last render. */
    canvasContextMenu: (params: CanvasHitParams, options?: O) => run('canvas.contextMenu', params, options),
    /** Drills a visual with several axis (or matrix row) fields: down on a data point, up, to the next level or expanded one level; returns the re-rendered page. */
    canvasDrill: (params: CanvasDrillParams, options?: O) => run('canvas.drill', params, options),
    /** The drillthrough pages a data point hit can drill through to (the "Drill through" menu). */
    canvasDrillthroughTargets: (params: CanvasHitParams, options?: O) => run('canvas.drillthroughTargets', params, options),
    /** Drills through from a data point (or the page's selection) to a drillthrough page (also of another report): filters it on the point's values, keeps the source's filters if set and renders it. */
    canvasDrillthrough: (params: CanvasDrillthroughParams, options?: O) => run('canvas.drillthrough', params, options),
    /** The page's current interaction state (slicer selections, cross-filter) and view state, as JSON. */
    canvasState: (params: CanvasPageParams, options?: O) => run('canvas.state', params, options),
    /** Writes one table's data as CSV or Parquet (with model metadata); loads the data on first use. */
    exportTable: (params: ExportTableParams, options?: O) => run('export.table', params, options),
    /** Exports a visual's summarized data or its underlying rows as CSV, with the page's filters, slicers and selections applied. */
    exportVisualData: (params: ExportVisualDataParams, options?: O) => run('export.visualData', params, options),
    /** The model documentation as JSON (model doc) or a Markdown data dictionary, inline or to a file; no data needed. */
    exportModel: (params: ExportModelParams, options?: O) => run('export.model', params, options),
    /** Exports one, selected, or all report pages to a deterministic vector PDF (inline base64 or to outputPath); loads data on first use. */
    exportPdf: (params: ExportPdfParams, options?: O) => run('export.pdf', params, options),
    /** Writes the document, unsaved edits included, as a PBIP project (TMDL + PBIR) into a folder; the open document keeps its source (doc.saveAs moves it). */
    convertPbip: (params: ConvertPbipParams, options?: O) => run('convert.pbip', params, options),
    /** Writes a PBIT template (model schema and one report, no data), unsaved edits included. */
    convertPbit: (params: ConvertPbitParams, options?: O) => run('convert.pbit', params, options),
    /** Writes a PBIX: an opened PBIX repacked with its edits, a PBIX built from scratch with the model and its loaded data (mode full), or a thin report live-connected to a model. */
    convertPbix: (params: ConvertPbixParams, options?: O) => run('convert.pbix', params, options),
    /** Parses one people-picker cell (a Python-style list of dicts) into `First Last` names (the "Parse people field" transform). */
    textParsePeople: (params: ParsePeopleParams, options?: O) => run('text.parsePeople', params, options),
    /** Parses every cell of a text column as a people list: outcome counts and distinct samples with their parsed form (before data.addDerivedColumn). */
    textPreviewPeople: (params: PreviewPeopleParams, options?: O) => run('text.previewPeople', params, options),
    /** Whether AI is enabled, configured providers (never keys), recorded consents, limits and which capabilities are implemented. No network. */
    aiStatus: (params: NoParams = {}, options?: O) => run('ai.status', params, options),
    /** The exact request an AI capability would send (key redacted), its data-exposure class and consent status. Never sends anything; works while AI is disabled. */
    aiPreview: (params: AiPreviewParams, options?: O) => run('ai.preview', params, options),
    /** Explains a measure with an AI model: summary, Markdown explanation, filter-context notes, dependencies, caveats. Sends model metadata only; needs AI enabled and consent. */
    aiExplainMeasure: (params: ExplainMeasureParams, options?: O) => run('ai.explainMeasure', params, options),
    /** Natural language → a DAX measure suggestion, parsed locally with diagnostics and optionally evaluated; never written to the model. Needs AI enabled and consent. */
    aiGenerateMeasure: (params: GenerateMeasureParams, options?: O) => run('ai.generateMeasure', params, options),
    /** Records a person's consent to send one capability's data (metadata or sample) to one provider endpoint. Not available to agents. */
    aiConsentGrant: (params: ConsentGrantParams, options?: O) => run('ai.consent.grant', params, options),
    /** Removes recorded consents of a provider (one capability or all). Not available to agents. */
    aiConsentRevoke: (params: ConsentRevokeParams, options?: O) => run('ai.consent.revoke', params, options),
    /** Changes the AI settings (enable, providers, default provider, limits, sample rows); never holds keys. Not available to agents. */
    aiSettingsSet: (params: SettingsSetParams = {}, options?: O) => run('ai.settings.set', params, options),
    /** Stores a provider's API key in the OS keychain. Desktop app only (the key travels in the parameters); use `dashcraft ai login` on the command line. */
    aiApiKeySet: (params: ApiKeySetParams, options?: O) => run('ai.apiKey.set', params, options),
    /** Deletes a provider's API key from the OS keychain (DASHCRAFT_AI_API_KEY is not affected). Not available to agents. */
    aiApiKeyClear: (params: ApiKeyClearParams, options?: O) => run('ai.apiKey.clear', params, options),
  }
}
