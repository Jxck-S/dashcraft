// Tests of Home → Enter data's pure helpers (src/lib/enterData.ts): type detection, editing the
// Create Table grid, pasted tab-separated text, keyboard moves, the checks before Load and the
// `model.enterData` parameters. Run by `npm run check`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { TableDto } from '../src/lib/bindings.ts'
import {
  addColumn,
  addRow,
  columnType,
  deleteColumn,
  deleteRow,
  emptyGrid,
  enterDataParams,
  gridOf,
  gridProblem,
  inferType,
  isEnterDataTable,
  moveFrom,
  nextColumnName,
  parseClipboard,
  paste,
  promoteHeaders,
  renameColumn,
  setCell,
  setColumnType,
  type EnterDataGrid,
} from '../src/lib/enterData.ts'

const grid = (names: string[], rows: string[][]): EnterDataGrid => ({ columns: names.map((name) => ({ name, type: null })), rows })

test('types are detected from the values like the backend detects them', () => {
  assert.equal(inferType(['1', '-20', '+3', '']), 'wholeNumber')
  assert.equal(inferType(['1', '2.5', '1e3']), 'decimalNumber')
  assert.equal(inferType(['10%', '2.5 %']), 'percentage')
  assert.equal(inferType(['TRUE', 'false']), 'trueFalse')
  assert.equal(inferType(['2024-01-31', '12/31/2023']), 'date')
  assert.equal(inferType(['2024-01-31 10:30', '1/2/2024 3:04:05 PM']), 'dateTime')
  assert.equal(inferType(['1', 'x']), 'text')
  assert.equal(inferType(['2024-13-01']), 'text')
  assert.equal(inferType(['99999999999999999999']), 'decimalNumber', 'beyond a whole number')
  assert.equal(inferType(['', ' ', null]), 'text', 'blank only')
  assert.equal(inferType([]), 'text')
})

test('a chosen type wins over the detected one', () => {
  const g = grid(['A'], [['1'], ['2']])
  assert.equal(columnType(g, 0), 'wholeNumber')
  assert.equal(columnType(setColumnType(g, 0, 'text'), 0), 'text')
  assert.equal(columnType(setColumnType(setColumnType(g, 0, 'text'), 0, null), 0), 'wholeNumber')
})

test('the grid grows, shrinks and renames without touching other cells', () => {
  let g = emptyGrid()
  assert.deepEqual(g, { columns: [{ name: 'Column1', type: null }], rows: [['']] })
  g = setCell(g, 0, 0, 'a')
  g = addColumn(g)
  assert.deepEqual(g.columns.map((c) => c.name), ['Column1', 'Column2'])
  assert.deepEqual(g.rows, [['a', '']])
  g = setCell(g, 2, 1, 'z')
  assert.deepEqual(g.rows, [['a', ''], ['', ''], ['', 'z']], 'setting a cell below adds rows')
  g = addRow(g)
  assert.equal(g.rows.length, 4)
  g = deleteRow(g, 1)
  assert.deepEqual(g.rows, [['a', ''], ['', 'z'], ['', '']])
  g = renameColumn(g, 1, 'Name')
  assert.equal(nextColumnName(g.columns), 'Column3')
  assert.equal(nextColumnName(g.columns, 1), 'Column2', 'Column1 is taken')
  g = deleteColumn(g, 0)
  assert.deepEqual(g, { columns: [{ name: 'Name', type: null }], rows: [[''], ['z'], ['']] })
  assert.equal(deleteColumn(g, 0), g, 'the last column stays')
  assert.deepEqual(deleteRow(grid(['A'], [['x']]), 0).rows, [['']], 'the last row is emptied')
  assert.equal(nextColumnName([{ name: 'A' }, { name: 'column3' }]), 'Column4')
})

test('pasted tab-separated text fills the grid from the focused cell', () => {
  assert.deepEqual(parseClipboard('a\tb\r\nc\td\r\n'), [['a', 'b'], ['c', 'd']])
  assert.deepEqual(parseClipboard('a\tb\nc'), [['a', 'b'], ['c']])
  assert.deepEqual(parseClipboard('x\t\ty'), [['x', '', 'y']])
  assert.deepEqual(parseClipboard('"line\nbreak"\t"say ""hi"""\n'), [['line\nbreak', 'say "hi"']])
  assert.deepEqual(parseClipboard('"a" b\tc'), [['"a" b', 'c']], 'a quote that does not end the cell is text')
  assert.deepEqual(parseClipboard('Ünïcode, [x]\t'), [['Ünïcode, [x]', '']])
  assert.deepEqual(parseClipboard(''), [])

  const g = paste(grid(['A'], [['1']]), 0, 0, parseClipboard('x\ty\nz\tw\n'))
  assert.deepEqual(g.columns.map((c) => c.name), ['A', 'Column2'])
  assert.deepEqual(g.rows, [['x', 'y'], ['z', 'w']])
  const below = paste(g, 1, 1, [['p'], ['q']])
  assert.deepEqual(below.rows, [['x', 'y'], ['z', 'p'], ['', 'q']])
})

test('the first row can become the column names', () => {
  const g = promoteHeaders(grid(['Column1', 'Column2', 'Column3'], [['Region', '', 'region'], ['North', '1', 'n']]))
  assert.deepEqual(g.columns.map((c) => c.name), ['Region', 'Column2', 'Column3'])
  assert.deepEqual(g.rows, [['North', '1', 'n']])
  assert.deepEqual(promoteHeaders(grid(['Column1'], [['Name']])).rows, [['']], 'an empty row stays')
})

test('Tab, Shift+Tab, Enter and the arrows move between cells', () => {
  const g = grid(['A', 'B'], [['', ''], ['', '']])
  assert.deepEqual(moveFrom(g, 0, 0, 'next'), { row: 0, column: 1, addRow: false })
  assert.deepEqual(moveFrom(g, 0, 1, 'next'), { row: 1, column: 0, addRow: false })
  assert.deepEqual(moveFrom(g, 1, 1, 'next'), { row: 2, column: 0, addRow: true }, 'past the last cell: a new row')
  assert.deepEqual(moveFrom(g, 1, 0, 'previous'), { row: 0, column: 1, addRow: false })
  assert.deepEqual(moveFrom(g, 0, 0, 'previous'), { row: 0, column: 0, addRow: false })
  assert.deepEqual(moveFrom(g, 1, 1, 'down'), { row: 2, column: 1, addRow: true })
  assert.deepEqual(moveFrom(g, 0, 1, 'up'), { row: 0, column: 1, addRow: false })
})

test('Load needs a free table name and unique column names', () => {
  const g = grid(['Region', 'Target'], [['North', '1']])
  assert.equal(gridProblem('Goals', g, ['Orders']), null)
  assert.equal(gridProblem('  ', g, []), 'Enter a name for the table.')
  assert.equal(gridProblem('orders', g, ['Orders']), "The name 'orders' is already used by a table or query.")
  assert.equal(gridProblem('T', grid(['A', ' '], []), []), 'Column 2 has no name.')
  assert.equal(gridProblem('T', grid(['A', 'a '], []), []), "Two columns are named 'a'.")
})

test('the parameters carry the shown types, blank cells as null and no trailing blank rows', () => {
  const g = setColumnType(grid([' Region ', 'Target', 'Note'], [['North', '1200', ''], ['', '', 'x'], ['', ' ', ''], ['', '', '']]), 2, 'text')
  assert.deepEqual(enterDataParams(g), {
    columns: [
      { name: 'Region', dataType: 'text' },
      { name: 'Target', dataType: 'wholeNumber' },
      { name: 'Note', dataType: 'text' },
    ],
    rows: [
      ['North', '1200', null],
      [null, null, 'x'],
    ],
  })
  assert.deepEqual(enterDataParams(emptyGrid()), { columns: [{ name: 'Column1', dataType: 'text' }], rows: [] })
})

test('an Enter-data table reopens with its names, types and cells', () => {
  const g = gridOf({
    columns: [
      { name: 'Region', dataType: 'text', columnId: 2, modelName: null },
      { name: 'Target', dataType: 'wholeNumber', columnId: 3, modelName: null },
    ],
    rows: [['North', null], ['South', '5']],
  })
  assert.deepEqual(g, {
    columns: [
      { name: 'Region', type: 'text' },
      { name: 'Target', type: 'wholeNumber' },
    ],
    rows: [['North', ''], ['South', '5']],
  })
  assert.deepEqual(enterDataParams(g).rows, [['North', null], ['South', '5']])
  assert.deepEqual(gridOf({ columns: [{ name: 'A', dataType: 'text', columnId: 2, modelName: null }], rows: [] }).rows, [['']])
})

test('Enter-data tables are told apart by their partition', () => {
  const m = 'let\n    Source = Table.FromRows(Json.Document(Binary.Decompress(Binary.FromText("i45W", BinaryEncoding.Base64), Compression.Deflate)), let _t = ((type nullable text) meta [Serialized.Text = true]) in type table [A = _t])\nin\n    Source'
  const table = (kind: TableDto['kind'], expressions: (string | null)[], mode = 'import'): Pick<TableDto, 'kind' | 'partitions'> => ({
    kind,
    partitions: expressions.map((expression, i) => ({ id: i + 1, name: `P${i}`, kind: 'm', sourceType: 'm', mode, expression, queryGroup: null })),
  })
  assert.equal(isEnterDataTable(table('regular', [m])), true)
  assert.equal(isEnterDataTable(table('regular', ['let Source = Csv.Document(File.Contents("a.csv")) in Source'])), false)
  assert.equal(isEnterDataTable(table('regular', [m, m])), false)
  assert.equal(isEnterDataTable(table('regular', [m], 'directQuery')), false)
  assert.equal(isEnterDataTable(table('calculatedTable', [m])), false)
  assert.equal(isEnterDataTable(table('regular', [null])), false)
})
