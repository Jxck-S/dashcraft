// Pure helpers of the Table view (M10.10): the column header menu, the edits its commands make,
// the status bar text and the Copy / Copy table text. No backend calls, so they are unit-tested
// with `node --test`.

import type { ColumnDto, TableDto } from './bindings.ts'
import { COLUMN_FIELD_NAMES, columnPatch, sortByOptions, type ColumnField, type Option } from './modeling.ts'
import type { DependentOut, EditOperation } from './ops.gen.ts'

/** The grid column a header menu is for (`GridColumn` of the backend; `derived` = session only). */
export interface MenuColumn {
  name: string
  id: number | null
  kind: 'data' | 'calculated' | 'calculatedTableColumn' | 'rowNumber' | 'derived' | 'other'
  dataType: string
  hidden: boolean
}

export type HeaderAction =
  | 'sortAsc'
  | 'sortDesc'
  | 'clearSort'
  | 'clearFilter'
  | 'clearAllFilters'
  | 'copy'
  | 'copyTable'
  | 'newMeasure'
  | 'newColumn'
  | 'refresh'
  | 'rename'
  | 'delete'
  | 'hide'
  | 'unhideAll'
  | 'sortBy'
  | 'stats'
  | 'filterOn'
  | 'parsePeople'
  | 'removeDerived'

/** The icons of the header menu (names of `icons.ts`, which `node --test` cannot load). */
export type MenuIcon = 'sortAsc' | 'sortDesc' | 'close' | 'filter' | 'copy' | 'newMeasure' | 'newColumn' | 'refresh' | 'tag' | 'hidden' | 'eye' | 'sortByColumn' | 'stats' | 'people'

export type HeaderMenuEntry =
  | { separator: true }
  | { separator?: false; action: HeaderAction; label: string; icon: MenuIcon; enabled: boolean; title?: string; checked?: boolean; submenu?: boolean }

export interface HeaderMenuContext {
  table: Pick<TableDto, 'name' | 'kind' | 'columns'>
  sort: { column: string; ascending: boolean } | null
  /** The applied SQL filter (`''` = none). */
  filter: string
  /** The table's rows are loaded (Copy needs them). */
  loaded: boolean
  /** The document has a local model that can be edited. */
  canEdit: boolean
  canRefresh: boolean
  refreshing: boolean
  /** Why New column / New measure cannot run (`null` = they can). */
  newColumnBlocker: string | null
  newMeasureBlocker: string | null
}

const READ_ONLY = 'This document cannot be edited: it has no local model.'

/** Whether the SQL filter names `column` (quoted, `"Region"`, or as a plain word, `Region`). */
export function filterMentions(filter: string, column: string): boolean {
  const text = filter.toLowerCase()
  const name = column.toLowerCase()
  if (text.includes(`"${name.replaceAll('"', '""')}"`)) return true
  if (!/^[a-z_][a-z0-9_]*$/.test(name)) return false
  return new RegExp(`(^|[^a-z0-9_"])${name}($|[^a-z0-9_"])`).test(text)
}

/**
 * The column header menu of the Table view, in Power BI Desktop's order (sort, filters, copy,
 * new measure / column, refresh, rename, delete, visibility, sort by column), then DashCraft's
 * extras (statistics, the SQL filter, Parse people field, derived columns). Commands that cannot
 * run stay listed, disabled, with the reason as their title.
 */
export function headerMenu(column: MenuColumn, ctx: HeaderMenuContext): HeaderMenuEntry[] {
  const model = column.kind !== 'derived' && column.kind !== 'other' && column.id != null
  const sorted = ctx.sort?.column === column.name
  const filtered = ctx.filter !== ''
  const mentioned = filtered && filterMentions(ctx.filter, column.name)
  const editBlocker = !model ? 'A derived column lives only in this session: it is not part of the model' : !ctx.canEdit ? READ_ONLY : null
  const remote = ctx.table.kind === 'remote'
  const refreshBlocker = remote ? 'A remote table has no data to refresh offline' : ctx.refreshing ? 'A refresh is running' : !ctx.canRefresh ? 'Nothing to refresh: the document has no local model' : null
  const copyBlocker = ctx.loaded ? null : 'No data loaded: use Refresh first'
  const hidden = ctx.table.columns.filter((c) => c.hidden && c.kind !== 'rowNumber')
  const sortBy = model ? (ctx.table.columns.find((c) => c.id === column.id)?.sortByColumn ?? null) : null
  const entry = (action: HeaderAction, label: string, icon: MenuIcon, blocker: string | null, extra: { title?: string; checked?: boolean; submenu?: boolean } = {}): HeaderMenuEntry => ({
    action,
    label,
    icon,
    enabled: blocker === null,
    ...extra,
    title: blocker ?? extra.title,
  })
  const entries: HeaderMenuEntry[] = [
    entry('sortAsc', 'Sort ascending', 'sortAsc', null, { checked: sorted && ctx.sort?.ascending === true }),
    entry('sortDesc', 'Sort descending', 'sortDesc', null, { checked: sorted && ctx.sort?.ascending === false }),
    entry('clearSort', 'Clear sort', 'close', sorted ? null : 'The rows are not sorted by this column'),
    { separator: true },
    entry('clearFilter', 'Clear filter', 'filter', mentioned ? null : 'The filter does not name this column', { title: 'Clear the SQL filter (it names this column)' }),
    entry('clearAllFilters', 'Clear all filters', 'filter', filtered ? null : 'The rows are not filtered', { title: 'Clear the SQL filter' }),
    { separator: true },
    entry('copy', 'Copy', 'copy', copyBlocker, { title: "Copy this column's values (the rows shown, as sorted and filtered) as text" }),
    entry('copyTable', 'Copy table', 'copy', copyBlocker, { title: 'Copy every column of the rows shown as tab-separated text' }),
    { separator: true },
    entry('newMeasure', 'New measure', 'newMeasure', ctx.newMeasureBlocker),
    entry('newColumn', 'New column', 'newColumn', ctx.newColumnBlocker),
    entry('refresh', 'Refresh data', 'refresh', refreshBlocker, { title: `Refresh '${ctx.table.name}' and what depends on it (offline)` }),
    { separator: true },
    entry('rename', 'Rename', 'tag', editBlocker, { title: 'Rename the column; DAX and report fields that use it follow' }),
    entry('delete', 'Delete', 'close', editBlocker, { title: 'Delete the column (asks first, listing what uses it)' }),
    entry('hide', column.hidden ? 'Unhide' : 'Hide in report view', column.hidden ? 'eye' : 'hidden', editBlocker, {
      title: column.hidden ? 'Show the column in the report view' : 'Hide the column in the report view (it stays in the model)',
    }),
    entry('unhideAll', 'Unhide all', 'eye', !ctx.canEdit ? READ_ONLY : hidden.length === 0 ? 'No column of this table is hidden' : null, {
      title: `Show every hidden column of '${ctx.table.name}'`,
    }),
    entry('sortBy', 'Sort by column', 'sortByColumn', editBlocker, { submenu: true, title: sortBy ? `Sorted by ${sortBy}` : 'Sort this column by the values of another column' }),
    { separator: true },
    entry('stats', 'Column statistics', 'stats', null),
    entry('filterOn', 'Filter on this column…', 'filter', null),
  ]
  if (column.dataType === 'string' && column.kind !== 'derived') entries.push(entry('parsePeople', 'Parse people field…', 'people', null))
  if (column.kind === 'derived') entries.push(entry('removeDerived', 'Remove derived column', 'close', null))
  return entries
}

/** Sort by column's choices for `column`, the current one checked. */
export function sortByChoices(table: Pick<TableDto, 'columns'>, column: Pick<ColumnDto, 'id'>): (Option & { checked: boolean })[] {
  const current = table.columns.find((c) => c.id === column.id)?.sortByColumn ?? ''
  return sortByOptions(table, column).map((o) => ({ ...o, checked: o.value === current }))
}

/** Unhide all: one edit per hidden column of the table (one undo step). */
export function unhideAllEdits(table: Pick<TableDto, 'columns'>): EditOperation[] {
  return table.columns.filter((c) => c.hidden && c.kind !== 'rowNumber').map((c) => columnPatch(c.id, 'isHidden', 'false'))
}

/** The fields Column tools edits: those of the Properties pane plus the format string. */
export type ColumnToolsField = ColumnField | 'formatString'

/** The `updateColumn` edit and its undo label for a Column tools field. */
export function columnToolsEdit(column: Pick<ColumnDto, 'id' | 'name'>, field: ColumnToolsField, value: string): { edit: EditOperation; label: string } {
  if (field === 'formatString') {
    return { edit: { type: 'updateColumn', columnId: column.id, formatString: value === '' ? null : value }, label: `Change the format string of column '${column.name}'` }
  }
  return { edit: columnPatch(column.id, field, value), label: `Change the ${COLUMN_FIELD_NAMES[field]} of column '${column.name}'` }
}

/** The text of the Delete column question: what refers to the column and breaks. */
export function deleteColumnText(table: string, column: string, dependents: DependentOut[], warnings: string[] = [], limit = 8): string[] {
  const lines = [`Delete the column '${column}' from '${table}'? You can undo it.`]
  if (dependents.length > 0) {
    lines.push(`${dependents.length === 1 ? 'This refers to it and will break' : `These ${dependents.length} refer to it and will break`}:`)
    for (const d of dependents.slice(0, limit)) lines.push(`• ${d.location} (${d.property})`)
    if (dependents.length > limit) lines.push(`… and ${dependents.length - limit} more`)
  } else lines.push('Nothing in the model or the reports refers to it.')
  for (const w of warnings) lines.push(`Note: ${w}`)
  return lines
}

const count = (n: number, one: string, many: string) => `${n.toLocaleString('en-US')} ${n === 1 ? one : many}`

export interface TableStatusInfo {
  table: string
  /** The rows the grid shows (after the filter). */
  rows: number
  /** The table's rows without the filter (`null` = unknown). */
  tableRows: number | null
  filtered: boolean
  column: string | null
  /** Distinct values of `column` in the rows shown (`null` = not computed yet). */
  distinct: number | null
}

/**
 * The status bar of the Table view, as in Desktop (`Table: Orders (5,000 rows)   Column: Region
 * (4 distinct values)`); with a filter the counts are those of the filtered rows,
 * `Table: Orders (1,234 of 5,000 rows)`.
 */
export function tableStatusText(info: TableStatusInfo): string {
  const rows = info.filtered
    ? info.tableRows != null
      ? `${info.rows.toLocaleString('en-US')} of ${count(info.tableRows, 'row', 'rows')}`
      : count(info.rows, 'matching row', 'matching rows')
    : count(info.rows, 'row', 'rows')
  const column = info.column ? `   Column: ${info.column}${info.distinct != null ? ` (${count(info.distinct, 'distinct value', 'distinct values')})` : ''}` : ''
  return `Table: ${info.table} (${rows})${column}`
}

/** A cell as Excel reads tab-separated text: quoted when it holds a tab, a line break or a quote. */
function tsvCell(text: string): string {
  return /[\t\r\n"]/.test(text) ? `"${text.replaceAll('"', '""')}"` : text
}

/** Copy / Copy table: a header line, then one line per row, tab-separated. */
export function toTsv(headers: string[], rows: string[][]): string {
  return [headers, ...rows].map((r) => r.map(tsvCell).join('\t')).join('\n')
}
