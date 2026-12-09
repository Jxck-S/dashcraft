import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { MPreviewOut } from '../src/lib/ops.gen.ts'
import {
  buildCellErrorLookup,
  cellErrorAt,
  formatPreviewCell,
  previewStatusText,
  shouldAutoPreview,
} from '../src/lib/powerQuery.ts'

test('formatPreviewCell handles nulls, booleans, numbers and text', () => {
  assert.equal(formatPreviewCell(null), '')
  assert.equal(formatPreviewCell(undefined), '')
  assert.equal(formatPreviewCell(true), 'TRUE')
  assert.equal(formatPreviewCell(false), 'FALSE')
  assert.equal(formatPreviewCell(42.5), '42.5')
  assert.equal(formatPreviewCell('#infinity'), '#infinity')
})

test('cell error lookup indexes by exact row and column without collisions', () => {
  const map = buildCellErrorLookup([
    { row: 0, column: 'Amount', reason: 'DataFormat.Error', message: "Invalid cell value '#DIV/0!'" },
    { row: 2, column: 'Qty', reason: 'Expression.Error', message: 'Type mismatch' },
  ])
  assert.equal(cellErrorAt(map, 0, 'Amount')?.reason, 'DataFormat.Error')
  assert.equal(cellErrorAt(map, 2, 'Qty')?.message, 'Type mismatch')
  assert.equal(cellErrorAt(map, 1, 'Amount'), undefined)
  assert.equal(cellErrorAt(map, 0, 'Qty'), undefined)
})

test('shouldAutoPreview triggers only for non-empty M queries', () => {
  assert.equal(shouldAutoPreview('m', 'let x = 1 in x'), true)
  assert.equal(shouldAutoPreview('m', '   \n '), false)
  assert.equal(shouldAutoPreview('dax', 'SUM(Sales[Amount])'), false)
})

test('previewStatusText formats truncated tables, cell errors, lists and records', () => {
  const truncatedTable: MPreviewOut = {
    stepIndex: 0,
    stepName: 'Source',
    formula: 'Orders',
    steps: [{ index: 0, name: 'Source', formula: 'Orders' }],
    resultKind: 'table',
    columns: [
      { name: 'A', mType: 'text' },
      { name: 'B', mType: 'number' },
    ],
    rows: [['x', null]],
    totalRows: 250,
    truncated: true,
    cellErrors: [{ row: 0, column: 'B', reason: 'DataFormat.Error', message: 'bad' }],
  }
  assert.equal(previewStatusText(truncatedTable), 'Showing 1 of 250 rows × 2 cols · 1 cell error')

  const listPreview: MPreviewOut = {
    stepIndex: 0,
    stepName: 'Items',
    formula: '{1, 2}',
    steps: [{ index: 0, name: 'Items', formula: '{1, 2}' }],
    resultKind: 'list',
    truncated: false,
    items: ['1', '2'],
  }
  assert.equal(previewStatusText(listPreview), '2 items')
})
