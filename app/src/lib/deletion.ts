// The shared delete confirmation (M10.1): the dry run of `model.{table,column,measure,hierarchy,
// relationship}.delete` says what refers to the object (and breaks) and what goes with it; the
// dialog lists the dependents grouped by kind, as Power BI Desktop's delete questions do, and
// Delete applies the delete as one undo step (with `cascade` where the column's uses go too).

import type { ColumnDto } from './bindings.ts'
import type { DependentOut } from './ops.gen.ts'

/** The object kinds with a delete command. */
export type DeleteKind = 'table' | 'column' | 'measure' | 'hierarchy' | 'relationship'

/** What a delete is about to do: the dry run's answer. */
export interface DeletionCheck {
  kind: DeleteKind
  /** The object's id (for the real delete). */
  id: number
  /** The object's name; a relationship's is `'Orders'[Product ID] → 'Products'[Product ID]`. */
  name: string
  /** The table of a column, measure or hierarchy; `null` for tables and relationships. */
  table: string | null
  /** What refers to the object and breaks (or loses its filter path). */
  dependents: DependentOut[]
  /** What goes with it: relationships, role filters, levels, sort-by settings. */
  removed: string[]
  /** References that cannot be confirmed. */
  warnings: string[]
  /** The delete needs `cascade`: the column's relationships, levels or sort orders go too. */
  cascade: boolean
}

/** Dependents of one kind, in the dialog's order. */
export interface DependentGroup {
  kind: string
  label: string
  items: { location: string; property: string }[]
}

const KINDS: readonly DeleteKind[] = ['table', 'column', 'measure', 'hierarchy', 'relationship']

/** The delete kind of a model object kind (`ObjectKindDto`), or `null` when it has no delete. */
export function deleteKind(kind: string): DeleteKind | null {
  return (KINDS as readonly string[]).includes(kind) ? (kind as DeleteKind) : null
}

const GROUPS: readonly (readonly [string, string])[] = [
  ['measure', 'Measures'],
  ['calculatedColumn', 'Calculated columns'],
  ['calculatedTable', 'Calculated tables'],
  ['calculationGroup', 'Calculation groups'],
  ['calculationItem', 'Calculation items'],
  ['table', 'Tables'],
  ['expression', 'Expressions'],
  ['role', 'Roles'],
  ['relationship', 'Relationships'],
  ['level', 'Hierarchy levels'],
  ['sortBy', 'Sort by column'],
  ['reportMeasure', 'Report measures'],
  ['derivedColumn', 'Report columns'],
  ['visual', 'Visuals'],
  ['pageFilter', 'Page filters'],
  ['reportFilter', 'Report filters'],
]

const PROPERTIES: Record<string, string> = {
  expression: 'expression',
  filterExpression: 'row filter',
  formatStringDefinition: 'format string expression',
  detailRowsDefinition: 'detail rows expression',
  fields: 'fields',
  filters: 'filters',
  table: 'table',
  fromColumn: 'from column',
  toColumn: 'to column',
  tablePermission: 'table permission',
  column: 'level column',
  sortByColumn: 'sort by column',
  filterPath: 'loses its filter path',
}

/** A dependent's property in words (`filterPath` → "loses its filter path"). */
export function propertyLabel(property: string): string {
  return PROPERTIES[property] ?? property
}

/** The dependents grouped by kind, in a fixed order (unknown kinds last, as "Other"). */
export function groupDependents(dependents: DependentOut[]): DependentGroup[] {
  const groups = new Map<string, DependentGroup>()
  for (const [kind, label] of GROUPS) groups.set(kind, { kind, label, items: [] })
  const other: DependentGroup = { kind: 'other', label: 'Other', items: [] }
  for (const d of dependents) {
    const group = groups.get(d.kind) ?? other
    group.items.push({ location: d.location, property: d.property })
  }
  return [...groups.values(), other].filter((g) => g.items.length > 0)
}

const NOUNS: Record<DeleteKind, string> = {
  table: 'table',
  column: 'column',
  measure: 'measure',
  hierarchy: 'hierarchy',
  relationship: 'relationship',
}

/** The dialog's title: "Delete column". */
export function deleteTitle(kind: DeleteKind): string {
  return `Delete ${NOUNS[kind]}`
}

/** The question: "Delete the column 'Line Cost' from 'Orders'? You can undo it." */
export function deleteQuestion(check: Pick<DeletionCheck, 'kind' | 'name' | 'table'>): string {
  const what = check.kind === 'relationship' ? `the relationship ${check.name}` : `the ${NOUNS[check.kind]} '${check.name}'`
  const from = check.table != null && check.kind !== 'table' && check.kind !== 'relationship' ? ` from '${check.table}'` : ''
  return `Delete ${what}${from}? You can undo it.`
}

/** The line above the grouped dependents. */
export function dependentsHeading(check: Pick<DeletionCheck, 'kind' | 'dependents'>): string {
  const n = check.dependents.length
  if (n === 0) return 'Nothing in the model or the reports refers to it.'
  if (check.kind === 'relationship' && check.dependents.every((d) => d.property === 'filterPath')) {
    return n === 1 ? 'This visual uses the filter path the relationship makes:' : `These ${n} visuals use the filter path the relationship makes:`
  }
  return n === 1 ? 'This refers to it and will break:' : `These ${n} refer to it and will break:`
}

/** The line above what goes with the object, or `null` when nothing does. */
export function removedHeading(check: Pick<DeletionCheck, 'kind' | 'removed'>): string | null {
  if (check.removed.length === 0) return null
  return check.kind === 'column' ? 'Deleting it also removes what uses it in the model:' : 'Deleting it also removes:'
}

/** The dialog's text as plain lines (the e2e and screen-reader summary), each group capped at `limit`. */
export function deletionLines(check: DeletionCheck, limit = 8): string[] {
  const lines = [deleteQuestion(check)]
  const removed = removedHeading(check)
  if (removed) {
    lines.push(removed)
    for (const r of check.removed) lines.push(`• ${r}`)
  }
  lines.push(dependentsHeading(check))
  for (const g of groupDependents(check.dependents)) {
    lines.push(`${g.label} (${g.items.length})`)
    for (const d of g.items.slice(0, limit)) lines.push(`• ${d.location} (${propertyLabel(d.property)})`)
    if (g.items.length > limit) lines.push(`… and ${g.items.length - limit} more`)
  }
  for (const w of check.warnings) lines.push(`Note: ${w}`)
  return lines
}

/** A relationship's name in the dialog: `'Orders'[Product ID] → 'Products'[Product ID]`. */
export function relationshipName(from: { table: string; column: string }, to: { table: string; column: string }): string {
  return `'${from.table}'[${from.column}] → '${to.table}'[${to.column}]`
}

/**
 * Why a column cannot be deleted, or `null`: only calculated columns can, for now (a data column
 * comes from the table's query, which DashCraft does not edit yet).
 */
export function columnDeleteBlocker(column: Pick<ColumnDto, 'kind'>): string | null {
  switch (column.kind) {
    case 'calculated':
      return null
    case 'data':
      return "A data column comes from the table's query, which cannot be edited yet: only calculated columns can be deleted"
    case 'calculatedTableColumn':
      return "A calculated table's columns come from its expression: change the expression instead"
    default:
      return "The table's internal row-number column cannot be deleted"
  }
}