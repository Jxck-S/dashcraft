// Tests of the perspectives' pure helpers (src/lib/perspectives.ts): the membership the
// Perspectives dialog edits, the `model.perspective.update` parameters, and the Data pane's tree
// when View as shows a perspective. Run by `npm test`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { ModelTreeDto, TableDto } from '../src/lib/bindings.ts'
import {
  isMember,
  memberCount,
  membershipOf,
  membershipParams,
  perspectiveNameError,
  perspectiveTree,
  setMember,
  setTable,
  tableState,
  viewAsLabel,
} from '../src/lib/perspectives.ts'

const column = (id: number, name: string, kind = 'data') => ({ id, name, kind }) as unknown as TableDto['columns'][number]
const measure = (id: number, name: string) => ({ id, name }) as TableDto['measures'][number]
const stores = {
  id: 1,
  name: 'Stores',
  columns: [column(2, 'RowNumber-1', 'rowNumber'), column(3, 'Store Name'), column(4, 'Region')],
  measures: [measure(5, 'Store Count')],
  hierarchies: [{ id: 6, name: 'Geography', levels: [{ id: 7, name: 'Region', column: 'Region' }] }],
} as unknown as TableDto
const orders = { id: 8, name: 'Orders', columns: [column(9, 'Order Date'), column(10, 'Store')], measures: [measure(11, 'Total Sales')], hierarchies: [] } as unknown as TableDto
const products = { id: 12, name: 'Products', columns: [column(13, 'Category')], measures: [], hierarchies: [] } as unknown as TableDto
const tree = {
  tables: [orders, products, stores],
  relationships: [
    { id: 14, fromTable: 'Orders', toTable: 'Stores' },
    { id: 15, fromTable: 'Orders', toTable: 'Products' },
  ],
} as unknown as ModelTreeDto

const perspective = {
  name: 'Store view',
  tables: [
    { table: 'Stores', includeAll: true, columns: [], measures: [], hierarchies: [] },
    { table: 'Orders', includeAll: false, columns: ['Order Date'], measures: ['Total Sales'], hierarchies: [] },
  ],
}

test('membership reads include-all and selected members case-insensitively', () => {
  const m = membershipOf(perspective)
  assert.equal(tableState(m, 'stores'), 'all')
  assert.equal(tableState(m, 'Orders'), 'some')
  assert.equal(tableState(m, 'Products'), 'none')
  assert.ok(isMember(m, 'Stores', 'hierarchies', 'Geography'))
  assert.ok(isMember(m, 'orders', 'columns', 'order date'))
  assert.ok(!isMember(m, 'Orders', 'columns', 'Store'))
  assert.ok(!isMember(m, 'Products', 'columns', 'Category'))
  assert.equal(memberCount(perspective, tree.tables), 6)
  assert.deepEqual(membershipOf(null), [])
})

test('checking members builds the membership; unchecking the last one leaves the table out', () => {
  let m = membershipOf(perspective)
  m = setMember(m, products, 'columns', 'Category', true)
  assert.deepEqual(m[2], { table: 'Products', includeAll: false, columns: ['Category'], measures: [], hierarchies: [] })
  m = setMember(m, orders, 'columns', 'Store', true)
  assert.deepEqual(m[1].columns, ['Order Date', 'Store'])
  assert.equal(setMember(m, orders, 'columns', 'Store', true), m, 'no change when already checked')
  m = setMember(m, products, 'columns', 'Category', false)
  assert.equal(tableState(m, 'Products'), 'none')
  // Leaving out one object of an include-all table lists the others (row numbers excluded).
  m = setMember(m, stores, 'columns', 'Region', false)
  assert.deepEqual(m[0], { table: 'Stores', includeAll: false, columns: ['Store Name'], measures: ['Store Count'], hierarchies: ['Geography'] })
  m = setTable(m, 'Stores', true)
  assert.equal(tableState(m, 'Stores'), 'all')
  m = setTable(m, 'Orders', false)
  assert.deepEqual(
    m.map((t) => t.table),
    ['Stores'],
  )
})

test('a change is one update replacing the membership', () => {
  assert.deepEqual(membershipParams('d1', 'Store view', membershipOf(perspective)), {
    docId: 'd1',
    perspective: 'Store view',
    tables: [
      { table: 'Stores', includeAll: true, columns: [], measures: [], hierarchies: [] },
      { table: 'Orders', includeAll: false, columns: ['Order Date'], measures: ['Total Sales'], hierarchies: [] },
    ],
  })
})

test('an include-all table keeps its listed members when another table changes', () => {
  const listedToo = {
    ...perspective,
    tables: [{ table: 'Stores', includeAll: true, columns: ['Store Name'], measures: [], hierarchies: [] }, perspective.tables[1]],
  } as typeof perspective
  const m = setMember(membershipOf(listedToo), orders, 'columns', 'Store', true)
  assert.deepEqual(membershipParams('d1', 'Store view', m).tables?.[0], {
    table: 'Stores',
    includeAll: true,
    columns: ['Store Name'],
    measures: [],
    hierarchies: [],
  })
})

test('names must be new and not empty', () => {
  const list = [{ name: 'Store view' }, { name: 'Finance' }]
  assert.equal(perspectiveNameError('  ', list, null), 'Enter a name')
  assert.equal(perspectiveNameError('finance', list, 'Store view'), "A perspective named 'finance' already exists")
  assert.equal(perspectiveNameError('STORE VIEW', list, 'Store view'), null)
  assert.equal(perspectiveNameError('Sales', list, null), null)
})

test('the Data pane shows only the perspective objects under View as', () => {
  const viewAs = {
    active: true,
    perspectiveObjects: [
      { table: 'Orders', includeAll: false, columns: ['Order Date'], measures: ['Total Sales'], hierarchies: [] },
      { table: 'Stores', includeAll: true, columns: ['Store Name', 'Region'], measures: ['Store Count'], hierarchies: ['Geography'] },
    ],
  }
  const shown = perspectiveTree(tree, viewAs)
  assert.deepEqual(
    shown.tables.map((t) => t.name),
    ['Orders', 'Stores'],
  )
  assert.deepEqual(
    shown.tables[0].columns.map((c) => c.name),
    ['Order Date'],
  )
  assert.equal(shown.tables[1], stores, 'a table with all its objects is kept as it is')
  assert.deepEqual(
    shown.relationships.map((r) => r.id),
    [14],
  )
  assert.equal(perspectiveTree(tree, null), tree)
  assert.equal(perspectiveTree(tree, { active: false, perspectiveObjects: [] }), tree)
  assert.equal(perspectiveTree(tree, { active: true }), tree)
})

test('the View as label names the perspective', () => {
  assert.equal(viewAsLabel({ roles: ['East', 'West'], userName: 'bob@contoso.com' }), 'East, West as bob@contoso.com')
  assert.equal(viewAsLabel({ roles: [], perspective: 'Store view' }), "perspective 'Store view'")
  assert.equal(viewAsLabel({ roles: ['East'], perspective: 'Store view' }), "East · perspective 'Store view'")
  assert.equal(viewAsLabel({ roles: [] }), 'a user')
})
