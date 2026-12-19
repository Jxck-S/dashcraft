// Tests of the field parameter dialog's pure helpers (src/lib/fieldParameters.ts): the default
// name, the field list, adding, moving, renaming and removing fields, and what stops OK. Run by
// `npm run check`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  addField,
  draftOf,
  draftProblem,
  fieldOptions,
  fieldParameterBlocker,
  fieldParams,
  filterOptions,
  moveField,
  nextParameterName,
  removeField,
  renameField,
} from '../src/lib/fieldParameters.ts'

const tables = [
  {
    name: 'Orders',
    kind: 'regular',
    columns: [
      { name: 'Quantity', kind: 'data', hidden: false },
      { name: 'Key', kind: 'data', hidden: true },
      { name: 'RowNumber', kind: 'rowNumber', hidden: false },
    ],
    measures: [
      { name: 'Total Sales', hidden: false },
      { name: 'Helper', hidden: true },
    ],
  },
  { name: 'Remote', kind: 'remote', columns: [{ name: 'X', kind: 'data', hidden: false }], measures: [] },
  { name: 'Parameter', kind: 'calculatedTable', columns: [{ name: 'Parameter', kind: 'calculatedTableColumn', hidden: false }], measures: [] },
]

test('field parameters need an editable model', () => {
  assert.equal(fieldParameterBlocker(true), null)
  assert.match(fieldParameterBlocker(false) ?? '', /local model/)
})

test('a new parameter takes the first free Desktop name', () => {
  assert.equal(nextParameterName(['Orders']), 'Parameter')
  assert.equal(nextParameterName(['PARAMETER', 'Parameter 2']), 'Parameter 3')
})

test('the field list has visible measures and columns of local tables, not the parameter itself', () => {
  const options = fieldOptions(tables, 'parameter')
  assert.deepEqual(options, [
    { table: 'Orders', field: 'Total Sales', kind: 'measure' },
    { table: 'Orders', field: 'Quantity', kind: 'column' },
  ])
  assert.equal(fieldOptions(tables).length, 3)
  assert.deepEqual(filterOptions(options, ' sales '), [{ table: 'Orders', field: 'Total Sales', kind: 'measure' }])
  assert.equal(filterOptions(options, 'orders').length, 2)
})

test('fields are added once, moved, renamed and removed', () => {
  const sales = { table: 'Orders', field: 'Total Sales', kind: 'measure' as const }
  const qty = { table: 'Orders', field: 'Quantity', kind: 'column' as const }
  let d = draftOf(null, ['Orders'])
  assert.deepEqual(d, { name: 'Parameter', fields: [] })
  d = addField(addField(d, sales), qty)
  assert.equal(addField(d, { ...sales, table: 'orders' }), d)
  assert.deepEqual(
    d.fields.map((f) => f.displayName),
    ['Total Sales', 'Quantity'],
  )
  assert.equal(moveField(d, 0, -1), d)
  assert.equal(moveField(d, 1, 1), d)
  d = moveField(d, 1, -1)
  d = renameField(d, 0, 'Units')
  assert.deepEqual(fieldParams(d), [
    { table: 'Orders', field: 'Quantity', displayName: 'Units' },
    { table: 'Orders', field: 'Total Sales', displayName: 'Total Sales' },
  ])
  assert.deepEqual(removeField(d, 0).fields.map((f) => f.field), ['Total Sales'])
})

test('an existing parameter starts with its fields in order', () => {
  const info = {
    tableId: 7,
    name: 'Sales Metric',
    displayColumn: 'Sales Metric',
    fieldsColumn: 'Sales Metric Fields',
    orderColumn: 'Sales Metric Order',
    fields: [
      { displayName: 'Units', table: 'Orders', field: 'Units Sold', kind: 'measure', order: 0 },
      { displayName: 'Region', table: 'Stores', field: 'Region', kind: 'column', order: 1 },
    ],
  }
  const d = draftOf(info, [])
  assert.equal(d.name, 'Sales Metric')
  assert.deepEqual(d.fields[1], { table: 'Stores', field: 'Region', kind: 'column', displayName: 'Region' })
})

test('OK needs a free name, a field and distinct display names', () => {
  const field = { table: 'Orders', field: 'Total Sales', kind: 'measure' as const, displayName: 'Sales' }
  assert.match(draftProblem({ name: ' ', fields: [field] }, [], false) ?? '', /name/)
  assert.match(draftProblem({ name: 'orders', fields: [field] }, ['Orders'], false) ?? '', /already has a table 'orders'/)
  assert.equal(draftProblem({ name: 'Orders', fields: [field] }, ['Orders'], true), null)
  assert.match(draftProblem({ name: 'P', fields: [] }, [], false) ?? '', /at least one/)
  assert.match(draftProblem({ name: 'P', fields: [{ ...field, displayName: ' ' }] }, [], false) ?? '', /display name for Orders\[Total Sales\]/)
  const twice = [field, { ...field, field: 'Units Sold', displayName: 'sales' }]
  assert.match(draftProblem({ name: 'P', fields: twice }, [], false) ?? '', /Two fields/)
  assert.equal(draftProblem({ name: 'P', fields: [field] }, [], false), null)
})
