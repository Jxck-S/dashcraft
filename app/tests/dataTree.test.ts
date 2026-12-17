// Tests of the Data pane's tree helpers (src/lib/model.ts): nested display folders, the order of
// folders and fields, Ctrl/Shift+click multi-selection and finding a hierarchy or level by id.
// Run by `npm run check`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { ModelTreeDto } from '../src/lib/bindings.ts'
import { findHierarchy, folderPaths, folderTree, ownerTables, rangeIds, toggleId, treeTables, visibleFieldIds, type TreeField, type TreeNode } from '../src/lib/model.ts'

const measure = (id: number, name: string, displayFolder: string | null = null): TreeField => ({ kind: 'measure', item: { id, name, displayFolder } as never })

/** The tree as text: folders as `name/` with their rows indented, fields by name. */
function outline(nodes: TreeNode[], depth = 0): string[] {
  return nodes.flatMap((n) => (n.kind === 'folder' ? [`${'  '.repeat(depth)}${n.name}/`, ...outline(n.nodes, depth + 1)] : [`${'  '.repeat(depth)}${n.field.item.name}`]))
}

test('a display folder nests on backslashes and lists several folders on semicolons', () => {
  assert.deepEqual(folderPaths(null), [])
  assert.deepEqual(folderPaths(''), [])
  assert.deepEqual(folderPaths('Sales'), [['Sales']])
  assert.deepEqual(folderPaths('Sales\\Margins'), [['Sales', 'Margins']])
  assert.deepEqual(folderPaths(' Sales \\\\ Margins ;KPIs;'), [['Sales', 'Margins'], ['KPIs']])
  assert.deepEqual(folderPaths('Sales;sales; ;\\'), [['Sales']])
})

test('folders come first, sorted and nested; fields keep their order', () => {
  const fields = [
    measure(1, 'Avg Price', 'Sales\\Prices'),
    measure(2, 'Margin', 'Sales'),
    measure(3, 'Orders'),
    measure(4, 'Profit %', 'sales\\Margins'),
    measure(5, 'Revenue', 'KPIs;Sales'),
  ]
  assert.deepEqual(outline(folderTree(fields)), ['KPIs/', '  Revenue', 'Sales/', '  Margins/', '    Profit %', '  Prices/', '    Avg Price', '  Margin', '  Revenue', 'Orders'])
  const sales = folderTree(fields).find((n) => n.kind === 'folder' && n.name === 'Sales')
  assert.ok(sales?.kind === 'folder')
  assert.deepEqual(
    sales.nodes.flatMap((n) => (n.kind === 'folder' ? [n.path] : [])),
    ['Sales\\Margins', 'Sales\\Prices'],
  )
})

test('the visible order skips closed folders', () => {
  const nodes = folderTree([measure(1, 'A', 'F'), measure(2, 'B', 'F\\G'), measure(3, 'C')])
  assert.deepEqual(
    visibleFieldIds(nodes, () => true),
    [2, 1, 3],
  )
  assert.deepEqual(
    visibleFieldIds(nodes, (path) => path === 'F'),
    [1, 3],
  )
  assert.deepEqual(
    visibleFieldIds(nodes, () => false),
    [3],
  )
})

test('Ctrl+click toggles a field and Shift+click selects a range either way', () => {
  assert.deepEqual(toggleId([], 4), [4])
  assert.deepEqual(toggleId([4, 7], 9), [4, 7, 9])
  assert.deepEqual(toggleId([4, 7, 9], 7), [4, 9])
  const order = [10, 11, 12, 13, 14]
  assert.deepEqual(rangeIds(order, 11, 13), [11, 12, 13])
  assert.deepEqual(rangeIds(order, 13, 11), [11, 12, 13])
  assert.deepEqual(rangeIds(order, 12, 12), [12])
  assert.deepEqual(rangeIds(order, 99, 12), [12])
})

const TREE = {
  tables: [
    {
      id: 1,
      name: 'Products',
      hidden: false,
      columns: [
        { id: 2, name: 'Category', kind: 'data', hidden: false, displayFolder: 'Groups\\Main' },
        { id: 3, name: 'Subcategory', kind: 'data', hidden: false, displayFolder: null },
      ],
      measures: [{ id: 4, name: 'Units', hidden: false, displayFolder: 'Groups' }],
      partitions: [],
      hierarchies: [
        {
          id: 5,
          name: 'Product Hierarchy',
          hidden: false,
          displayFolder: 'Groups',
          levels: [
            { id: 6, name: 'Category', column: 'Category' },
            { id: 7, name: 'Subcategory', column: 'Subcategory' },
          ],
        },
      ],
    },
  ],
} as unknown as ModelTreeDto

test('hierarchies sit in their display folders next to the other fields', () => {
  const [products] = treeTables(TREE, '', false)
  assert.deepEqual(outline(products.nodes), ['Groups/', '  Main/', '    Category', '  Product Hierarchy', '  Units', 'Subcategory'])
})

test('a hierarchy or level is found by id with its table', () => {
  const h = findHierarchy(TREE, 5)
  assert.equal(h?.table.name, 'Products')
  assert.equal(h?.hierarchy.name, 'Product Hierarchy')
  assert.equal(h?.level, null)
  const level = findHierarchy(TREE, 7)
  assert.equal(level?.hierarchy.id, 5)
  assert.equal(level?.level?.name, 'Subcategory')
  assert.equal(findHierarchy(TREE, 2), null)
  assert.equal(ownerTables(TREE).get(7)?.name, 'Products')
})
