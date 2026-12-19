// Tests of object-level security's pure helpers (src/lib/ols.ts): a role's table and column
// settings, the `security.role.setObjectPermission` parameters, and the Data pane's tree under
// View as without the hidden objects. Run by `npm test`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { ModelTreeDto } from '../src/lib/bindings.ts'
import { columnAccess, hiddenObjects, objectPermissionMessage, objectPermissionParams, securedCount, securedTables, securedTree, tableAccess } from '../src/lib/ols.ts'

const role = {
  tablePermissions: [
    { table: 'Customers', columnPermissions: [{ column: 'Email', metadataPermission: 'none' }, { column: 'City', metadataPermission: 'read' }] },
    { table: 'Web Sessions', metadataPermission: 'None' },
    { table: 'Stores', filterExpression: '[Region] = "West"' },
  ],
}

test('table and column settings read case-insensitively, default when not set', () => {
  assert.equal(tableAccess(role, 'web sessions'), 'none')
  assert.equal(tableAccess(role, 'Customers'), 'default')
  assert.equal(tableAccess(null, 'Customers'), 'default')
  assert.equal(columnAccess(role, 'customers', 'email'), 'none')
  assert.equal(columnAccess(role, 'Customers', 'City'), 'read')
  assert.equal(columnAccess(role, 'Customers', 'Segment'), 'default')
  assert.equal(securedCount(role, 'Customers'), 1)
  assert.equal(securedCount(role, 'Web Sessions'), 1)
  assert.equal(securedCount(role, 'Stores'), 0)
  assert.deepEqual(securedTables(role), ['Customers', 'Web Sessions'])
})

test('a change is one setObjectPermission call on the table or one column', () => {
  assert.deepEqual(objectPermissionParams('d1', 'Auditor', 'Customers', null, 'none'), { docId: 'd1', role: 'Auditor', table: 'Customers', metadataPermission: 'none' })
  assert.deepEqual(objectPermissionParams('d1', 'Auditor', 'Customers', 'Email', 'default'), {
    docId: 'd1',
    role: 'Auditor',
    table: 'Customers',
    columnPermissions: [{ column: 'Email', metadataPermission: 'default' }],
  })
  assert.equal(objectPermissionMessage('Auditor', 'Customers', 'Email', 'none'), "Role 'Auditor' no longer sees 'Customers'[Email]")
  assert.equal(objectPermissionMessage('Auditor', 'Web Sessions', null, 'read'), "Role 'Auditor' sees 'Web Sessions'")
})

const column = (id: number, name: string) => ({ id, name }) as ModelTreeDto['tables'][number]['columns'][number]
const measure = (id: number, name: string) => ({ id, name }) as ModelTreeDto['tables'][number]['measures'][number]
const tree = {
  tables: [
    {
      id: 1,
      name: 'Customers',
      columns: [column(2, 'Customer ID'), column(3, 'Email'), column(4, 'City')],
      measures: [measure(5, 'Customer Count'), measure(6, 'Email Count')],
      hierarchies: [
        { id: 7, name: 'Contact', levels: [{ id: 8, name: 'Email', column: 'Email' }] },
        { id: 9, name: 'Place', levels: [{ id: 10, name: 'City', column: 'City' }, { id: 11, name: 'Email', column: 'Email' }] },
      ],
    },
    { id: 12, name: 'Web Sessions', columns: [column(13, 'Device')], measures: [measure(14, 'Sessions')], hierarchies: [] },
    { id: 15, name: 'Orders', columns: [column(16, 'Customer ID')], measures: [], hierarchies: [] },
  ],
  relationships: [
    { id: 17, fromTable: 'Orders', toTable: 'Customers' },
    { id: 18, fromTable: 'Orders', toTable: 'Web Sessions' },
  ],
} as unknown as ModelTreeDto

test('the Data pane leaves out what View as hides', () => {
  const viewAs = {
    active: true,
    hiddenObjects: { tables: ['web sessions'], columns: [{ table: 'Customers', name: 'Email' }], measures: [{ table: 'Customers', name: 'Email Count' }] },
  }
  const secured = securedTree(tree, viewAs)
  assert.deepEqual(
    secured.tables.map((t) => t.name),
    ['Customers', 'Orders'],
  )
  const customers = secured.tables[0]
  assert.deepEqual(
    customers.columns.map((c) => c.name),
    ['Customer ID', 'City'],
  )
  assert.deepEqual(
    customers.measures.map((m) => m.name),
    ['Customer Count'],
  )
  assert.deepEqual(
    customers.hierarchies.map((h) => [h.name, h.levels.map((l) => l.name)]),
    [['Place', ['City']]],
  )
  assert.deepEqual(
    secured.relationships.map((r) => r.id),
    [17],
  )
  assert.equal(secured.tables[1], tree.tables[2], 'untouched tables are kept as they are')
  assert.equal(tree.tables.length, 3, 'the document tree is not changed')
})

test('without a view or hidden objects the tree is the same', () => {
  assert.equal(securedTree(tree, null), tree)
  assert.equal(securedTree(tree, { active: false, hiddenObjects: { tables: ['Orders'], columns: [], measures: [] } }), tree)
  assert.equal(securedTree(tree, { active: true, hiddenObjects: { tables: [], columns: [], measures: [] } }), tree)
  assert.equal(hiddenObjects({ active: true }), null)
})
