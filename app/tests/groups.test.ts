// Tests of the Groups dialog's pure helpers (src/lib/groups.ts): the draft of a new or existing
// group, Group / Ungroup of selected values, the checks before OK and the `model.group.create` /
// `model.group.update` parameters. Run by `npm run check`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import {
  defaultGroupName,
  draftOf,
  draftProblem,
  groupBlocker,
  groupMenuLabel,
  groupParams,
  groupSelected,
  renameGroup,
  setGroupType,
  ungroupSelected,
  ungroupedValues,
  valueLabel,
  type GroupDraft,
} from '../src/lib/groups.ts'
import type { GroupGetOut } from '../src/lib/ops.gen.ts'
import { withGroupEntry, type HeaderMenuEntry } from '../src/lib/tableview.ts'

function get(over: Partial<GroupGetOut> = {}): GroupGetOut {
  return {
    columnId: 7,
    table: 'Products',
    name: 'Category',
    isGroup: false,
    sourceColumn: 'Category',
    sourceDataType: 'string',
    canBin: false,
    loaded: true,
    values: [null, 'Camping', 'Cycling', 'Hiking'],
    truncated: false,
    min: null,
    max: null,
    ...over,
  }
}

const listDraft = (): GroupDraft => draftOf(get(), ['Category'])

test('a new group of a text column is a list named "<column> (groups)", numbered when taken', () => {
  const d = listDraft()
  assert.equal(d.type, 'list')
  assert.equal(d.name, 'Category (groups)')
  assert.equal(defaultGroupName('Category', 'list', ['category (GROUPS)', 'Category (groups) 2']), 'Category (groups) 3')
})

test('a new group of a number or date column starts as bins of the suggested size', () => {
  const d = draftOf(get({ name: 'List Price', sourceColumn: 'List Price', sourceDataType: 'decimal', canBin: true, suggestedBinSize: 127.00000000001, suggestedUnit: 'number' }), [])
  assert.deepEqual([d.type, d.name, d.binType, d.binSize, d.unit], ['bins', 'List Price (bins)', 'size', '127', 'number'])
  const dates = draftOf(get({ sourceDataType: 'dateTime', canBin: true }), [])
  assert.equal(dates.unit, 'day', 'dates default to days without a suggestion')
  // Switching the type renames an untouched default name only.
  assert.equal(setGroupType(d, 'list', 'List Price', []).name, 'List Price (groups)')
  assert.equal(setGroupType({ ...d, name: 'Price band', nameEdited: true }, 'list', 'List Price', []).name, 'Price band')
})

test('an existing group reads back its definition', () => {
  const list = draftOf(
    get({ name: 'Outdoor', isGroup: true, definition: { kind: 'list', sourceColumn: 'Category', groups: [{ name: 'Trail', values: ['Camping', 'Hiking'] }], other: 'Rest' } }),
    [],
  )
  assert.deepEqual([list.name, list.type, list.includeOther, list.otherName, list.groups], ['Outdoor', 'list', true, 'Rest', [{ name: 'Trail', values: ['Camping', 'Hiking'] }]])
  const count = draftOf(get({ name: 'Price (bins)', isGroup: true, sourceDataType: 'int64', canBin: true, definition: { kind: 'bins', sourceColumn: 'Price', binSize: 15, unit: 'number', binCount: 4 } }), [])
  assert.deepEqual([count.type, count.binType, count.binCount, count.binSize], ['bins', 'count', '4', '15'])
})

test('Group makes "A & B" groups, adds to one chosen group and merges several', () => {
  let d = groupSelected(listDraft(), ['Camping', 'Hiking'], [])
  assert.deepEqual(d.groups, [{ name: 'Camping & Hiking', values: ['Camping', 'Hiking'] }])
  assert.deepEqual(ungroupedValues([null, 'Camping', 'Cycling', 'Hiking'], d.groups), [null, 'Cycling'])
  d = groupSelected(d, [null], [0])
  assert.deepEqual(d.groups, [{ name: 'Camping & Hiking', values: ['Camping', 'Hiking', null] }], 'joins the one chosen group')
  d = groupSelected(d, ['Cycling'], [])
  d = groupSelected(d, [], [1, 0])
  assert.deepEqual(d.groups, [{ name: 'Camping & Hiking & Cycling', values: ['Camping', 'Hiking', null, 'Cycling'] }])
  // A member taken into a new group leaves its old one, which keeps its place.
  d = groupSelected(listDraft(), ['Camping', 'Hiking'], [])
  d = groupSelected(d, ['Cycling'], [])
  d = groupSelected(d, ['Hiking'], [1])
  assert.deepEqual(d.groups, [
    { name: 'Camping & Hiking', values: ['Camping'] },
    { name: 'Cycling', values: ['Cycling', 'Hiking'] },
  ])
  assert.equal(groupSelected(d, [], [0]), d, 'nothing to group')
})

test('Ungroup removes members and dissolves groups; renamed groups keep their values', () => {
  let d = groupSelected(listDraft(), ['Camping', 'Hiking'], [])
  d = groupSelected(d, ['Cycling'], [])
  d = renameGroup(d, 0, 'Trail')
  assert.deepEqual(ungroupSelected(d, ['Hiking'], []).groups, [
    { name: 'Trail', values: ['Camping'] },
    { name: 'Cycling', values: ['Cycling'] },
  ])
  assert.deepEqual(ungroupSelected(d, ['Cycling'], [0]).groups, [], 'empty groups go')
})

test('OK checks the name, the groups and the bins', () => {
  const d = listDraft()
  assert.equal(draftProblem({ ...d, name: ' ' }, 'string', []), 'Enter a name for the group column.')
  assert.match(draftProblem(d, 'string', ['category (groups)']) ?? '', /already the name/)
  assert.match(draftProblem(d, 'string', []) ?? '', /at least one group/)
  const two = groupSelected(groupSelected(d, ['Camping'], []), ['Hiking'], [])
  assert.match(draftProblem(renameGroup(two, 1, 'camping'), 'string', []) ?? '', /Two groups are named/)
  assert.match(draftProblem({ ...two, includeOther: true, otherName: 'Hiking' }, 'string', []) ?? '', /names a group and the Other group/)
  assert.equal(draftProblem({ ...two, includeOther: true }, 'string', []), null)

  const bins: GroupDraft = { ...d, type: 'bins', binSize: '0' }
  assert.equal(draftProblem(bins, 'string', []), 'Only number and date columns have bins.')
  assert.equal(draftProblem(bins, 'int64', []), 'Enter a bin size greater than 0.')
  assert.equal(draftProblem({ ...bins, binSize: '2.5' }, 'double', []), null)
  assert.match(draftProblem({ ...bins, binSize: '1.5', unit: 'month' }, 'dateTime', []) ?? '', /whole-number size/)
  assert.equal(draftProblem({ ...bins, binSize: '1.5', unit: 'hour' }, 'dateTime', []), null)
  assert.match(draftProblem({ ...bins, binType: 'count', binCount: '2.5' }, 'int64', []) ?? '', /bin count from 1/)
})

test('OK sends the definition, and the name only when it changes', () => {
  const d = groupSelected(listDraft(), ['Camping', 'Hiking'], [])
  assert.deepEqual(groupParams({ ...d, includeOther: true }, 'string'), {
    name: 'Category (groups)',
    groups: [{ name: 'Camping & Hiking', values: ['Camping', 'Hiking'] }],
    other: 'Other',
  })
  assert.deepEqual(groupParams(d, 'string', 'Category (groups)'), { groups: d.groups, other: null })
  const bins: GroupDraft = { ...d, type: 'bins', binSize: ' 3 ', unit: 'month' }
  assert.deepEqual(groupParams(bins, 'dateTime', 'Category (groups)'), { binSize: 3, unit: 'month' })
  assert.deepEqual(groupParams(bins, 'int64', 'Category (groups)'), { binSize: 3 })
  assert.deepEqual(groupParams({ ...bins, binType: 'count', binCount: '4' }, 'int64', 'Category (groups)'), { binCount: 4 })
})

test('menus offer New group or Edit groups, and say why not', () => {
  const table = { name: 'Products', kind: 'import' } as never
  const column = { name: 'Category', kind: 'data', dataType: 'string', isGroup: false } as const
  assert.equal(groupMenuLabel(column), 'New group')
  assert.equal(groupMenuLabel({ isGroup: true }), 'Edit groups')
  assert.equal(groupBlocker(table, column, true), null)
  assert.match(groupBlocker(table, column, false) ?? '', /local model/)
  assert.match(groupBlocker(table, { ...column, dataType: 'binary' }, true) ?? '', /cannot be grouped/)
  assert.match(groupBlocker({ name: 'Remote', kind: 'remote' } as never, column, true) ?? '', /not available offline/)
})

test('values read as in the dialog', () => {
  assert.deepEqual([null, true, 12.5, '2018-01-01T00:00:00', '2018-01-01T06:30:00', 'East'].map(valueLabel), ['(Blank)', 'True', '12.5', '2018-01-01', '2018-01-01 06:30:00', 'East'])
})

test("the Table view's column menu shows New group / Edit groups after Sort by column", () => {
  const entries: HeaderMenuEntry[] = [
    { action: 'sortBy', label: 'Sort by column', icon: 'sortByColumn', enabled: true },
    { separator: true },
    { action: 'stats', label: 'Column statistics', icon: 'stats', enabled: true },
  ]
  assert.equal(withGroupEntry(entries, null), entries)
  const labels = (e: HeaderMenuEntry[]) => e.map((x) => (x.separator ? '—' : x.label))
  assert.deepEqual(labels(withGroupEntry(entries, { label: 'New group' })), ['Sort by column', 'New group', '—', 'Column statistics'])
  const blocked = withGroupEntry(entries, { label: 'Edit groups', enabled: false, title: 'Read-only' })[1]
  assert.ok(!blocked.separator)
  assert.deepEqual([blocked.action, blocked.enabled, blocked.title], ['group', false, 'Read-only'])
  assert.deepEqual(labels(withGroupEntry(entries.slice(2), { label: 'New group' })), ['Column statistics', 'New group'])
})
