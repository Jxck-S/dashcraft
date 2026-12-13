import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  applyMoveDelta,
  applyResizeDelta,
  buildWellRows,
  headerShown,
  keyboardEdit,
  nextVisualPlacement,
  nudgeDeltaForKey,
  rovingGridIndex,
} from '../src/lib/canvasEdit.ts'

test('applyMoveDelta clamps to page bounds and rounds coordinates', () => {
  const page = { width: 1280, height: 720 }
  const rect = { x: 100, y: 80, width: 200, height: 150 }
  assert.deepEqual(applyMoveDelta(rect, 24.4, -15.6, page), { x: 124, y: 64, width: 200, height: 150 })
  assert.deepEqual(applyMoveDelta(rect, -500, -500, page), { x: 0, y: 0, width: 200, height: 150 })
  assert.deepEqual(applyMoveDelta(rect, 2000, 2000, page), { x: 1080, y: 570, width: 200, height: 150 })
})

test('applyResizeDelta enforces minimum size across all handles', () => {
  const page = { width: 1280, height: 720 }
  const rect = { x: 100, y: 100, width: 200, height: 150 }
  assert.deepEqual(applyResizeDelta(rect, 'nw', 250, 200, page), { x: 276, y: 226, width: 24, height: 24 })
  assert.deepEqual(applyResizeDelta(rect, 'se', 50, -30, page), { x: 100, y: 100, width: 250, height: 120 })
  assert.deepEqual(applyResizeDelta(rect, 'e', 5000, 0, page), { x: 100, y: 100, width: 1180, height: 150 })
  assert.deepEqual(applyResizeDelta(rect, 'n', 0, -50, page), { x: 100, y: 50, width: 200, height: 200 })
})

test('nudgeDeltaForKey distinguishes 1px and 10px steps', () => {
  assert.deepEqual(nudgeDeltaForKey('ArrowLeft', false), { dx: -1, dy: 0 })
  assert.deepEqual(nudgeDeltaForKey('ArrowDown', true), { dx: 0, dy: 10 })
  assert.equal(nudgeDeltaForKey('Enter', false), null)
})

test('nextVisualPlacement staggers new visuals inside page bounds', () => {
  assert.deepEqual(nextVisualPlacement({ width: 1280, height: 720, count: 0 }), {
    x: 24,
    y: 24,
    width: 360,
    height: 240,
  })
  assert.deepEqual(nextVisualPlacement({ width: 400, height: 260, count: 5 }), {
    x: 40,
    y: 20,
    width: 360,
    height: 240,
  })
})

test('buildWellRows indexes role items for remove and move actions', () => {
  const fields = [
    { role: 'Category', kind: 'column', displayName: 'Region' },
    { role: 'Y', kind: 'measure', displayName: 'Revenue' },
    { role: 'Y', kind: 'measure', displayName: 'Cost' },
  ]
  const specs = [
    { role: 'Category', displayName: 'Axis', maxFields: 16, acceptsMeasures: false },
    { role: 'Series', displayName: 'Legend', maxFields: 1, acceptsMeasures: false },
    { role: 'Y', displayName: 'Values', maxFields: 32, acceptsMeasures: true },
  ]
  const rows = buildWellRows(fields, specs)
  assert.deepEqual(
    rows.map((r) => [r.role, r.displayName, r.items.map((i) => i.roleIndex)]),
    [
      ['Category', 'Axis', [0]],
      ['Series', 'Legend', []],
      ['Y', 'Values', [0, 1]],
    ],
  )
})

test('rovingGridIndex handles 2D gallery arrow and boundary navigation', () => {
  assert.equal(rovingGridIndex('ArrowRight', 5, 14, 6), 6)
  assert.equal(rovingGridIndex('ArrowRight', 13, 14, 6), 0)
  assert.equal(rovingGridIndex('ArrowLeft', 0, 14, 6), 13)
  assert.equal(rovingGridIndex('ArrowDown', 2, 14, 6), 8)
  assert.equal(rovingGridIndex('ArrowDown', 10, 14, 6), 10)
  assert.equal(rovingGridIndex('ArrowUp', 8, 14, 6), 2)
  assert.equal(rovingGridIndex('Home', 9, 14, 6), 0)
  assert.equal(rovingGridIndex('End', 2, 14, 6), 13)
  assert.equal(rovingGridIndex('Enter', 2, 14, 6), null)
})

test('keyboardEdit moves with arrows and resizes with Alt+arrows inside the page', () => {
  const page = { width: 1280, height: 720 }
  const rect = { x: 100, y: 100, width: 200, height: 150 }
  const plain = { shiftKey: false, altKey: false }
  assert.deepEqual(keyboardEdit('ArrowRight', plain, rect, page), { kind: 'move', rect: { x: 101, y: 100, width: 200, height: 150 } })
  assert.deepEqual(keyboardEdit('ArrowDown', { shiftKey: true, altKey: true }, rect, page), {
    kind: 'resize',
    rect: { x: 100, y: 100, width: 200, height: 160 },
  })
  assert.deepEqual(keyboardEdit('ArrowLeft', { shiftKey: false, altKey: true }, rect, page), {
    kind: 'resize',
    rect: { x: 100, y: 100, width: 199, height: 150 },
  })
  // Already at the edge or the minimum size: nothing to do.
  assert.equal(keyboardEdit('ArrowUp', plain, { ...rect, y: 0 }, page), null)
  assert.equal(keyboardEdit('ArrowLeft', { shiftKey: false, altKey: true }, { ...rect, width: 24 }, page), null)
  assert.equal(keyboardEdit('Tab', plain, rect, page), null)
})

test('headerShown hides a header turned off in reading view only', () => {
  assert.equal(headerShown({ show: true }, false), true)
  assert.equal(headerShown({ show: false }, false), false)
  assert.equal(headerShown({ show: false }, true), true)
  assert.equal(headerShown(null, false), true)
})