// Tests of the Manage roles dialog's pure helpers (src/lib/roles.ts): new role names, name
// checks, members as text and the rule builder's `security.role.setTablePermission` rules. Run by
// `npm run check`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import { arity, filterOf, formatMembers, membersChanged, nextRoleName, parseMembers, roleNameError, rolesBlocker, ruleParams } from '../src/lib/roles.ts'

const roles = (...names: string[]) => names.map((name) => ({ name }))
const columns = [
  { name: 'Region', dataType: 'string' },
  { name: 'StoreKey', dataType: 'int64' },
  { name: 'Open', dataType: 'boolean' },
]

test('manage roles needs an editable model', () => {
  assert.equal(rolesBlocker(true), null)
  assert.match(rolesBlocker(false) ?? '', /local model/)
})

test('a new role takes the first free Untitled name', () => {
  assert.equal(nextRoleName([]), 'Untitled')
  assert.equal(nextRoleName(roles('Region West')), 'Untitled')
  assert.equal(nextRoleName(roles('untitled', 'Untitled 2')), 'Untitled 3')
})

test('role names must be non-empty and unique, ignoring case', () => {
  const existing = roles('Region West', 'Store Manager')
  assert.equal(roleNameError('Region East', existing, null), null)
  assert.match(roleNameError('  ', existing, null) ?? '', /Enter a role name/)
  assert.match(roleNameError('region west', existing, null) ?? '', /already exists/)
  assert.match(roleNameError(' Store Manager ', existing, 'Region West') ?? '', /already exists/)
  // Renaming a role to another spelling of its own name is allowed.
  assert.equal(roleNameError('REGION WEST', existing, 'Region West'), null)
})

test('members are parsed from lines, commas and semicolons', () => {
  assert.deepEqual(parseMembers(' a@contoso.com\r\nB@contoso.com, c@contoso.com;;\n\nA@CONTOSO.COM '), ['a@contoso.com', 'B@contoso.com', 'c@contoso.com'])
  assert.deepEqual(parseMembers(''), [])
  assert.equal(formatMembers(['a', 'b']), 'a\nb')
  assert.equal(membersChanged('a\nb\n', ['a', 'b']), false)
  assert.equal(membersChanged('b\na', ['a', 'b']), true)
  assert.equal(membersChanged('', []), false)
})

test('rules become typed values for their column', () => {
  assert.deepEqual(ruleParams([{ column: 'Region', operator: 'equals', value: 'West' }], columns), {
    rules: [{ column: 'Region', operator: 'equals', values: ['West'] }],
  })
  assert.deepEqual(
    ruleParams(
      [
        { column: 'StoreKey', operator: 'in', value: '1, 2,,3' },
        { column: 'Open', operator: 'equals', value: 'TRUE' },
        { column: 'Region', operator: 'isBlank', value: 'ignored' },
      ],
      columns,
    ),
    {
      rules: [
        { column: 'StoreKey', operator: 'in', values: [1, 2, 3] },
        { column: 'Open', operator: 'equals', values: [true] },
        { column: 'Region', operator: 'isBlank', values: [] },
      ],
    },
  )
  // Text values keep their spaces.
  assert.deepEqual(ruleParams([{ column: 'Region', operator: 'contains', value: ' st ' }], columns), {
    rules: [{ column: 'Region', operator: 'contains', values: [' st '] }],
  })
})

test('date rules send ISO text and contains sends text', () => {
  const withDate = [...columns, { name: 'Opened', dataType: 'dateTime' }]
  assert.deepEqual(ruleParams([{ column: 'Opened', operator: 'greaterThan', value: ' 2024-01-01 ' }], withDate), {
    rules: [{ column: 'Opened', operator: 'greaterThan', values: ['2024-01-01'] }],
  })
  assert.deepEqual(ruleParams([{ column: 'Opened', operator: 'in', value: '2024-01-01, 2024-06-30T12:30' }], withDate), {
    rules: [{ column: 'Opened', operator: 'in', values: ['2024-01-01', '2024-06-30T12:30'] }],
  })
  assert.deepEqual(ruleParams([{ column: 'Opened', operator: 'equals', value: '1/2/2024' }], withDate), {
    error: "'1/2/2024' is not a date (YYYY-MM-DD)",
  })
  assert.deepEqual(ruleParams([{ column: 'StoreKey', operator: 'contains', value: '12' }], withDate), {
    rules: [{ column: 'StoreKey', operator: 'contains', values: ['12'] }],
  })
})

test('rules report the first problem', () => {
  assert.deepEqual(ruleParams([], columns), { error: 'Add a rule' })
  assert.deepEqual(ruleParams([{ column: 'Missing', operator: 'equals', value: 'x' }], columns), { error: 'Choose a column' })
  assert.deepEqual(ruleParams([{ column: 'StoreKey', operator: 'in', value: ' , ' }], columns), { error: 'Enter a value' })
  assert.deepEqual(
    ruleParams(
      [
        { column: 'Region', operator: 'equals', value: 'West' },
        { column: 'StoreKey', operator: 'greaterThan', value: 'ten' },
      ],
      columns,
    ),
    { error: "'ten' is not a number (rule 2)" },
  )
  assert.deepEqual(ruleParams([{ column: 'Open', operator: 'equals', value: 'yes' }], columns), { error: "'yes' is not TRUE or FALSE" })
  assert.equal(arity('isNotBlank'), 0)
  assert.equal(arity('notIn'), 'many')
})

test('a role filter is looked up by table, ignoring case', () => {
  const role = { tablePermissions: [{ table: 'Stores', filterExpression: '[Region] = "West"' }, { table: 'Sales' }] }
  assert.equal(filterOf(role, 'stores'), '[Region] = "West"')
  assert.equal(filterOf(role, 'Sales'), '')
  assert.equal(filterOf(null, 'Stores'), '')
})
