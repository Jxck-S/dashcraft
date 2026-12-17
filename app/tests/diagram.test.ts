// Tests of the Model view's pure helpers (src/lib/diagram.ts): card placement from a layout and
// the auto-layout, the `model.diagram.update` operations of a drag, "Add related tables" and
// "Add tables", layout name checks and the relationship a column dragged onto another column
// proposes. Run by `npm run check`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  CARD_W,
  addRelatedOperation,
  addTablesOperation,
  autoLayout,
  columnDraft,
  currentLayout,
  layoutCards,
  layoutNameProblem,
  layoutTabs,
  moveOperation,
  naturalHeight,
  oneSideColumns,
} from '../src/lib/diagram.ts'
import type { DiagramOut, ModelDiagramOut } from '../src/lib/ops.gen.ts'

const tables = [
  { name: 'Orders', rows: 20 },
  { name: 'Customers', rows: 3 },
  { name: 'Date', rows: 4 },
  { name: 'Notes', rows: 1 },
]
const relationships = [
  { fromTable: 'Orders', toTable: 'Customers', cardinality: 'manyToOne' as const },
  { fromTable: 'Orders', toTable: 'Date', cardinality: 'manyToOne' as const },
]

function layout(name: string, isDefault: boolean, nodes: Array<[string, number, number]>): DiagramOut {
  return {
    name,
    isDefault,
    zoom: 100,
    nodes: nodes.map(([table, x, y], i) => ({ table, tableId: i + 1, x, y, width: CARD_W, height: 0, collapsed: false })),
  }
}

test('the auto-layout puts fact tables left, lookups right and loose tables after them', () => {
  const pos = autoLayout(tables, relationships)
  assert.deepEqual(pos.get('Orders'), { x: 40, y: 40 })
  assert.deepEqual(pos.get('Customers'), { x: 40 + CARD_W + 140, y: 40 })
  assert.deepEqual(pos.get('Date'), { x: 40 + CARD_W + 140, y: 40 + naturalHeight(3) + 48 })
  assert.deepEqual(pos.get('Notes'), { x: 40 + 2 * (CARD_W + 140), y: 40 })
  assert.equal(naturalHeight(20), naturalHeight(12))
})

test('the default layout shows every table, others only their own', () => {
  const all = layout('All tables', true, [['orders', 500, 60]])
  const cards = layoutCards(tables, relationships, all)
  assert.deepEqual(
    cards.map((c) => [c.name, c.saved]),
    [['Orders', true], ['Customers', false], ['Date', false], ['Notes', false]],
  )
  assert.deepEqual([cards[0]?.x, cards[0]?.y, cards[0]?.h], [500, 60, naturalHeight(20)])
  // New tables go to the right of the saved cards.
  assert.ok(cards.slice(1).every((c) => c.x >= 500 + CARD_W + 40), JSON.stringify(cards))

  const custom = layout('Sales', false, [['Customers', 10, 20]])
  assert.deepEqual(layoutCards(tables, relationships, custom).map((c) => c.name), ['Customers'])
  assert.deepEqual(layoutCards(tables, relationships, layout('Empty', false, [])), [])
  assert.equal(layoutCards(tables, relationships, null).length, 4)
})

test('cards of deleted tables are not shown', () => {
  const l = layout('All tables', true, [['Gone', 0, 0]])
  l.nodes[0]!.tableId = null
  assert.ok(layoutCards(tables, relationships, l).every((c) => !c.saved))
})

test('the shown layout is the named one, else the selected one, else the default one', () => {
  const diagram: ModelDiagramOut = {
    exists: true,
    editable: true,
    defaultLayout: 'All tables',
    selectedLayout: 'Sales',
    layouts: [layout('All tables', true, []), layout('Sales', false, [])],
  }
  assert.equal(currentLayout(diagram, 'all TABLES')?.name, 'All tables')
  assert.equal(currentLayout(diagram, null)?.name, 'Sales')
  assert.equal(currentLayout(diagram, 'Deleted')?.name, 'Sales')
  assert.equal(currentLayout({ ...diagram, selectedLayout: null }, null)?.name, 'All tables')
  assert.equal(currentLayout(null, null), null)
  assert.deepEqual(layoutTabs(diagram), ['All tables', 'Sales'])
  // The default layout is not saved yet: its tab shows every table.
  const unsaved = { ...diagram, layouts: [layout('Sales', false, [])] }
  assert.equal(currentLayout(unsaved, 'All tables'), null)
  assert.equal(currentLayout({ ...unsaved, selectedLayout: null }, null), null)
  assert.deepEqual(layoutTabs(unsaved), ['All tables', 'Sales'])
  assert.deepEqual(layoutTabs(null), ['All tables'])
})

test('key columns and the "one" side of relationships are proposed as the "one" side', () => {
  const keys = oneSideColumns(
    [{ name: 'Stores', columns: [{ name: 'Store ID', isKey: true }, { name: 'Region', isKey: false }] }],
    [
      { fromTable: 'Orders', fromColumn: 'Customer ID', toTable: 'Customers', toColumn: 'Customer ID', cardinality: 'manyToOne' },
      { fromTable: 'Date', fromColumn: 'Date', toTable: 'Orders', toColumn: 'Order Date', cardinality: 'oneToMany' },
      { fromTable: 'Orders', fromColumn: 'Region', toTable: 'Targets', toColumn: 'Region', cardinality: 'manyToMany' },
    ],
  )
  assert.deepEqual([...keys].sort(), ['customers|customer id', 'date|date', 'stores|store id'])
})

test('a drag places one card, or every card when there is no layout yet', () => {
  const all = layout('All tables', true, [['Orders', 0, 0]])
  const cards = layoutCards(tables, relationships, all)
  assert.deepEqual(moveOperation(all, cards, 'Customers', 300.4, 99.6), {
    type: 'placeTables',
    layout: 'All tables',
    tables: [{ table: 'Customers', x: 300, y: 100 }],
  })
  const auto = layoutCards(tables, relationships, null)
  const op = moveOperation(null, auto, 'date', 1, 2)
  assert.equal(op.type, 'placeTables')
  assert.ok(op.type === 'placeTables' && op.layout === undefined)
  assert.deepEqual(
    op.type === 'placeTables' ? op.tables.map((t) => t.table) : [],
    ['Orders', 'Customers', 'Date', 'Notes'],
  )
  assert.deepEqual(op.type === 'placeTables' ? op.tables[2] : null, { table: 'Date', x: 1, y: 2 })
})

test('related and added tables are auto-placed by the backend', () => {
  const sales = layout('Sales', false, [])
  assert.deepEqual(addRelatedOperation(sales, 'Orders'), { type: 'placeTables', layout: 'Sales', tables: [{ table: 'Orders' }], related: true })
  assert.deepEqual(addTablesOperation(sales, ['Date', 'Notes']), { type: 'placeTables', layout: 'Sales', tables: [{ table: 'Date' }, { table: 'Notes' }] })
})

test('layout names are required, short and unique ignoring case', () => {
  const layouts = [layout('All tables', true, []), layout('Sales', false, [])]
  assert.equal(layoutNameProblem('  ', layouts), 'A layout needs a name.')
  assert.match(layoutNameProblem('x'.repeat(257), layouts) ?? '', /at most 256/)
  assert.equal(layoutNameProblem('sales', layouts), "A layout named 'Sales' already exists.")
  assert.equal(layoutNameProblem('SALES', layouts, 'Sales'), null)
  assert.equal(layoutNameProblem('Returns', layouts), null)
})

test('a column dropped on another column proposes a relationship to the key side', () => {
  const orders = { table: 'Orders', column: 'Customer ID', isKey: false }
  const customers = { table: 'Customers', column: 'Customer ID', isKey: true }
  const expected = {
    fromTable: 'Orders',
    fromColumn: 'Customer ID',
    toTable: 'Customers',
    toColumn: 'Customer ID',
    cardinality: 'manyToOne',
    crossFilter: 'single',
    active: true,
    securityBoth: false,
  }
  assert.deepEqual(columnDraft(orders, customers), expected)
  assert.deepEqual(columnDraft(customers, orders), expected)
  const plain = columnDraft({ ...customers, isKey: false }, orders)
  assert.deepEqual([plain?.fromTable, plain?.toTable], ['Customers', 'Orders'])
  const oneToOne = columnDraft({ ...orders, isKey: true }, customers)
  assert.deepEqual([oneToOne?.cardinality, oneToOne?.crossFilter], ['oneToOne', 'both'])
  assert.equal(columnDraft(orders, { ...orders, column: 'Order ID' }), null)
})
