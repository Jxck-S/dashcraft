// Tests of the calculation group editor's pure helpers (src/lib/calcGroups.ts): new item names,
// moves, formula bar patches, the Precedence field and selection expression changes. Run by
// `npm run check`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { calcGroupBlocker, itemFormulaLabel, itemFormulaPatch, moveIndex, nextItemName, orderedItems, parsePrecedence, selectionChange } from '../src/lib/calcGroups.ts'

const items = (...names: string[]) => names.map((name) => ({ name }))

test('calculation group needs an editable model', () => {
  assert.equal(calcGroupBlocker(true), null)
  assert.match(calcGroupBlocker(false) ?? '', /local model/)
})

test('a new item takes the first free Desktop name', () => {
  assert.equal(nextItemName([]), 'Calculation item')
  assert.equal(nextItemName(items('calculation ITEM', 'Calculation item 2')), 'Calculation item 3')
  assert.equal(nextItemName(items('YTD')), 'Calculation item')
})

test('items move one step and stop at the edges', () => {
  const list = items('Current', 'YTD', 'PY')
  assert.equal(moveIndex(list, 'YTD', -1), 0)
  assert.equal(moveIndex(list, 'YTD', 1), 2)
  assert.equal(moveIndex(list, 'Current', -1), null)
  assert.equal(moveIndex(list, 'PY', 1), null)
  assert.equal(moveIndex(list, 'Missing', 1), null)
})

test('items show and move in ordinal order, not list order', () => {
  const list = [
    { name: 'Current', ordinal: 0 },
    { name: 'YTD', ordinal: 2 },
    { name: 'Loose' },
    { name: 'PY', ordinal: 1 },
  ]
  assert.deepEqual(orderedItems(list).map((i) => i.name), ['Current', 'PY', 'YTD', 'Loose'])
  assert.equal(moveIndex(list, 'PY', 1), 2)
  assert.equal(moveIndex(list, 'YTD', -1), 1)
  assert.equal(moveIndex(list, 'Loose', 1), null)
})

test('the formula bar changes only what differs', () => {
  const item = { name: 'YTD', expression: 'CALCULATE(SELECTEDMEASURE(), DATESYTD(Dates[Date]))' }
  assert.deepEqual(itemFormulaPatch(item, 'YTD', item.expression), {})
  const renamed = itemFormulaPatch(item, 'Year to date', item.expression)
  assert.deepEqual(renamed, { name: 'Year to date' })
  assert.equal(itemFormulaLabel('YTD', renamed), "Rename calculation item 'YTD'")
  const both = itemFormulaPatch(item, 'Year to date', 'SELECTEDMEASURE()')
  assert.deepEqual(both, { name: 'Year to date', expression: 'SELECTEDMEASURE()' })
  assert.equal(itemFormulaLabel('YTD', both), "Edit calculation item 'YTD'")
})

test('precedence is a whole number from 0', () => {
  assert.deepEqual(parsePrecedence(' 20 '), { ok: true, value: 20 })
  assert.deepEqual(parsePrecedence('0'), { ok: true, value: 0 })
  assert.equal(parsePrecedence('-1').ok, false)
  assert.equal(parsePrecedence('1.5').ok, false)
  assert.equal(parsePrecedence('').ok, false)
  assert.equal(parsePrecedence('99999999999999999999').ok, false)
})

test('selection expressions are set, given a format string and cleared', () => {
  assert.deepEqual(selectionChange(null, 'expression', ''), { ok: true, value: null })
  assert.equal(selectionChange(null, 'formatStringDefinition', '"0%"').ok, false)
  assert.deepEqual(selectionChange(null, 'formatStringDefinition', ''), { ok: true, value: null })
  const set = selectionChange(null, 'expression', 'BLANK()')
  assert.deepEqual(set, { ok: true, value: { expression: 'BLANK()' } })
  const formatted = selectionChange({ expression: 'BLANK()' }, 'formatStringDefinition', '"0%"')
  assert.deepEqual(formatted, { ok: true, value: { expression: 'BLANK()', formatStringDefinition: '"0%"' } })
  const kept = selectionChange({ expression: 'BLANK()', formatStringDefinition: '"0%"' }, 'expression', 'SELECTEDMEASURE()')
  assert.deepEqual(kept, { ok: true, value: { expression: 'SELECTEDMEASURE()', formatStringDefinition: '"0%"' } })
  assert.deepEqual(selectionChange({ expression: 'BLANK()', formatStringDefinition: '"0%"' }, 'formatStringDefinition', ' '), { ok: true, value: { expression: 'BLANK()' } })
  assert.deepEqual(selectionChange({ expression: 'BLANK()', formatStringDefinition: '"0%"' }, 'expression', ''), { ok: true, value: null })
})
