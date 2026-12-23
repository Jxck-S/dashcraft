// Pure helpers of the Manage roles dialog (M11.4): role names, members as text and the simple
// rule builder of a table filter, as `security.role.*` parameters. No backend calls, so they are
// unit-tested with `node --test`.

import type { FilterRuleParam, RuleOperator, SecurityRoleOut } from './ops.gen.ts'

/** Desktop's name of a new role (`Untitled 2`, … when taken); `security.role.create` picks the same. */
export const NEW_ROLE_NAME = 'Untitled'

/** Why Modeling → Manage roles cannot edit roles, or `null` when it can. */
export function rolesBlocker(editable: boolean): string | null {
  return editable ? null : 'Manage roles needs a document with a local model'
}

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase()

/** The first of `Untitled`, `Untitled 2`, … no role has (names compare case-insensitively). */
export function nextRoleName(roles: readonly Pick<SecurityRoleOut, 'name'>[]): string {
  const taken = new Set(roles.map((r) => r.name.toLowerCase()))
  if (!taken.has(NEW_ROLE_NAME.toLowerCase())) return NEW_ROLE_NAME
  for (let n = 2; ; n++) {
    const name = `${NEW_ROLE_NAME} ${n}`
    if (!taken.has(name.toLowerCase())) return name
  }
}

/** Why `name` (trimmed, as `security.role.update` does) cannot be the name of role `current` (`null` for a new one), or `null` when it can. */
export function roleNameError(name: string, roles: readonly Pick<SecurityRoleOut, 'name'>[], current: string | null): string | null {
  const trimmed = name.trim()
  if (trimmed === '') return 'Enter a role name'
  if (roles.some((r) => same(r.name, trimmed) && (current === null || !same(r.name, current)))) return `A role named '${trimmed}' already exists`
  return null
}

/** Members typed as text: one per line (commas and semicolons also separate), trimmed, empty and repeated (case-insensitive) entries dropped. */
export function parseMembers(text: string): string[] {
  const out: string[] = []
  for (const part of text.split(/[\r\n,;]+/)) {
    const name = part.trim()
    if (name !== '' && !out.some((m) => same(m, name))) out.push(name)
  }
  return out
}

/** The members of a role as the dialog's text (one per line). */
export function formatMembers(members: readonly string[]): string {
  return members.join('\n')
}

/** The members' text changed the role's list. */
export function membersChanged(text: string, members: readonly string[]): boolean {
  const parsed = parseMembers(text)
  return parsed.length !== members.length || parsed.some((m, i) => m !== members[i])
}

/** How many values an operator takes: none, one, or a list. */
export type Arity = 0 | 1 | 'many'

/** The rule builder's conditions, in menu order, with Desktop-like labels. */
export const OPERATORS: readonly { value: RuleOperator; label: string; arity: Arity }[] = [
  { value: 'equals', label: 'Equals', arity: 1 },
  { value: 'notEquals', label: 'Does not equal', arity: 1 },
  { value: 'greaterThan', label: 'Is greater than', arity: 1 },
  { value: 'greaterThanOrEqual', label: 'Is greater than or equal to', arity: 1 },
  { value: 'lessThan', label: 'Is less than', arity: 1 },
  { value: 'lessThanOrEqual', label: 'Is less than or equal to', arity: 1 },
  { value: 'in', label: 'Is one of', arity: 'many' },
  { value: 'notIn', label: 'Is not one of', arity: 'many' },
  { value: 'contains', label: 'Contains', arity: 1 },
  { value: 'isBlank', label: 'Is blank', arity: 0 },
  { value: 'isNotBlank', label: 'Is not blank', arity: 0 },
]

export function arity(operator: RuleOperator): Arity {
  return OPERATORS.find((o) => o.value === operator)?.arity ?? 1
}

/** One row of the rule builder as typed: a column, a condition and the value text. */
export type RuleDraft = { column: string; operator: RuleOperator; value: string }

const NUMERIC = new Set(['int64', 'double', 'decimal', 'currency', 'number', 'integer'])

const DATE_TYPES = new Set(['datetime', 'date', 'time', 'datetimezone'])
/** `YYYY-MM-DD`, optionally with a time `THH:MM[:SS]` (the server checks the calendar). */
const DATE_TEXT = /^\d{4}-\d{2}-\d{2}(?:[T ]\d{2}:\d{2}(?::\d{2})?)?$/

/** What a value of `dataType` must look like, for messages. */
function expected(dataType: string): string {
  const type = dataType.toLowerCase()
  if (type === 'boolean') return 'TRUE or FALSE'
  if (DATE_TYPES.has(type)) return 'a date (YYYY-MM-DD)'
  return 'a number'
}

/**
 * A typed value as JSON for a column of `dataType`: numbers and booleans for such columns, dates
 * as `YYYY-MM-DD[THH:MM:SS]` text, else text.
 */
function typedValue(text: string, dataType: string | undefined): string | number | boolean | null {
  const t = text.trim()
  const type = (dataType ?? '').toLowerCase()
  if (DATE_TYPES.has(type)) return DATE_TEXT.test(t) ? t : null
  if (NUMERIC.has(type)) {
    const n = Number(t)
    return t !== '' && Number.isFinite(n) ? n : null
  }
  if (type === 'boolean') {
    if (/^true$/i.test(t)) return true
    if (/^false$/i.test(t)) return false
    return null
  }
  return text
}

/** The placeholder of a rule's value field. */
export function valuePlaceholder(operator: RuleOperator, dataType: string | undefined): string {
  const date = operator !== 'contains' && DATE_TYPES.has((dataType ?? '').toLowerCase())
  if (arity(operator) === 'many') return date ? 'Dates (YYYY-MM-DD), separated by commas' : 'Values, separated by commas'
  return date ? 'YYYY-MM-DD' : 'Value'
}

/**
 * The `rules` parameter of `security.role.setTablePermission` for the builder's rows, or the
 * first problem as text. `columns` gives each column's data type (TMDL spelling); list values
 * (`Is one of`) are separated by commas.
 */
export function ruleParams(drafts: readonly RuleDraft[], columns: readonly { name: string; dataType: string }[]): { rules: FilterRuleParam[] } | { error: string } {
  if (drafts.length === 0) return { error: 'Add a rule' }
  const rules: FilterRuleParam[] = []
  for (const [i, d] of drafts.entries()) {
    const n = drafts.length > 1 ? ` (rule ${i + 1})` : ''
    const column = columns.find((c) => c.name === d.column)
    if (!column) return { error: `Choose a column${n}` }
    const a = arity(d.operator)
    const texts = a === 0 ? [] : a === 1 ? [d.value] : d.value.split(',').filter((v) => v.trim() !== '')
    if (a !== 0 && texts.length === 0) return { error: `Enter a value${n}` }
    const values: (string | number | boolean)[] = []
    for (const text of texts) {
      // `contains` compares text, whatever the column's type.
      const v = d.operator === 'contains' ? text : typedValue(a === 'many' ? text.trim() : text, column.dataType)
      if (v === null) return { error: `'${text.trim()}' is not ${expected(column.dataType)}${n}` }
      values.push(v)
    }
    rules.push({ column: d.column, operator: d.operator, values })
  }
  return { rules }
}

/** A role's DAX filter on `table`, or `''` when it has none. */
export function filterOf(role: Pick<SecurityRoleOut, 'tablePermissions'> | null | undefined, table: string): string {
  return role?.tablePermissions.find((p) => same(p.table, table))?.filterExpression ?? ''
}
