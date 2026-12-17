// Pure helpers of the modeling editors (M10.3 column properties in the Properties pane and the new
// calculated column of the formula bar, M10.2 and M10.4 new measures, new calculated tables, a
// measure's home table and Mark as date table, M10.6 Manage relationships): option lists, the
// registry edits they make and the labels of their undo steps. No backend calls, so they are
// unit-tested with `node --test`.

import type { ColumnDto, RelationshipCardinality, RelationshipDto, TableDto } from './bindings.ts'
import type { DataCategoryParam, DataTypeParam, DateTableValidationOut, EditOperation, RecalculatedOut, RelationshipEditParam, SummarizeByParam } from './ops.gen.ts'

/** A select option of a Properties pane field or the relationship editor. */
export interface Option {
  value: string
  label: string
}

// -------------------------------------------------------------------------------------------------
// Column properties
// -------------------------------------------------------------------------------------------------

/** The column properties the Properties pane's column section edits. */
export type ColumnField = 'dataType' | 'isHidden' | 'sortByColumn' | 'summarizeBy' | 'dataCategory' | 'isKey'

export const DATA_TYPES: Option[] = [
  { value: 'string', label: 'Text' },
  { value: 'int64', label: 'Whole number' },
  { value: 'double', label: 'Decimal number' },
  { value: 'decimal', label: 'Fixed decimal' },
  { value: 'dateTime', label: 'Date/time' },
  { value: 'boolean', label: 'True/false' },
]

/** Presets write ordinary format strings; custom strings remain editable. */
export const FORMAT_PRESETS: Option[] = [
  { value: '', label: 'None' },
  { value: '0', label: 'Whole number' },
  { value: '0.00', label: 'Decimal (2 places)' },
  { value: '#,##0', label: 'Thousands separator' },
  { value: '#,##0.00', label: 'Thousands separator (2 places)' },
  { value: '$#,##0.00', label: 'Currency ($)' },
  { value: '0%', label: 'Percent' },
  { value: '0.00%', label: 'Percent (2 places)' },
  { value: 'yyyy-MM-dd', label: 'Date (ISO)' },
  { value: 'yyyy-MM-dd HH:mm:ss', label: 'Date and time (ISO)' },
]

export function formatPresetOptions(format: string | null): Option[] {
  const current = format ?? ''
  return FORMAT_PRESETS.some((o) => o.value === current)
    ? FORMAT_PRESETS
    : [...FORMAT_PRESETS, { value: current, label: 'Custom' }]
}

/** A committed type change can leave a calculated column or dependent without values. */
export function conversionWarnings(recalculated: RecalculatedOut[]): string[] {
  return recalculated.filter((r) => r.status.state === 'error').map((r) => {
    const name = r.column ? `${r.table}[${r.column}]` : r.table
    return `${name}: ${r.status.message ?? 'Recalculation failed; values are unavailable.'}`
  })
}

/** Labels in Desktop's order (Column tools → Summarization); `''` is the default. */
export const SUMMARIZE_BY: Option[] = [
  { value: '', label: 'Default' },
  { value: 'none', label: "Don't summarize" },
  { value: 'sum', label: 'Sum' },
  { value: 'average', label: 'Average' },
  { value: 'min', label: 'Minimum' },
  { value: 'max', label: 'Maximum' },
  { value: 'count', label: 'Count' },
  { value: 'distinctCount', label: 'Count (Distinct)' },
]

/** Desktop's data categories (Column tools → Data category); `''` is Uncategorized. */
export const DATA_CATEGORIES: Option[] = [
  { value: '', label: 'Uncategorized' },
  { value: 'address', label: 'Address' },
  { value: 'city', label: 'City' },
  { value: 'continent', label: 'Continent' },
  { value: 'country', label: 'Country/Region' },
  { value: 'county', label: 'County' },
  { value: 'latitude', label: 'Latitude' },
  { value: 'longitude', label: 'Longitude' },
  { value: 'place', label: 'Place' },
  { value: 'postalCode', label: 'Postal code' },
  { value: 'stateOrProvince', label: 'State or Province' },
  { value: 'webUrl', label: 'Web URL' },
  { value: 'imageUrl', label: 'Image URL' },
  { value: 'barcode', label: 'Barcode' },
]

/** The field names of undo labels: `Change the sort by column of column 'Month'`. */
export const COLUMN_FIELD_NAMES: Record<ColumnField, string> = {
  dataType: 'data type',
  isHidden: 'visibility',
  sortByColumn: 'sort by column',
  summarizeBy: 'summarization',
  dataCategory: 'data category',
  isKey: 'key',
}

/** The read-only Properties rows the column section replaces. */
export const COLUMN_FIELD_LABELS = ['Data type', 'Hidden', 'Sort by column', 'Summarize by', 'Data category', 'Key']

/** The model's data category (TOM spelling, `StateOrProvince`) as the select's value. */
export function dataCategoryValue(category: string | null | undefined): string {
  if (!category) return ''
  const value = category.charAt(0).toLowerCase() + category.slice(1)
  return DATA_CATEGORIES.some((o) => o.value === value) ? value : category
}

/** The model's summarization (`sum`, `default`, …) as the select's value. */
export function summarizeByValue(summarizeBy: string | null | undefined): string {
  return !summarizeBy || summarizeBy === 'default' ? '' : summarizeBy
}

/**
 * The options of a select with the current value kept even when the list does not have it (a
 * category this version does not offer stays visible, not silently replaced).
 */
export function withCurrent(options: Option[], current: string): Option[] {
  return current === '' || options.some((o) => o.value === current) ? options : [...options, { value: current, label: current }]
}

/** Sort by column: the table's other columns (`''` sorts by the column itself, the default). */
export function sortByOptions(table: Pick<TableDto, 'columns'>, column: Pick<ColumnDto, 'id'>): Option[] {
  const others = table.columns.filter((c) => c.id !== column.id && c.kind !== 'rowNumber')
  return [{ value: '', label: 'None (sort by this column)' }, ...others.map((c) => ({ value: c.name, label: c.name }))]
}

/** The `updateColumn` edit of one changed field (`''` clears it; Key takes `'true'` / `'false'`). */
export function columnPatch(columnId: number, field: ColumnField, value: string): EditOperation {
  switch (field) {
    case 'dataType':
      return { type: 'updateColumn', columnId, dataType: value as DataTypeParam }
    case 'isHidden':
      return { type: 'updateColumn', columnId, isHidden: value === 'true' }
    case 'sortByColumn':
      return { type: 'updateColumn', columnId, sortByColumn: value === '' ? null : value }
    case 'summarizeBy':
      return { type: 'updateColumn', columnId, summarizeBy: value === '' ? null : (value as SummarizeByParam) }
    case 'dataCategory':
      return { type: 'updateColumn', columnId, dataCategory: value === '' ? null : (value as DataCategoryParam) }
    case 'isKey':
      return { type: 'updateColumn', columnId, isKey: value === 'true' }
  }
}

// -------------------------------------------------------------------------------------------------
// New calculated column
// -------------------------------------------------------------------------------------------------

/**
 * The name a new column starts with: "Column", else "Column 2", "Column 3", … the first that no
 * column or measure of the table has (case-insensitive, as DAX names are).
 */
export function newColumnName(table: Pick<TableDto, 'columns' | 'measures'>): string {
  const taken = new Set([...table.columns, ...table.measures].map((o) => o.name.toLowerCase()))
  if (!taken.has('column')) return 'Column'
  let n = 2
  while (taken.has(`column ${n}`)) n++
  return `Column ${n}`
}

/** Why "New column" cannot add a calculated column to `table`, or `null` when it can. */
export function newColumnBlocker(table: Pick<TableDto, 'name' | 'kind'> | null, editable: boolean): string | null {
  if (!editable) return 'New column needs a document with a local model'
  if (!table) return 'Select a table or one of its fields in the Data pane first'
  if (table.kind === 'calculationGroup') return `'${table.name}' is a calculation group: it cannot have calculated columns`
  if (table.kind === 'remote') return `'${table.name}' is not available offline: a calculated column cannot be computed`
  return null
}

/** A failed `model.column.create` in the formula bar's words (it has no data type field). */
export function newColumnError(error: string): string {
  return error.includes('give dataType')
    ? "The new column's data type cannot be inferred from its formula or its values. Change the expression (for example with CONVERT) or refresh the table's data."
    : error
}

// -------------------------------------------------------------------------------------------------
// New measure, new calculated table, measure home table
// -------------------------------------------------------------------------------------------------

/** `base`, else `base 2`, `base 3`, … the first not in `taken` (lower-case names). */
function nextFreeName(base: string, taken: Set<string>): string {
  if (!taken.has(base.toLowerCase())) return base
  let n = 2
  while (taken.has(`${base} ${n}`.toLowerCase())) n++
  return `${base} ${n}`
}

/**
 * The name a new measure starts with: "Measure", else "Measure 2", … the first that no measure of
 * the model (measure names are model-wide) and no column of its home `table` has
 * (case-insensitive).
 */
export function newMeasureName(tables: Pick<TableDto, 'measures'>[], table: Pick<TableDto, 'columns'> | null): string {
  const taken = new Set([...tables.flatMap((t) => t.measures), ...(table?.columns ?? [])].map((o) => o.name.toLowerCase()))
  return nextFreeName('Measure', taken)
}

/** The name a new calculated table starts with: "Table", else "Table 2", … the first no table or query has. */
export function newTableName(tables: Pick<TableDto, 'name'>[], queries: { name: string }[] = []): string {
  return nextFreeName('Table', new Set([...tables, ...queries].map((o) => o.name.toLowerCase())))
}

/** Whether `table` can be a measure's home table (not a calculation group). */
export function canHoldMeasures(table: Pick<TableDto, 'kind'>): boolean {
  return table.kind !== 'calculationGroup'
}

/**
 * The home table of a new measure: `preferred` (the selected table, or the table of the selected
 * field), else the first visible table that can hold measures, else the first such table.
 */
export function newMeasureTable<T extends Pick<TableDto, 'kind' | 'hidden'>>(tables: T[], preferred: T | null): T | null {
  if (preferred) return preferred
  return tables.find((t) => !t.hidden && canHoldMeasures(t)) ?? tables.find(canHoldMeasures) ?? null
}

/** Why "New measure" cannot add a measure to `table`, or `null` when it can. */
export function newMeasureBlocker(table: Pick<TableDto, 'name' | 'kind'> | null, editable: boolean): string | null {
  if (!editable) return 'New measure needs a document with a local model'
  if (!table) return 'The model has no table to hold a measure'
  if (!canHoldMeasures(table)) return `'${table.name}' is a calculation group: it cannot hold measures`
  return null
}

/** Why "New table" cannot add a calculated table, or `null` when it can. */
export function newTableBlocker(editable: boolean): string | null {
  return editable ? null : 'New table needs a document with a local model'
}

/** The Home table choices of a measure in `current`: every table that can hold measures, by name. */
export function homeTableOptions(tables: Pick<TableDto, 'name' | 'kind'>[], current: string): Option[] {
  return withCurrent(
    tables.filter((t) => canHoldMeasures(t)).map((t) => ({ value: t.name, label: t.name })),
    current,
  )
}

// -------------------------------------------------------------------------------------------------
// Date tables (Mark as date table, Date table settings)
// -------------------------------------------------------------------------------------------------

/** The table is marked as a date table (Desktop writes `dataCategory: Time`). */
export function isDateTable(table: Pick<TableDto, 'dataCategory'>): boolean {
  return table.dataCategory?.toLowerCase() === 'time'
}

/** The columns the date column dropdown offers: the table's date/time columns, in table order. */
export function dateColumnOptions(table: Pick<TableDto, 'columns'>): string[] {
  return table.columns.filter((c) => c.kind !== 'rowNumber' && c.dataType === 'dateTime').map((c) => c.name)
}

/** The date column of a marked table (its key date/time column), or `null`. */
export function markedDateColumn(table: Pick<TableDto, 'dataCategory' | 'columns'>): string | null {
  if (!isDateTable(table)) return null
  return table.columns.find((c) => c.isKey && c.kind !== 'rowNumber' && c.dataType === 'dateTime')?.name ?? null
}

type DateTableTarget = Pick<TableDto, 'name' | 'kind' | 'dataCategory' | 'columns'>

/**
 * Why the Mark as date table dialog cannot open for `table`, or `null` when it can. A marked table
 * can always be unmarked; marking needs a date/time column the session can validate.
 */
export function dateTableBlocker(table: DateTableTarget | null, editable: boolean): string | null {
  if (!editable) return 'Mark as date table needs a document with a local model'
  if (!table) return 'Select a table in the Data pane first'
  if (isDateTable(table)) return null
  if (table.kind === 'calculationGroup') return `'${table.name}' is a calculation group: it cannot be a date table`
  if (table.kind === 'remote') return `'${table.name}' is not available offline: its dates cannot be validated`
  if (dateColumnOptions(table).length === 0) return `'${table.name}' has no date column: a date table needs a column of type Date or Date/time`
  return null
}

/** The Mark as date table dialog's fields. */
export interface DateTableDraft {
  mark: boolean
  /** The chosen date column (`''`: none yet). */
  column: string
}

/** The dialog starts on: marked, with the current date column (else the first date column). */
export function dateTableDraft(table: Pick<TableDto, 'dataCategory' | 'columns'>): DateTableDraft {
  return { mark: true, column: markedDateColumn(table) ?? dateColumnOptions(table)[0] ?? '' }
}

/** What OK applies: `dateColumn` `null` unmarks; the label names the undo step. */
export interface DateTableChange {
  dateColumn: string | null
  label: string
}

/**
 * The change the dialog's OK applies: a problem to show, or `null` when the draft keeps the
 * table's current marking (OK only closes).
 */
export function dateTableChange(table: Pick<TableDto, 'name' | 'dataCategory' | 'columns'>, draft: DateTableDraft): DateTableChange | string | null {
  if (!draft.mark) return isDateTable(table) ? { dateColumn: null, label: `Unmark '${table.name}' as a date table` } : null
  if (!draft.column) return 'Choose a date column'
  if (isDateTable(table) && markedDateColumn(table) === draft.column) return null
  return { dateColumn: draft.column, label: `Mark '${table.name}' as a date table (${draft.column})` }
}

/** The line under "Validated successfully": how many dates, from when to when. */
export function dateTableSummary(validation: Pick<DateTableValidationOut, 'valid' | 'rows' | 'first' | 'last'>): string | null {
  if (!validation.valid) return null
  if (validation.rows === 0 || !validation.first || !validation.last) return 'The table has no rows yet.'
  const rows = `${validation.rows} ${validation.rows === 1 ? 'date' : 'dates'}`
  return validation.first === validation.last ? `${rows} on ${validation.first}.` : `${rows} from ${validation.first} to ${validation.last}.`
}

/** An entry of the date table menu (a `MenuItem` of shell.ts). */
export interface DateTableMenuItem {
  label: string
  icon: 'markDateTable' | 'settings'
  checked?: boolean
  enabled: boolean
  title: string
  onclick: () => void
}

/**
 * Table tools → Calendars → Mark as date table and the Data pane's table menu: "Mark as date
 * table" (checked when marked) and "Date table settings" (marked tables), both opening the dialog.
 */
export function dateTableMenu<T extends DateTableTarget>(table: T, editable: boolean, open: (table: T) => void): DateTableMenuItem[] {
  const blocker = dateTableBlocker(table, editable)
  const marked = isDateTable(table)
  return [
    {
      label: 'Mark as date table',
      icon: 'markDateTable',
      checked: marked,
      enabled: blocker === null,
      title: blocker ?? (marked ? `'${table.name}' is the date table: change its date column or unmark it` : `Use a date column of '${table.name}' to mark it as a date table`),
      onclick: () => open(table),
    },
    {
      label: 'Date table settings',
      icon: 'settings',
      enabled: blocker === null && marked,
      title: blocker ?? (marked ? `Change the date column of '${table.name}'` : `'${table.name}' is not marked as a date table`),
      onclick: () => open(table),
    },
  ]
}

// -------------------------------------------------------------------------------------------------
// Relationships
// -------------------------------------------------------------------------------------------------

/** The cardinalities the relationship editor offers. */
export type DraftCardinality = Exclude<RelationshipCardinality, 'unknown'>

/** The relationship editor's fields (Create relationship / Edit relationship). */
export interface RelationshipDraft {
  fromTable: string
  fromColumn: string
  toTable: string
  toColumn: string
  cardinality: DraftCardinality
  crossFilter: 'single' | 'both'
  active: boolean
}

export const CARDINALITY_OPTIONS: { value: DraftCardinality; label: string }[] = [
  { value: 'manyToOne', label: 'Many to one (*:1)' },
  { value: 'oneToOne', label: 'One to one (1:1)' },
  { value: 'oneToMany', label: 'One to many (1:*)' },
  { value: 'manyToMany', label: 'Many to many (*:*)' },
]

export const CROSS_FILTER_OPTIONS: { value: RelationshipDraft['crossFilter']; label: string }[] = [
  { value: 'single', label: 'Single' },
  { value: 'both', label: 'Both' },
]

/** An empty Create relationship form: many to one, single direction, active. */
export function newDraft(): RelationshipDraft {
  return { fromTable: '', fromColumn: '', toTable: '', toColumn: '', cardinality: 'manyToOne', crossFilter: 'single', active: true }
}

/** The Edit relationship form of an existing relationship. */
export function draftOf(r: RelationshipDto): RelationshipDraft {
  return {
    fromTable: r.fromTable,
    fromColumn: r.fromColumn,
    toTable: r.toTable,
    toColumn: r.toColumn,
    cardinality: r.cardinality === 'unknown' ? 'manyToOne' : r.cardinality,
    crossFilter: r.crossFilter === 'both' ? 'both' : 'single',
    active: r.active,
  }
}

/** A relationship's columns as Desktop's list shows them: `Orders[Order Date] → Date[Date]`. */
export function relationshipLabel(r: Pick<RelationshipDto, 'fromTable' | 'fromColumn' | 'toTable' | 'toColumn'>): string {
  return `${r.fromTable}[${r.fromColumn}] → ${r.toTable}[${r.toColumn}]`
}

/** The columns a relationship can join: every column except the internal row number. */
export function joinableColumns(tables: Pick<TableDto, 'name' | 'columns'>[], table: string): string[] {
  return tables.find((t) => t.name === table)?.columns.filter((c) => c.kind !== 'rowNumber').map((c) => c.name) ?? []
}

/** What the form misses before it can be checked, or `null`. */
export function draftProblem(draft: RelationshipDraft): string | null {
  if (!draft.fromTable || !draft.fromColumn) return 'Select the first table and column.'
  if (!draft.toTable || !draft.toColumn) return 'Select the second table and column.'
  return null
}

function ends(cardinality: DraftCardinality): { fromCardinality: 'one' | 'many'; toCardinality: 'one' | 'many' } {
  return {
    fromCardinality: cardinality === 'oneToOne' || cardinality === 'oneToMany' ? 'one' : 'many',
    toCardinality: cardinality === 'manyToOne' || cardinality === 'oneToOne' ? 'one' : 'many',
  }
}

const crossFiltering = (c: RelationshipDraft['crossFilter']): 'oneDirection' | 'bothDirections' => (c === 'both' ? 'bothDirections' : 'oneDirection')

/** A relationship change as `model.relationship.validate` checks it and `doc.applyEdits` applies it. */
export interface RelationshipChange {
  check: RelationshipEditParam
  edit: EditOperation
  /** The undo step's label. */
  label: string
}

/** Create relationship: the new relationship between the form's columns. */
export function createChange(draft: RelationshipDraft): RelationshipChange {
  const from = { table: draft.fromTable, column: draft.fromColumn }
  const to = { table: draft.toTable, column: draft.toColumn }
  const fields = { from, to, ...ends(draft.cardinality), crossFilteringBehavior: crossFiltering(draft.crossFilter), isActive: draft.active }
  return {
    check: { type: 'create', ...fields },
    edit: { type: 'createRelationship', ...fields },
    label: `Create relationship ${relationshipLabel(draft)}`,
  }
}

/**
 * Edit relationship: the changed cardinality, cross-filter direction and state, or `null` when
 * nothing changed. Turning off both directions also resets the security filter, as Desktop's
 * dialog does.
 */
export function updateChange(r: RelationshipDto, draft: RelationshipDraft): RelationshipChange | null {
  const before = draftOf(r)
  const fields: { fromCardinality?: 'one' | 'many'; toCardinality?: 'one' | 'many'; crossFilteringBehavior?: 'oneDirection' | 'bothDirections'; securityFilteringBehavior?: 'oneDirection'; isActive?: boolean } = {}
  if (draft.cardinality !== before.cardinality || r.cardinality === 'unknown') Object.assign(fields, ends(draft.cardinality))
  if (draft.crossFilter !== before.crossFilter) {
    fields.crossFilteringBehavior = crossFiltering(draft.crossFilter)
    if (draft.crossFilter === 'single') fields.securityFilteringBehavior = 'oneDirection'
  }
  if (draft.active !== r.active) fields.isActive = draft.active
  if (Object.keys(fields).length === 0) return null
  return {
    check: { type: 'update', relationshipId: r.id, ...fields },
    edit: { type: 'updateRelationship', relationshipId: r.id, ...fields },
    label: `Edit relationship ${relationshipLabel(r)}`,
  }
}

/** Delete: the relationship. */
export function deleteChange(r: RelationshipDto): RelationshipChange {
  return {
    check: { type: 'delete', relationshipId: r.id },
    edit: { type: 'deleteRelationship', relationshipId: r.id },
    label: `Delete relationship ${relationshipLabel(r)}`,
  }
}

/** `model.relationship.validate`'s answer as the editor shows it. */
export interface Validation {
  errors: string[]
  warnings: string[]
}

/** The editor's next step after a check: show the errors, ask about the warnings, or apply. */
export function nextStep(validation: Validation, warningsSeen: boolean): 'blocked' | 'confirm' | 'apply' {
  if (validation.errors.length > 0) return 'blocked'
  if (validation.warnings.length > 0 && !warningsSeen) return 'confirm'
  return 'apply'
}

/** How a Create / Edit / Delete relationship submit ended. */
export type ChangeOutcome =
  | { kind: 'failed'; error: string; validation: Validation | null }
  | { kind: 'blocked'; validation: Validation }
  | { kind: 'confirm'; validation: Validation; confirmed: string }
  | { kind: 'applied'; validation: Validation }

/** The key of a change for "these warnings were shown": the same change applied again goes ahead. */
export function changeKey(change: RelationshipChange): string {
  return JSON.stringify(change.check)
}

/**
 * Submits a relationship change as the Manage relationships dialog does: `validate` first; errors
 * stop it, warnings are shown once (`confirm`) and the next submit of the same change (`confirmed`
 * is its key) applies it with `apply`, one undo step.
 */
export async function submitChange(
  change: RelationshipChange,
  confirmed: string | null,
  validate: (check: RelationshipEditParam) => Promise<Validation | string>,
  apply: (edit: EditOperation, label: string) => Promise<string | null>,
): Promise<ChangeOutcome> {
  const key = changeKey(change)
  const validation = await validate(change.check)
  if (typeof validation === 'string') return { kind: 'failed', error: validation, validation: null }
  const step = nextStep(validation, confirmed === key)
  if (step === 'blocked') return { kind: 'blocked', validation }
  if (step === 'confirm') return { kind: 'confirm', validation, confirmed: key }
  const error = await apply(change.edit, change.label)
  return error ? { kind: 'failed', error, validation } : { kind: 'applied', validation }
}
