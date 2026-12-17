// Tests of the modeling editors' pure helpers (src/lib/modeling.ts): the Properties pane's column
// fields (sort by column, summarize by, data category, key), the names and checks of a new
// calculated column, measure and table, a measure's home table choices, the Mark as date table
// dialog and menu, and the Manage relationships dialog's create, edit and delete flows. Run by
// `npm run check`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { RelationshipDto } from '../src/lib/bindings.ts'
import {
  DATA_CATEGORIES,
  DATA_TYPES,
  FORMAT_PRESETS,
  SUMMARIZE_BY,
  columnPatch,
  conversionWarnings,
  createChange,
  dataCategoryValue,
  dateColumnOptions,
  dateTableBlocker,
  dateTableChange,
  dateTableDraft,
  dateTableMenu,
  dateTableSummary,
  deleteChange,
  draftOf,
  draftProblem,
  formatPresetOptions,
  homeTableOptions,
  isDateTable,
  joinableColumns,
  markedDateColumn,
  newColumnBlocker,
  newColumnError,
  newColumnName,
  newDraft,
  newMeasureBlocker,
  newMeasureName,
  newMeasureTable,
  newTableBlocker,
  newTableName,
  nextStep,
  sortByOptions,
  submitChange,
  summarizeByValue,
  updateChange,
  withCurrent,
  type Validation,
} from '../src/lib/modeling.ts'

const column = (id: number, name: string, kind = 'data') => ({ id, name, kind }) as never
const DATE = { name: 'Date', columns: [column(1, 'Date'), column(2, 'Month'), column(3, 'Month Number'), column(4, 'RowNumber-1', 'rowNumber')] }

const SHIP_DATE: RelationshipDto = {
  id: 40,
  name: 'ship',
  fromTable: 'Orders',
  fromColumn: 'Ship Date',
  toTable: 'Date',
  toColumn: 'Date',
  cardinality: 'manyToOne',
  crossFilter: 'single',
  active: false,
}

test('sort by column lists the other columns of the table and None', () => {
  const options = sortByOptions(DATE, { id: 2 })
  assert.deepEqual(
    options.map((o) => o.value),
    ['', 'Date', 'Month Number'],
  )
})

test('each column field becomes one updateColumn edit; empty clears it', () => {
  assert.deepEqual(columnPatch(2, 'dataType', 'double'), { type: 'updateColumn', columnId: 2, dataType: 'double' })
  assert.deepEqual(columnPatch(2, 'isHidden', 'true'), { type: 'updateColumn', columnId: 2, isHidden: true })
  assert.deepEqual(columnPatch(2, 'isHidden', 'false'), { type: 'updateColumn', columnId: 2, isHidden: false })
  assert.deepEqual(columnPatch(2, 'sortByColumn', 'Month Number'), { type: 'updateColumn', columnId: 2, sortByColumn: 'Month Number' })
  assert.deepEqual(columnPatch(2, 'sortByColumn', ''), { type: 'updateColumn', columnId: 2, sortByColumn: null })
  assert.deepEqual(columnPatch(2, 'summarizeBy', 'distinctCount'), { type: 'updateColumn', columnId: 2, summarizeBy: 'distinctCount' })
  assert.deepEqual(columnPatch(2, 'summarizeBy', ''), { type: 'updateColumn', columnId: 2, summarizeBy: null })
  assert.deepEqual(columnPatch(2, 'dataCategory', 'stateOrProvince'), { type: 'updateColumn', columnId: 2, dataCategory: 'stateOrProvince' })
  assert.deepEqual(columnPatch(2, 'dataCategory', ''), { type: 'updateColumn', columnId: 2, dataCategory: null })
  assert.deepEqual(columnPatch(2, 'isKey', 'true'), { type: 'updateColumn', columnId: 2, isKey: true })
  assert.deepEqual(columnPatch(2, 'isKey', 'false'), { type: 'updateColumn', columnId: 2, isKey: false })
})

test('type and format selections preserve unknown and custom values', () => {
  assert.deepEqual(withCurrent(DATA_TYPES, 'variant').at(-1), { value: 'variant', label: 'variant' })
  assert.equal(formatPresetOptions(null), FORMAT_PRESETS)
  assert.equal(formatPresetOptions('0.00%'), FORMAT_PRESETS)
  assert.deepEqual(formatPresetOptions('custom format').at(-1), { value: 'custom format', label: 'Custom' })
})

test('type conversion reports failed recalculations, including dependants', () => {
  const outcomes = [
    { objectId: 1, table: 'Orders', column: 'Amount', durationMs: 1, status: { state: 'ok' } },
    { objectId: 2, table: 'Orders', column: 'Converted', durationMs: 1, status: { state: 'error', message: 'Cannot convert' } },
    { objectId: 3, table: 'Totals', durationMs: 1, status: { state: 'error' } },
  ]
  assert.deepEqual(conversionWarnings(outcomes), ['Orders[Converted]: Cannot convert', 'Totals: Recalculation failed; values are unavailable.'])
})

test('model spellings map to the select values, unknown ones stay visible', () => {
  assert.equal(dataCategoryValue('StateOrProvince'), 'stateOrProvince')
  assert.equal(dataCategoryValue('City'), 'city')
  assert.equal(dataCategoryValue(null), '')
  assert.equal(dataCategoryValue('Years'), 'Years')
  assert.deepEqual(withCurrent(DATA_CATEGORIES, 'Years').at(-1), { value: 'Years', label: 'Years' })
  assert.equal(withCurrent(DATA_CATEGORIES, 'city'), DATA_CATEGORIES)
  assert.equal(summarizeByValue('default'), '')
  assert.equal(summarizeByValue(null), '')
  assert.equal(summarizeByValue('sum'), 'sum')
  assert.ok(SUMMARIZE_BY.some((o) => o.value === 'none' && o.label === "Don't summarize"))
})

test('a new column takes the first free "Column" name, skipping columns and measures', () => {
  const named = (...names: string[]) => names.map((name, i) => ({ id: i, name })) as never[]
  assert.equal(newColumnName({ columns: named('Date', 'Amount'), measures: [] }), 'Column')
  assert.equal(newColumnName({ columns: named('column'), measures: named('Column 2') }), 'Column 3')
  assert.equal(newColumnName({ columns: named('Column', 'Column 3'), measures: [] }), 'Column 2')
})

test('new column refuses calculation groups, remote tables and models that cannot be edited', () => {
  const table = (kind: string) => ({ name: 'T', kind }) as never
  assert.equal(newColumnBlocker(table('regular'), true), null)
  assert.equal(newColumnBlocker(table('calculatedTable'), true), null)
  assert.match(newColumnBlocker(table('calculationGroup'), true) ?? '', /calculation group/)
  assert.match(newColumnBlocker(table('remote'), true) ?? '', /not available offline/)
  assert.match(newColumnBlocker(null, true) ?? '', /Select a table/)
  assert.match(newColumnBlocker(table('regular'), false) ?? '', /local model/)
})

test('a new measure takes the first "Measure" name free in the whole model and its home table', () => {
  const named = (...names: string[]) => names.map((name, i) => ({ id: i, name })) as never[]
  const sales = { name: 'Sales', columns: named('Amount'), measures: named('Total') }
  const other = { name: 'Other', columns: named('Measure 2'), measures: named('measure') }
  assert.equal(newMeasureName([sales], sales), 'Measure')
  assert.equal(newMeasureName([sales, other], sales), 'Measure 2')
  assert.equal(newMeasureName([sales, other], other), 'Measure 3')
  assert.equal(newMeasureName([], null), 'Measure')
})

test('a new table takes the first "Table" name no table or query has', () => {
  assert.equal(newTableName([{ name: 'Sales' }]), 'Table')
  assert.equal(newTableName([{ name: 'table' }, { name: 'Table 3' }]), 'Table 2')
  assert.equal(newTableName([{ name: 'Table' }], [{ name: 'Table 2' }]), 'Table 3')
})

test('a new measure goes to the preferred table, else the first visible table that can hold one', () => {
  const t = (name: string, kind: string, hidden = false) => ({ name, kind, hidden }) as never as { name: string; kind: 'regular'; hidden: boolean }
  const tables = [t('Time Calc', 'calculationGroup'), t('Hidden', 'regular', true), t('Sales', 'regular')]
  assert.equal(newMeasureTable(tables, tables[1])?.name, 'Hidden')
  assert.equal(newMeasureTable(tables, null)?.name, 'Sales')
  assert.equal(newMeasureTable(tables.slice(0, 2), null)?.name, 'Hidden')
  assert.equal(newMeasureTable([tables[0]], null), null)
})

test('new measure refuses calculation groups and models that cannot be edited; new table needs an editable model', () => {
  const table = (kind: string) => ({ name: 'T', kind }) as never
  assert.equal(newMeasureBlocker(table('regular'), true), null)
  assert.equal(newMeasureBlocker(table('remote'), true), null)
  assert.match(newMeasureBlocker(table('calculationGroup'), true) ?? '', /calculation group/)
  assert.match(newMeasureBlocker(null, true) ?? '', /no table/)
  assert.match(newMeasureBlocker(table('regular'), false) ?? '', /local model/)
  assert.equal(newTableBlocker(true), null)
  assert.match(newTableBlocker(false) ?? '', /local model/)
})

test('a measure can move to any table but a calculation group', () => {
  const tables = [{ name: 'Sales', kind: 'regular' }, { name: 'Time Calc', kind: 'calculationGroup' }, { name: 'Metrics', kind: 'calculatedTable' }] as never[]
  assert.deepEqual(
    homeTableOptions(tables, 'Sales').map((o) => o.value),
    ['Sales', 'Metrics'],
  )
})

test('a type that cannot be inferred is explained without the dataType parameter', () => {
  const failure = "the data type of 'Orders'[Column] cannot be inferred from its formula or its values: give dataType"
  assert.doesNotMatch(newColumnError(failure), /dataType/)
  assert.match(newColumnError(failure), /refresh the table's data/)
  assert.equal(newColumnError('the expression does not parse: x'), 'the expression does not parse: x')
})

const dateColumn = (name: string, dataType: string, isKey = false, kind = 'data') => ({ name, dataType, isKey, kind }) as never
const calendar = (dataCategory: string | null, kind = 'calculatedTable') =>
  ({
    name: 'Date',
    kind,
    dataCategory,
    columns: [dateColumn('Date', 'dateTime', dataCategory !== null), dateColumn('Year', 'int64'), dateColumn('Month Start', 'dateTime'), dateColumn('RowNumber-1', 'dateTime', true, 'rowNumber')],
  }) as never

test('date tables are tables with the Time data category and a key date column', () => {
  assert.equal(isDateTable(calendar('Time')), true)
  assert.equal(isDateTable(calendar('time')), true)
  assert.equal(isDateTable(calendar(null)), false)
  assert.deepEqual(dateColumnOptions(calendar(null)), ['Date', 'Month Start'])
  assert.equal(markedDateColumn(calendar('Time')), 'Date')
  assert.equal(markedDateColumn(calendar(null)), null)
  assert.deepEqual(dateTableDraft(calendar('Time')), { mark: true, column: 'Date' })
  assert.deepEqual(dateTableDraft(calendar(null)), { mark: true, column: 'Date' })
  const noKey = { name: 'Date', dataCategory: 'Time', columns: [dateColumn('Day', 'dateTime'), dateColumn('Date', 'dateTime')] } as never
  assert.equal(markedDateColumn(noKey), null)
  assert.deepEqual(dateTableDraft(noKey), { mark: true, column: 'Day' })
})

test('mark as date table opens for date tables and tables with a date column only', () => {
  assert.equal(dateTableBlocker(calendar(null), true), null)
  assert.equal(dateTableBlocker(calendar('Time', 'remote'), true), null, 'a marked remote table can still be unmarked')
  assert.match(dateTableBlocker(calendar(null, 'remote'), true) ?? '', /not available offline/)
  assert.match(dateTableBlocker(calendar(null, 'calculationGroup'), true) ?? '', /calculation group/)
  assert.match(dateTableBlocker({ name: 'Year', kind: 'regular', dataCategory: null, columns: [dateColumn('Year', 'int64')] } as never, true) ?? '', /no date column/)
  assert.match(dateTableBlocker(null, true) ?? '', /Select a table/)
  assert.match(dateTableBlocker(calendar('Time'), false) ?? '', /local model/)
})

test('the date table dialog applies a marking, a new date column or the unmarking', () => {
  assert.deepEqual(dateTableChange(calendar(null), { mark: true, column: 'Date' }), { dateColumn: 'Date', label: "Mark 'Date' as a date table (Date)" })
  assert.equal(dateTableChange(calendar(null), { mark: true, column: '' }), 'Choose a date column')
  assert.equal(dateTableChange(calendar(null), { mark: false, column: 'Date' }), null)
  assert.equal(dateTableChange(calendar('Time'), { mark: true, column: 'Date' }), null)
  assert.deepEqual(dateTableChange(calendar('Time'), { mark: true, column: 'Month Start' }), { dateColumn: 'Month Start', label: "Mark 'Date' as a date table (Month Start)" })
  assert.deepEqual(dateTableChange(calendar('Time'), { mark: false, column: 'Date' }), { dateColumn: null, label: "Unmark 'Date' as a date table" })
})

test('a valid date column is summarized by its dates', () => {
  assert.equal(dateTableSummary({ valid: true, rows: 731, first: '2024-01-01', last: '2025-12-31' }), '731 dates from 2024-01-01 to 2025-12-31.')
  assert.equal(dateTableSummary({ valid: true, rows: 1, first: '2024-01-01', last: '2024-01-01' }), '1 date on 2024-01-01.')
  assert.equal(dateTableSummary({ valid: true, rows: 0, first: null, last: null }), 'The table has no rows yet.')
  assert.equal(dateTableSummary({ valid: false, rows: 10, first: '2024-01-01', last: '2024-01-12' }), null)
})

test('the date table menu has Mark as date table and Date table settings', () => {
  const opened: string[] = []
  const unmarked = dateTableMenu(calendar(null), true, (t) => opened.push((t as { name: string }).name))
  assert.deepEqual(
    unmarked.map((m) => [m.label, m.enabled, m.checked]),
    [
      ['Mark as date table', true, false],
      ['Date table settings', false, undefined],
    ],
  )
  const marked = dateTableMenu(calendar('Time'), true, (t) => opened.push((t as { name: string }).name))
  assert.deepEqual(
    marked.map((m) => [m.enabled, m.checked]),
    [
      [true, true],
      [true, undefined],
    ],
  )
  marked[1].onclick?.()
  assert.deepEqual(opened, ['Date'])
  const readOnly = dateTableMenu(calendar('Time'), false, () => {})
  assert.ok(readOnly.every((m) => m.enabled === false && /local model/.test(m.title ?? '')))
})

test('the relationship form needs a column on both sides and lists joinable columns', () => {
  assert.equal(draftProblem(newDraft()), 'Select the first table and column.')
  assert.equal(draftProblem({ ...newDraft(), fromTable: 'Orders', fromColumn: 'Order Date' }), 'Select the second table and column.')
  assert.deepEqual(joinableColumns([DATE], 'Date'), ['Date', 'Month', 'Month Number'])
  assert.deepEqual(joinableColumns([DATE], 'Nope'), [])
})

test('create checks and applies the same new relationship', () => {
  const draft = { ...newDraft(), fromTable: 'Targets', fromColumn: 'Region', toTable: 'Stores', toColumn: 'Region', cardinality: 'manyToMany' as const, crossFilter: 'both' as const }
  const change = createChange(draft)
  const fields = {
    from: { table: 'Targets', column: 'Region' },
    to: { table: 'Stores', column: 'Region' },
    fromCardinality: 'many',
    toCardinality: 'many',
    crossFilteringBehavior: 'bothDirections',
    isActive: true,
  }
  assert.deepEqual(change.check, { type: 'create', ...fields })
  assert.deepEqual(change.edit, { type: 'createRelationship', ...fields })
  assert.equal(change.label, 'Create relationship Targets[Region] → Stores[Region]')
})

test('edit sends only what changed; nothing changed is no edit', () => {
  assert.equal(updateChange(SHIP_DATE, draftOf(SHIP_DATE)), null)
  const activate = updateChange(SHIP_DATE, { ...draftOf(SHIP_DATE), active: true })
  assert.deepEqual(activate?.check, { type: 'update', relationshipId: 40, isActive: true })
  assert.deepEqual(activate?.edit, { type: 'updateRelationship', relationshipId: 40, isActive: true })
  assert.equal(activate?.label, 'Edit relationship Orders[Ship Date] → Date[Date]')
  const oneToOne = updateChange(SHIP_DATE, { ...draftOf(SHIP_DATE), cardinality: 'oneToOne' })
  assert.deepEqual(oneToOne?.edit, { type: 'updateRelationship', relationshipId: 40, fromCardinality: 'one', toCardinality: 'one' })
  const both = { ...SHIP_DATE, crossFilter: 'both' as const }
  assert.deepEqual(updateChange(both, { ...draftOf(both), crossFilter: 'single' })?.edit, {
    type: 'updateRelationship',
    relationshipId: 40,
    crossFilteringBehavior: 'oneDirection',
    securityFilteringBehavior: 'oneDirection',
  })
})

test('delete names the relationship', () => {
  const change = deleteChange(SHIP_DATE)
  assert.deepEqual(change.check, { type: 'delete', relationshipId: 40 })
  assert.deepEqual(change.edit, { type: 'deleteRelationship', relationshipId: 40 })
  assert.equal(change.label, 'Delete relationship Orders[Ship Date] → Date[Date]')
})

/** A fake backend: answers `validate` with `answer`, records what `apply` got. */
function backend(answer: Validation | string, applyError: string | null = null) {
  const applied: { edit: unknown; label: string }[] = []
  const checked: unknown[] = []
  return {
    applied,
    checked,
    validate: async (check: unknown) => {
      checked.push(check)
      return answer
    },
    apply: async (edit: unknown, label: string) => {
      applied.push({ edit, label })
      return applyError
    },
  }
}

test('a valid change is checked, then applied once', async () => {
  const b = backend({ errors: [], warnings: [] })
  const change = updateChange(SHIP_DATE, { ...draftOf(SHIP_DATE), crossFilter: 'both' })!
  const outcome = await submitChange(change, null, b.validate, b.apply)
  assert.equal(outcome.kind, 'applied')
  assert.deepEqual(b.checked, [change.check])
  assert.deepEqual(b.applied, [{ edit: change.edit, label: change.label }])
})

test('errors block the change and nothing is applied', async () => {
  const message = 'Orders and Date already have an active relationship'
  const b = backend({ errors: [message], warnings: [] })
  const change = updateChange(SHIP_DATE, { ...draftOf(SHIP_DATE), active: true })!
  const outcome = await submitChange(change, null, b.validate, b.apply)
  assert.deepEqual(outcome, { kind: 'blocked', validation: { errors: [message], warnings: [] } })
  assert.equal(b.applied.length, 0)
  assert.equal(nextStep({ errors: [message], warnings: [] }, true), 'blocked')
})

test('warnings are shown first; the same change submitted again applies', async () => {
  const b = backend({ errors: [], warnings: ["Stores[Region] has 10 duplicate value(s) (for example 'West')"] })
  const draft = { ...newDraft(), fromTable: 'Targets', fromColumn: 'Region', toTable: 'Stores', toColumn: 'Region' }
  const change = createChange(draft)
  const first = await submitChange(change, null, b.validate, b.apply)
  assert.equal(first.kind, 'confirm')
  assert.equal(b.applied.length, 0)
  const confirmed = first.kind === 'confirm' ? first.confirmed : null
  // A different change needs its own confirmation.
  const other = createChange({ ...draft, crossFilter: 'both' })
  assert.equal((await submitChange(other, confirmed, b.validate, b.apply)).kind, 'confirm')
  const second = await submitChange(change, confirmed, b.validate, b.apply)
  assert.equal(second.kind, 'applied')
  assert.equal(b.applied.length, 1)
})

test('a failed check or apply shows the reason', async () => {
  const change = deleteChange(SHIP_DATE)
  const unreachable = backend('No document is open.')
  assert.deepEqual(await submitChange(change, null, unreachable.validate, unreachable.apply), { kind: 'failed', error: 'No document is open.', validation: null })
  const refused = backend({ errors: [], warnings: [] }, 'relationship not found')
  const outcome = await submitChange(change, null, refused.validate, refused.apply)
  assert.equal(outcome.kind, 'failed')
  assert.equal(outcome.kind === 'failed' ? outcome.error : '', 'relationship not found')
})
