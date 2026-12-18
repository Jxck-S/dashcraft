// Pure helpers of the Groups dialog (M10.8: New group / Edit groups): the draft the dialog edits
// (list groups with an optional Other group, or bins by size or by count), grouping and ungrouping
// selected values, the checks before OK and the `model.group.create` / `model.group.update`
// parameters. No backend calls, so they are unit-tested with `node --test`.

import type { ColumnDto, TableDto } from './bindings.ts'
import type { BinUnitParam, GroupGetOut, GroupParam, JsonValue } from './ops.gen.ts'

export type GroupType = 'list' | 'bins'
export type BinType = 'size' | 'count'

/** What the Groups dialog edits. Sizes and counts stay as typed until OK. */
export interface GroupDraft {
  name: string
  /** The name was typed or is an existing group's: switching the group type keeps it. */
  nameEdited: boolean
  type: GroupType
  /** List groups, in order; every value in at most one group. */
  groups: GroupParam[]
  /** Desktop's "Include Other group": the values in no group go to a group named `otherName`. */
  includeOther: boolean
  otherName: string
  binType: BinType
  binSize: string
  binCount: string
  /** `number` for numeric columns; the date unit of the bin size for date columns. */
  unit: BinUnitParam
}

export const OTHER_GROUP = 'Other'
export const DEFAULT_BIN_COUNT = 10
const MAX_BIN_COUNT = 100_000

export const DATE_UNITS: { value: BinUnitParam; label: string }[] = [
  { value: 'year', label: 'Years' },
  { value: 'month', label: 'Months' },
  { value: 'day', label: 'Days' },
  { value: 'hour', label: 'Hours' },
  { value: 'minute', label: 'Minutes' },
  { value: 'second', label: 'Seconds' },
]

const GROUPABLE = new Set(['string', 'int64', 'double', 'decimal', 'dateTime', 'boolean'])

/** Whether a column of `dataType` can have bins (numbers and dates). */
export function canBin(dataType: string): boolean {
  return dataType === 'int64' || dataType === 'double' || dataType === 'decimal' || dataType === 'dateTime'
}

/** Why "New group" / "Edit groups" cannot run on `column`, or `null` when it can. */
export function groupBlocker(table: Pick<TableDto, 'name' | 'kind'>, column: Pick<ColumnDto, 'name' | 'kind' | 'dataType'> & { isGroup?: boolean }, editable: boolean): string | null {
  if (!editable) return 'Groups need a document with a local model'
  if (table.kind === 'calculationGroup') return `'${table.name}' is a calculation group: it cannot have group columns`
  if (table.kind === 'remote') return `'${table.name}' is not available offline: a group column cannot be computed`
  if (column.isGroup) return null
  if (column.kind === 'rowNumber') return 'The row number column cannot be grouped'
  if (!GROUPABLE.has(column.dataType)) return `Columns of type ${column.dataType} cannot be grouped`
  return null
}

/** "Edit groups" for a group or bin column, else "New group" (Data pane and Table view menus). */
export function groupMenuLabel(column: { isGroup?: boolean }): string {
  return column.isGroup ? 'Edit groups' : 'New group'
}

/** `<column> (groups)` or `<column> (bins)`, numbered when the table already has that name. */
export function defaultGroupName(column: string, type: GroupType, taken: string[]): string {
  const base = `${column} (${type === 'bins' ? 'bins' : 'groups'})`
  const names = new Set(taken.map((n) => n.toLowerCase()))
  if (!names.has(base.toLowerCase())) return base
  let n = 2
  while (names.has(`${base} ${n}`.toLowerCase())) n++
  return `${base} ${n}`
}

/** The dialog's draft for `get` (`model.group.get`): the group's definition, or a new group's defaults. */
export function draftOf(get: GroupGetOut, taken: string[]): GroupDraft {
  const def = get.definition
  const date = get.sourceDataType === 'dateTime'
  const suggestedUnit: BinUnitParam = get.suggestedUnit ?? (date ? 'day' : 'number')
  if (def) {
    return {
      name: get.name,
      nameEdited: true,
      type: def.kind === 'bins' ? 'bins' : 'list',
      groups: (def.groups ?? []).map((g) => ({ name: g.name, values: [...g.values] })),
      includeOther: def.other != null,
      otherName: def.other ?? OTHER_GROUP,
      binType: def.binCount != null ? 'count' : 'size',
      binSize: numberText(def.binSize ?? get.suggestedBinSize ?? null),
      binCount: String(def.binCount ?? DEFAULT_BIN_COUNT),
      unit: def.unit ?? suggestedUnit,
    }
  }
  const type: GroupType = get.canBin ? 'bins' : 'list'
  return {
    name: defaultGroupName(get.sourceColumn, type, taken),
    nameEdited: false,
    type,
    groups: [],
    includeOther: false,
    otherName: OTHER_GROUP,
    binType: 'size',
    binSize: numberText(get.suggestedBinSize ?? null),
    binCount: String(DEFAULT_BIN_COUNT),
    unit: suggestedUnit,
  }
}

/** Switches List / Bin; an untouched default name follows the type. */
export function setGroupType(draft: GroupDraft, type: GroupType, column: string, taken: string[]): GroupDraft {
  if (type === draft.type) return draft
  return { ...draft, type, name: draft.nameEdited ? draft.name : defaultGroupName(column, type, taken) }
}

function numberText(value: number | null): string {
  if (value === null || !Number.isFinite(value)) return ''
  return String(Number(value.toPrecision(12)))
}

/** A value's identity in the dialog's lists. */
export function valueKey(value: JsonValue): string {
  return JSON.stringify(value)
}

/** How a value of the grouped column reads in the lists: `(Blank)`, `True`, dates without a midnight time. */
export function valueLabel(value: JsonValue): string {
  if (value === null) return '(Blank)'
  if (typeof value === 'boolean') return value ? 'True' : 'False'
  if (typeof value === 'string') {
    const date = /^(\d{4}-\d{2}-\d{2})T(\d{2}:\d{2}:\d{2})(?:\.\d+)?$/.exec(value)
    if (date) return date[2] === '00:00:00' ? date[1] : `${date[1]} ${date[2]}`
    return value
  }
  return String(value)
}

/** The values of `values` in no group, in their order. */
export function ungroupedValues(values: JsonValue[], groups: GroupParam[]): JsonValue[] {
  const grouped = new Set(groups.flatMap((g) => g.values.map(valueKey)))
  return values.filter((v) => !grouped.has(valueKey(v)))
}

function uniqueGroupName(name: string, groups: GroupParam[]): string {
  const taken = new Set(groups.map((g) => g.name.toLowerCase()))
  if (!taken.has(name.toLowerCase())) return name
  let n = 2
  while (taken.has(`${name} ${n}`.toLowerCase())) n++
  return `${name} ${n}`
}

/**
 * Group: the selected values (ungrouped ones, or members taken out of their groups) join the one
 * selected group, or form a new group named after them ("A & B"); several selected groups merge
 * into one with the values.
 */
export function groupSelected(draft: GroupDraft, values: JsonValue[], groupIndexes: number[]): GroupDraft {
  const chosen = [...new Set(groupIndexes)].filter((i) => i >= 0 && i < draft.groups.length).sort((a, b) => a - b)
  const keys = new Set(values.map(valueKey))
  if (keys.size === 0 && chosen.length < 2) return draft
  const moved: JsonValue[] = []
  const seen = new Set<string>()
  const add = (v: JsonValue) => {
    const k = valueKey(v)
    if (!seen.has(k)) {
      seen.add(k)
      moved.push(v)
    }
  }
  for (const i of chosen) draft.groups[i]?.values.forEach(add)
  values.forEach(add)
  // The new group takes the place of the first chosen group (else goes last).
  const first = chosen[0] ?? draft.groups.length
  const rest: GroupParam[] = []
  let at = 0
  draft.groups.forEach((g, i) => {
    if (chosen.includes(i)) return
    const left = g.values.filter((v) => !keys.has(valueKey(v)))
    if (left.length === 0) return
    rest.push({ name: g.name, values: left })
    if (i < first) at++
  })
  const name =
    chosen.length === 1
      ? (draft.groups[first]?.name ?? '')
      : uniqueGroupName([...chosen.map((i) => draft.groups[i]?.name ?? ''), ...values.map(valueLabel)].join(' & '), rest)
  const groups = [...rest]
  groups.splice(at, 0, { name, values: moved })
  return { ...draft, groups }
}

/** Ungroup: the selected members leave their groups and the selected groups are dissolved; empty groups go. */
export function ungroupSelected(draft: GroupDraft, members: JsonValue[], groupIndexes: number[]): GroupDraft {
  const keys = new Set(members.map(valueKey))
  const groups = draft.groups
    .filter((_, i) => !groupIndexes.includes(i))
    .map((g) => ({ name: g.name, values: g.values.filter((v) => !keys.has(valueKey(v))) }))
    .filter((g) => g.values.length > 0)
  return { ...draft, groups }
}

/** Renames group `index` (the name is checked at OK). */
export function renameGroup(draft: GroupDraft, index: number, name: string): GroupDraft {
  return { ...draft, groups: draft.groups.map((g, i) => (i === index ? { ...g, name } : g)) }
}

function parseSize(text: string): number | null {
  const t = text.trim()
  if (!/^[+]?(\d+\.?\d*|\.\d+)(e[+-]?\d+)?$/i.test(t)) return null
  const n = Number(t)
  return Number.isFinite(n) && n > 0 ? n : null
}

function parseCount(text: string): number | null {
  const t = text.trim()
  if (!/^\d+$/.test(t)) return null
  const n = Number(t)
  return n >= 1 && n <= MAX_BIN_COUNT ? n : null
}

/** Why OK cannot apply `draft`, or `null`. `taken`: the table's other column and measure names. */
export function draftProblem(draft: GroupDraft, dataType: string, taken: string[]): string | null {
  const name = draft.name.trim()
  if (name === '') return 'Enter a name for the group column.'
  if (/[\r\n]/.test(name)) return 'The name cannot hold line breaks.'
  if (taken.some((n) => n.toLowerCase() === name.toLowerCase())) return `'${name}' is already the name of a column or measure of this table.`
  if (draft.type === 'bins') {
    if (!canBin(dataType)) return 'Only number and date columns have bins.'
    if (draft.binType === 'count') return parseCount(draft.binCount) === null ? `Enter a bin count from 1 to ${MAX_BIN_COUNT.toLocaleString('en-US')}.` : null
    const size = parseSize(draft.binSize)
    if (size === null) return 'Enter a bin size greater than 0.'
    if (dataType === 'dateTime' && ['year', 'month', 'day'].includes(draft.unit) && !Number.isInteger(size)) return 'Year, month and day bins have a whole-number size.'
    return null
  }
  if (draft.groups.length === 0) return 'Select values and choose Group to make at least one group.'
  const names = new Set<string>()
  for (const g of draft.groups) {
    const n = g.name.trim()
    if (n === '' || /[\r\n]/.test(n)) return 'Every group needs a name without line breaks.'
    if (names.has(n.toLowerCase())) return `Two groups are named '${n}'.`
    names.add(n.toLowerCase())
  }
  if (draft.includeOther) {
    const other = draft.otherName.trim()
    if (other === '') return 'Enter a name for the Other group.'
    if (names.has(other.toLowerCase())) return `'${other}' names a group and the Other group.`
  }
  return null
}

/** The definition part of `model.group.create` / `model.group.update` (`name` only when it changes). */
export interface GroupDefinitionParams {
  name?: string
  groups?: GroupParam[]
  other?: string | null
  binSize?: number
  binCount?: number
  unit?: BinUnitParam
}

/** The parameters OK sends for `draft` (check it with `draftProblem` first); `current`: the edited column's name. */
export function groupParams(draft: GroupDraft, dataType: string, current: string | null = null): GroupDefinitionParams {
  const out: GroupDefinitionParams = {}
  const name = draft.name.trim()
  if (name !== current) out.name = name
  if (draft.type === 'list') {
    out.groups = draft.groups.map((g) => ({ name: g.name.trim(), values: g.values }))
    out.other = draft.includeOther ? draft.otherName.trim() : null
    return out
  }
  if (draft.binType === 'count') {
    out.binCount = parseCount(draft.binCount) ?? DEFAULT_BIN_COUNT
    return out
  }
  out.binSize = parseSize(draft.binSize) ?? 1
  if (dataType === 'dateTime') out.unit = draft.unit
  return out
}
