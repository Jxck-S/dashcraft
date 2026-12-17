// Tests of the Table view's pure helpers (src/lib/tableview.ts): the column header menu, the
// edits of Unhide all, Sort by column and Column tools, the Delete question, the status bar text
// with and without a filter, and the Copy text. Run by `npm run check`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { dataTypeBlocker } from '../src/lib/modeling.ts'
import {
  columnToolsEdit,
  deleteColumnText,
  filterMentions,
  headerMenu,
  sortByChoices,
  tableStatusText,
  toTsv,
  unhideAllEdits,
  type HeaderMenuContext,
  type HeaderMenuEntry,
  type MenuColumn,
} from '../src/lib/tableview.ts'

const col = (id: number, name: string, extra: Record<string, unknown> = {}) => ({ id, name, kind: 'data', hidden: false, sortByColumn: null, ...extra }) as never
const DATE = {
  name: 'Date',
  kind: 'regular',
  columns: [col(1, 'Date'), col(2, 'Month', { sortByColumn: 'Month Number' }), col(3, 'Month Number', { hidden: true }), col(4, 'RowNumber-1', { kind: 'rowNumber', hidden: true })],
} as never

const MONTH: MenuColumn = { name: 'Month', id: 2, kind: 'data', dataType: 'string', hidden: false }

const ctx = (over: Partial<HeaderMenuContext> = {}): HeaderMenuContext => ({
  table: DATE,
  sort: null,
  filter: '',
  loaded: true,
  canEdit: true,
  canRefresh: true,
  refreshing: false,
  newColumnBlocker: null,
  newMeasureBlocker: null,
  ...over,
})

const item = (entries: HeaderMenuEntry[], action: string) => {
  const found = entries.find((e) => !e.separator && e.action === action)
  assert.ok(found && !found.separator, `no ${action} item`)
  return found
}

test("the header menu follows Desktop's order, then DashCraft's extras", () => {
  const labels = headerMenu(MONTH, ctx()).map((e) => (e.separator ? '—' : e.label))
  assert.deepEqual(labels, [
    'Sort ascending',
    'Sort descending',
    'Clear sort',
    '—',
    'Clear filter',
    'Clear all filters',
    '—',
    'Copy',
    'Copy table',
    '—',
    'New measure',
    'New column',
    'Refresh data',
    '—',
    'Rename',
    'Delete',
    'Hide in report view',
    'Unhide all',
    'Sort by column',
    '—',
    'Column statistics',
    'Filter on this column…',
    'Parse people field…',
  ])
})

test('sort and filter items follow the grid state', () => {
  const plain = headerMenu(MONTH, ctx())
  assert.equal(item(plain, 'clearSort').enabled, false)
  assert.equal(item(plain, 'clearFilter').enabled, false)
  assert.equal(item(plain, 'clearAllFilters').enabled, false)
  const sorted = headerMenu(MONTH, ctx({ sort: { column: 'Month', ascending: false }, filter: `"Month" = 'May'` }))
  assert.equal(item(sorted, 'clearSort').enabled, true)
  assert.equal(item(sorted, 'sortDesc').checked, true)
  assert.equal(item(sorted, 'sortAsc').checked, false)
  assert.equal(item(sorted, 'clearFilter').enabled, true)
  assert.equal(item(sorted, 'clearAllFilters').enabled, true)
  const other = headerMenu(MONTH, ctx({ filter: `"Date" > '2025-01-01'` }))
  assert.equal(item(other, 'clearFilter').enabled, false)
  assert.equal(item(other, 'clearAllFilters').enabled, true)
})

test('the filter names a column quoted or as a plain word', () => {
  assert.ok(filterMentions(`"Month" = 'May'`, 'Month'))
  assert.ok(filterMentions(`lower(month) = 'may'`, 'Month'))
  assert.ok(filterMentions(`"Unit ""Price""" > 1`, 'Unit "Price"'))
  assert.ok(!filterMentions(`"Month Number" = 5`, 'Month'))
  assert.ok(!filterMentions(`Months = 5`, 'Month'))
})

test('edits are disabled with the reason on a read-only model and for derived columns', () => {
  const readOnly = headerMenu(MONTH, ctx({ canEdit: false }))
  for (const action of ['rename', 'delete', 'hide', 'unhideAll', 'sortBy']) {
    const it = item(readOnly, action)
    assert.equal(it.enabled, false, action)
    assert.match(it.title ?? '', /cannot be edited/)
  }
  const derived = headerMenu({ name: 'Owner (parsed)', id: null, kind: 'derived', dataType: 'string', hidden: false }, ctx())
  assert.equal(item(derived, 'rename').enabled, false)
  assert.match(item(derived, 'rename').title ?? '', /session/)
  assert.equal(item(derived, 'unhideAll').enabled, true)
  assert.ok(derived.some((e) => !e.separator && e.action === 'removeDerived'))
  assert.ok(!derived.some((e) => !e.separator && e.action === 'parsePeople'))
})

test('Copy needs loaded rows; Refresh data and New column/measure carry their blockers', () => {
  const entries = headerMenu(MONTH, ctx({ loaded: false, refreshing: true, newColumnBlocker: 'Remote table', newMeasureBlocker: null }))
  assert.equal(item(entries, 'copy').enabled, false)
  assert.equal(item(entries, 'copyTable').enabled, false)
  assert.equal(item(entries, 'refresh').enabled, false)
  assert.equal(item(entries, 'refresh').title, 'A refresh is running')
  assert.equal(item(entries, 'newColumn').enabled, false)
  assert.equal(item(entries, 'newColumn').title, 'Remote table')
  assert.equal(item(entries, 'newMeasure').enabled, true)
})

test('a hidden column offers Unhide; Unhide all unhides every hidden column but the row number', () => {
  const hidden = headerMenu({ ...MONTH, name: 'Month Number', id: 3, hidden: true }, ctx())
  assert.equal(item(hidden, 'hide').label, 'Unhide')
  assert.deepEqual(unhideAllEdits(DATE), [{ type: 'updateColumn', columnId: 3, isHidden: false }])
  const none = { ...(DATE as object), columns: [col(1, 'Date')] } as never
  assert.equal(item(headerMenu(MONTH, ctx({ table: none })), 'unhideAll').enabled, false)
})

test('sort by column lists the other columns with the current one checked', () => {
  const choices = sortByChoices(DATE, { id: 2 })
  assert.deepEqual(
    choices.map((c) => [c.value, c.checked]),
    [
      ['', false],
      ['Date', false],
      ['Month Number', true],
    ],
  )
  assert.equal(item(headerMenu(MONTH, ctx()), 'sortBy').title, 'Sorted by Month Number')
})

test('Column tools fields become one updateColumn edit with an undo label', () => {
  const month = { id: 2, name: 'Month' }
  assert.deepEqual(columnToolsEdit(month, 'formatString', '0.00'), {
    edit: { type: 'updateColumn', columnId: 2, formatString: '0.00' },
    label: "Change the format string of column 'Month'",
  })
  assert.deepEqual(columnToolsEdit(month, 'formatString', '').edit, { type: 'updateColumn', columnId: 2, formatString: null })
  assert.deepEqual(columnToolsEdit(month, 'sortByColumn', 'Month Number'), {
    edit: { type: 'updateColumn', columnId: 2, sortByColumn: 'Month Number' },
    label: "Change the sort by column of column 'Month'",
  })
  assert.equal(columnToolsEdit(month, 'dataType', 'int64').label, "Change the data type of column 'Month'")
})

test('data and calculated columns can change type; calculated-table columns cannot', () => {
  assert.equal(dataTypeBlocker({ kind: 'data' }), null)
  assert.equal(dataTypeBlocker({ kind: 'calculated' }), null)
  assert.match(dataTypeBlocker({ kind: 'calculatedTableColumn' }) ?? '', /calculated table's expression/)
  assert.ok(dataTypeBlocker({ kind: 'rowNumber' }))
  assert.ok(dataTypeBlocker({ kind: 'derived' }))
})

test('the Delete question lists what breaks, capped', () => {
  const deps = Array.from({ length: 3 }, (_, i) => ({ location: `measure 'Orders'[M${i}]`, property: 'expression' }))
  assert.deepEqual(deleteColumnText('Orders', 'Margin', deps, ['Ambiguous name'], 2), [
    "Delete the column 'Margin' from 'Orders'? You can undo it.",
    'These 3 refer to it and will break:',
    "• measure 'Orders'[M0] (expression)",
    "• measure 'Orders'[M1] (expression)",
    '… and 1 more',
    'Note: Ambiguous name',
  ])
  assert.deepEqual(deleteColumnText('Orders', 'Margin', []), ["Delete the column 'Margin' from 'Orders'? You can undo it.", 'Nothing in the model or the reports refers to it.'])
})

test('the status bar shows the filtered rows out of the table rows', () => {
  assert.equal(tableStatusText({ table: 'Orders', rows: 5000, tableRows: 5000, filtered: false, column: null, distinct: null }), 'Table: Orders (5,000 rows)')
  assert.equal(
    tableStatusText({ table: 'Orders', rows: 1234, tableRows: 5000, filtered: true, column: 'Region', distinct: 3 }),
    'Table: Orders (1,234 of 5,000 rows)   Column: Region (3 distinct values)',
  )
  assert.equal(tableStatusText({ table: 'Orders', rows: 1, tableRows: null, filtered: true, column: 'Region', distinct: 1 }), 'Table: Orders (1 matching row)   Column: Region (1 distinct value)')
  assert.equal(tableStatusText({ table: 'Orders', rows: 1, tableRows: 1, filtered: false, column: 'Region', distinct: null }), 'Table: Orders (1 row)   Column: Region')
})

test('Copy text is tab-separated with Excel quoting', () => {
  assert.equal(toTsv(['Name', 'Note'], [['A', 'x\ty'], ['B "b"', 'line\nbreak']]), 'Name\tNote\nA\t"x\ty"\n"B ""b"""\t"line\nbreak"')
  assert.equal(toTsv(['Only'], []), 'Only')
})
