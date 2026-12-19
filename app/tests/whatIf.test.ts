// Tests of the numeric range parameter dialog's pure helpers (src/lib/whatIf.ts) and of the
// single value slider's stepping (src/lib/slicerRange.ts). Run by `npm run check`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { snap, step, valueAt } from '../src/lib/slicerRange.ts'
import { checkDraft, countNote, newDraft, nextWhatIfName, parseNumber, valueCount, whatIfBlocker, type WhatIfDraft } from '../src/lib/whatIf.ts'

const draft = (over: Partial<WhatIfDraft> = {}): WhatIfDraft => ({ ...newDraft([]), ...over })
const problem = (d: WhatIfDraft, tables: string[] = [], measures: string[] = []) => {
  const r = checkDraft(d, tables, measures)
  return 'problem' in r ? r.problem : null
}

test('the default name skips tables and Value measures already there', () => {
  assert.equal(nextWhatIfName([]), 'Parameter')
  assert.equal(nextWhatIfName(['parameter']), 'Parameter 2')
  assert.equal(nextWhatIfName(['Sales'], ['Parameter Value', 'Parameter 2 value']), 'Parameter 3')
  assert.deepEqual(newDraft(['Parameter']), {
    name: 'Parameter 2',
    dataType: 'whole',
    minimum: '0',
    maximum: '20',
    increment: '1',
    default: '',
    addSlicer: true,
  })
  assert.equal(whatIfBlocker(true), null)
  assert.match(whatIfBlocker(false) ?? '', /local model/)
})

test('typed numbers parse, blanks are undefined and text is refused', () => {
  assert.equal(parseNumber(' 1,000.5 '), 1000.5)
  assert.equal(parseNumber('-.25'), -0.25)
  assert.equal(parseNumber('1e3'), 1000)
  assert.equal(parseNumber('  '), undefined)
  assert.equal(parseNumber('ten'), null)
  assert.equal(parseNumber('1.2.3'), null)
})

test('a valid draft becomes create parameters with its value count', () => {
  const r = checkDraft(draft({ name: ' Discount ', maximum: '50', increment: '5', default: '10' }), ['Sales'])
  assert.deepEqual(r, {
    params: { name: 'Discount', dataType: 'whole', minimum: 0, maximum: 50, increment: 5, default: 10, addSlicer: true },
    count: 11,
  })
  const d = checkDraft(draft({ dataType: 'decimal', minimum: '0', maximum: '1', increment: '0.1', addSlicer: false }), [])
  assert.ok('params' in d)
  assert.equal(d.params.default, null)
  assert.equal(d.count, 11)
  assert.equal(valueCount(0, 10, 3), 4)
})

test('OK is refused with the reason', () => {
  assert.match(problem(draft({ name: '  ' })) ?? '', /Enter a name/)
  assert.match(problem(draft({ name: 'sales' }), ['Sales']) ?? '', /already has a table 'sales'/)
  assert.match(problem(draft({ name: 'Rate' }), [], ['Rate Value']) ?? '', /already has a measure 'Rate Value'/)
  assert.match(problem(draft({ minimum: 'x' })) ?? '', /number for Minimum/)
  assert.match(problem(draft({ increment: '' })) ?? '', /number for Increment/)
  assert.match(problem(draft({ default: 'abc' })) ?? '', /Default is not a number/)
  assert.match(problem(draft({ minimum: '30' })) ?? '', /minimum is greater than the maximum/)
  assert.match(problem(draft({ increment: '0' })) ?? '', /greater than 0/)
  assert.match(problem(draft({ increment: '-1' })) ?? '', /greater than 0/)
  assert.match(problem(draft({ default: '21' })) ?? '', /outside the range/)
  assert.match(problem(draft({ increment: '0.5' })) ?? '', /whole numbers only/)
  assert.match(problem(draft({ dataType: 'fixed', increment: '0.00001' })) ?? '', /four decimals/)
  assert.match(problem(draft({ maximum: '1e16' })) ?? '', /between -1E15 and 1E15/)
  assert.match(problem(draft({ maximum: '200000' })) ?? '', /200,001 values: at most 100,000/)
  assert.equal(problem(draft({ maximum: '100000', increment: '1', minimum: '1' })), null)
})

test('more values than Desktop slices get a note', () => {
  assert.equal(countNote(1000), null)
  assert.match(countNote(1001) ?? '', /1,001 values: .*at most 1,000/)
})

test('a single value slider snaps to its step', () => {
  const track = { x: 100, y: 0, width: 200, height: 4 }
  const range = { track, min: 0, max: 10, integer: false, isDate: false, step: 3 }
  assert.equal(snap(range, 4.4), 3)
  assert.equal(snap(range, 5), 6)
  assert.equal(snap(range, 10), 9)
  assert.equal(snap(range, -4), 0)
  assert.equal(snap({ ...range, step: undefined }, 4.4), 4.4)
  assert.equal(snap({ ...range, min: 0, max: 1, step: 0.1 }, 0.33), 0.3)
  assert.equal(snap({ ...range, min: 1e12, max: 1e12 + 20, step: 1 }, 1e12 + 7), 1e12 + 7)
  assert.equal(snap({ ...range, min: 0, max: 2e6, step: 0.000001 }, 1234567.123456), 1234567.123456)
  assert.equal(snap({ ...range, min: 0, max: 1, step: 1e-7 }, 0.12345674), 0.1234567)
  assert.equal(valueAt(range, 200), 6)
  assert.equal(valueAt(range, 300), 9)
  assert.equal(step(range), 3)
})
