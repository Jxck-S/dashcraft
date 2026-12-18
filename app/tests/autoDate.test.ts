// Tests of the auto date/time helpers (src/lib/autoDate.ts): when the Options dialog's option can be
// changed, the status line after `model.autoDateTime.set` and the Data pane's date hierarchy tooltip.
// Run by `npm run check`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { autoDateBlocker, autoDateMessage, variationTooltip } from '../src/lib/autoDate.ts'

test('the option needs an editable document', () => {
  assert.equal(autoDateBlocker(false, false), 'Open a file to set its auto date/time option.')
  assert.equal(autoDateBlocker(true, false), 'This document cannot be edited: it has no local model.')
  assert.equal(autoDateBlocker(true, true), null)
})

test('the status line counts the date hierarchies created or removed', () => {
  const column = (column: string) => ({ table: 'Orders', column })
  assert.equal(autoDateMessage({ changed: false, enabled: true }), 'Auto date/time is already on.')
  assert.equal(autoDateMessage({ changed: false, enabled: false }), 'Auto date/time is already off.')
  assert.equal(autoDateMessage({ changed: true, enabled: true, columns: [column('OrderDate')] }), 'Auto date/time on: a date hierarchy for 1 date column.')
  assert.equal(autoDateMessage({ changed: true, enabled: true, columns: [column('OrderDate'), column('ShipDate')] }), 'Auto date/time on: a date hierarchy for 2 date columns.')
  assert.equal(autoDateMessage({ changed: true, enabled: true, columns: [] }), 'Auto date/time on: no date column needs a date hierarchy.')
  const removed = ['DateTableTemplate_1', 'LocalDateTable_2', 'LocalDateTable_3']
  assert.equal(autoDateMessage({ changed: true, enabled: false, removedTables: removed }), 'Auto date/time off: 2 date hierarchies removed.')
  assert.equal(autoDateMessage({ changed: true, enabled: false, removedTables: removed.slice(0, 2) }), 'Auto date/time off: 1 date hierarchy removed.')
})

test('a date column with a variation shows its hierarchy and levels', () => {
  const levels = ['Year', 'Quarter', 'Month', 'Day'].map((name, i) => ({ id: 10 + i, name, column: name }))
  const variation = { name: 'Variation', table: 'LocalDateTable_1', hierarchy: { id: 9, name: 'Date Hierarchy', hidden: false, description: null, displayFolder: null, levels } }
  assert.equal(variationTooltip({ name: 'OrderDate', variation }), 'Date Hierarchy of OrderDate (auto date/time): Year › Quarter › Month › Day')
  assert.equal(variationTooltip({ name: 'Amount', variation: null }), null)
})
