// Tests of the modal-dialog focus rules (src/lib/focus.ts): where Tab and Shift+Tab go at the
// edges of a dialog, and how a list keeps its selection while an edit applies. Run by `npm run check`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { keepRadio, sameSelection, wrapFocus, type RadioLike } from '../src/lib/focus.ts'

test('Tab and Shift+Tab wrap at the edges of a modal and stay with the browser inside it', () => {
  const items = ['Back', 'Home', 'Close']
  assert.equal(wrapFocus(items, 'Close', false), 'Back')
  assert.equal(wrapFocus(items, 'Back', true), 'Close')
  assert.equal(wrapFocus(items, 'Back', false), null)
  assert.equal(wrapFocus(items, 'Home', true), null)
})

test('from the dialog itself or from outside, Tab enters at the first control and Shift+Tab at the last', () => {
  const items = ['Back', 'Home', 'Close']
  assert.equal(wrapFocus(items, null, false), 'Back')
  assert.equal(wrapFocus(items, 'File button behind', false), 'Back')
  assert.equal(wrapFocus(items, 'File button behind', true), 'Close')
  assert.equal(wrapFocus(['Only'], 'Only', false), 'Only')
  assert.equal(wrapFocus([], null, false), null)
})

/** A radio group of stand-in inputs: enough of the DOM for `keepRadio`. */
function radioGroup(values: string[], name = 'role') {
  const doc = { activeElement: null as unknown }
  const group = { querySelectorAll: () => radios }
  const radios = values.map((value) => {
    const radio = {
      name,
      value,
      checked: false,
      ownerDocument: doc,
      closest: () => group,
      focus: () => {
        doc.activeElement = radio
      },
    }
    return radio
  })
  return { doc, radios, input: (i: number): RadioLike => radios[i] }
}

test('a radio clicked while an edit applies goes back to the selection the edit started on, with the focus', () => {
  // Arrow keys and clicks move the check and the focus before the change handler runs.
  const { doc, radios, input } = radioGroup(['Sales Managers', 'Customer Privacy', 'Region West'])
  radios[1].checked = true
  doc.activeElement = radios[1]
  keepRadio(input(1), 'Region West')
  assert.deepEqual(radios.map((r) => r.checked), [false, false, true])
  assert.equal(doc.activeElement, radios[2])
})

test('keepRadio leaves the focus alone when it was elsewhere and only unchecks when nothing was selected', () => {
  const { doc, radios, input } = radioGroup(['Customers', 'Sales'], 'role-table')
  const field = {}
  doc.activeElement = field
  radios[1].checked = true
  keepRadio(input(1), 'Customers')
  assert.deepEqual(radios.map((r) => r.checked), [true, false])
  assert.equal(doc.activeElement, field)
  radios[0].checked = false
  radios[1].checked = true
  keepRadio(input(1), null)
  assert.deepEqual(radios.map((r) => r.checked), [false, false])
})

test('an edit follows its result only while the list still selects what the edit started on', () => {
  assert.ok(sameSelection('Sales Managers', 'sales managers'))
  assert.ok(sameSelection(null, null))
  assert.ok(!sameSelection('Sales Managers', 'Customer Privacy'))
  assert.ok(!sameSelection('Sales Managers', null))
  assert.ok(!sameSelection(null, 'Sales Managers'))
})
