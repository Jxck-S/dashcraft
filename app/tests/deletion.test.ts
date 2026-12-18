// Tests of the shared delete confirmation (src/lib/deletion.ts) and the Problems tab helpers
// (src/lib/problems.ts): dependents grouped by kind, the question and headings per object kind,
// the cascade's removed list, lint findings ordered by severity and the debounce. Run by
// `npm run check`.

import assert from 'node:assert/strict'
import { mock, test } from 'node:test'
import { columnDeleteBlocker, deleteKind, deleteQuestion, deletionLines, dependentsHeading, groupDependents, propertyLabel, relationshipName, removedHeading, type DeletionCheck } from '../src/lib/deletion.ts'
import { debounce, problemsLabel, problemsSummary, toProblems } from '../src/lib/problems.ts'

const dep = (kind: string, location: string, property = 'expression') => ({ kind, location, property })

test('dependents are grouped by kind in a fixed order, unknown kinds last', () => {
  const groups = groupDependents([
    dep('visual', "visual 'v1' (card) on page 'Overview' of report 'Sales'", 'fields'),
    dep('measure', "measure 'Orders'[Margin]"),
    dep('mystery', 'somewhere', 'x'),
    dep('measure', "measure 'Orders'[Cost]"),
    dep('sortBy', "calculated column 'Date'[Month]", 'sortByColumn'),
  ])
  assert.deepEqual(
    groups.map((g) => [g.label, g.items.map((i) => i.location)]),
    [
      ['Measures', ["measure 'Orders'[Margin]", "measure 'Orders'[Cost]"]],
      ['Sort by column', ["calculated column 'Date'[Month]"]],
      ['Visuals', ["visual 'v1' (card) on page 'Overview' of report 'Sales'"]],
      ['Other', ['somewhere']],
    ],
  )
  assert.deepEqual(groupDependents([]), [])
})

test('the question names the object and its table', () => {
  assert.equal(deleteQuestion({ kind: 'column', name: 'Line Cost', table: 'Orders' }), "Delete the column 'Line Cost' from 'Orders'? You can undo it.")
  assert.equal(deleteQuestion({ kind: 'table', name: 'Stores', table: 'Stores' }), "Delete the table 'Stores'? You can undo it.")
  const name = relationshipName({ table: 'Orders', column: 'Product ID' }, { table: 'Products', column: 'Product ID' })
  assert.equal(deleteQuestion({ kind: 'relationship', name, table: null }), "Delete the relationship 'Orders'[Product ID] → 'Products'[Product ID]? You can undo it.")
})

test('the headings say what breaks and what goes with it', () => {
  assert.equal(dependentsHeading({ kind: 'measure', dependents: [] }), 'Nothing in the model or the reports refers to it.')
  assert.equal(dependentsHeading({ kind: 'measure', dependents: [dep('measure', 'm')] }), 'This refers to it and will break:')
  assert.equal(dependentsHeading({ kind: 'relationship', dependents: [dep('visual', 'a', 'filterPath'), dep('visual', 'b', 'filterPath')] }), 'These 2 visuals use the filter path the relationship makes:')
  assert.equal(dependentsHeading({ kind: 'relationship', dependents: [dep('measure', 'm'), dep('visual', 'b', 'filterPath')] }), 'These 2 refer to it and will break:')
  assert.equal(removedHeading({ kind: 'column', removed: [] }), null)
  assert.equal(removedHeading({ kind: 'column', removed: ['x'] }), 'Deleting it also removes what uses it in the model:')
  assert.equal(removedHeading({ kind: 'table', removed: ['x'] }), 'Deleting it also removes:')
  assert.equal(propertyLabel('filterPath'), 'loses its filter path')
  assert.equal(propertyLabel('somethingNew'), 'somethingNew')
})

test('the dialog text lists removed items and caps each group', () => {
  const check: DeletionCheck = {
    kind: 'column',
    id: 7,
    name: 'Month Index',
    table: 'Date',
    dependents: [dep('measure', 'm0'), dep('measure', 'm1'), dep('measure', 'm2'), dep('visual', 'v', 'fields')],
    removed: ["level 'Date'[Fiscal].[Period]", "sort by column of 'Date'[Month]"],
    warnings: ['Ambiguous name'],
    cascade: true,
  }
  assert.deepEqual(deletionLines(check, 2), [
    "Delete the column 'Month Index' from 'Date'? You can undo it.",
    'Deleting it also removes what uses it in the model:',
    "• level 'Date'[Fiscal].[Period]",
    "• sort by column of 'Date'[Month]",
    'These 4 refer to it and will break:',
    'Measures (3)',
    '• m0 (expression)',
    '• m1 (expression)',
    '… and 1 more',
    'Visuals (1)',
    '• v (fields)',
    'Note: Ambiguous name',
  ])
})

test('only model objects with a delete command can be deleted', () => {
  assert.equal(deleteKind('measure'), 'measure')
  assert.equal(deleteKind('relationship'), 'relationship')
  assert.equal(deleteKind('level'), null)
  assert.equal(deleteKind('visual'), null)
  assert.equal(columnDeleteBlocker({ kind: 'calculated' }), null)
  assert.match(columnDeleteBlocker({ kind: 'data' }) ?? '', /only calculated columns can be deleted/)
  assert.match(columnDeleteBlocker({ kind: 'calculatedTableColumn' }) ?? '', /expression/)
  assert.ok(columnDeleteBlocker({ kind: 'rowNumber' }))
})

test('lint findings become problems, errors first', () => {
  const problems = toProblems([
    { rule: 'LINT023', severity: 'info', message: 'hidden', object: 3 },
    { rule: 'LINT007', severity: 'error', message: 'broken', origin: { path: 'tables/Orders.tmdl', line: 12 }, suggestion: 'fix it' },
    { rule: 'LINT010', severity: 'warning', message: 'types' },
    { rule: 'LINT021', severity: 'error', message: 'ambiguous' },
  ])
  assert.deepEqual(
    problems.map((p) => [p.rule, p.severity, p.origin, p.objectId, p.suggestion]),
    [
      ['LINT007', 'error', 'tables/Orders.tmdl:12', null, 'fix it'],
      ['LINT021', 'error', null, null, null],
      ['LINT010', 'warning', null, null, null],
      ['LINT023', 'info', null, 3, null],
    ],
  )
  assert.equal(problemsLabel(problems), 'Problems (4)')
  assert.equal(problemsLabel([]), 'Problems')
  assert.equal(problemsSummary(problems), '2 errors, 1 warning, 1 note')
  assert.equal(problemsSummary([]), 'No problems')
})

test('a burst of edits lints once, after the delay', () => {
  mock.timers.enable({ apis: ['setTimeout'] })
  try {
    let runs = 0
    const lint = debounce(() => (runs += 1), 400)
    lint.schedule()
    mock.timers.tick(300)
    lint.schedule()
    mock.timers.tick(300)
    assert.equal(runs, 0)
    mock.timers.tick(100)
    assert.equal(runs, 1)
    lint.schedule()
    lint.cancel()
    mock.timers.tick(1000)
    assert.equal(runs, 1)
  } finally {
    mock.timers.reset()
  }
})
