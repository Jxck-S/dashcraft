// Perspectives (M11.6): the membership the Perspectives dialog edits (tables with all or selected
// columns, measures and hierarchies), the `model.perspective.update` parameters of a change, and
// the Data pane's model tree when View as shows a perspective. A perspective only narrows the
// field list: it restricts no query (perspectives are not security). No backend calls, so they
// are unit-tested with `node --test`.

import type { ModelTreeDto, TableDto } from './bindings.ts'
import type { PerspectiveOut, PerspectiveTableOut, PerspectiveTableParam, PerspectiveUpdateParams, ViewAsOut } from './ops.gen.ts'

/** The kinds of member a perspective table lists. */
export type MemberKind = 'columns' | 'measures' | 'hierarchies'

/** A perspective's membership as the dialog edits it: one entry per table, in perspective order. */
export type Membership = PerspectiveTableParam[]

/** Whether a table is in the perspective with all its objects, some of them, or not at all. */
export type TableState = 'all' | 'some' | 'none'

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase()

/** The membership of a perspective as returned by `model.perspectives`. */
export function membershipOf(perspective: Pick<PerspectiveOut, 'tables'> | null | undefined): Membership {
  return (perspective?.tables ?? []).map((t) => ({
    table: t.table,
    includeAll: t.includeAll,
    columns: [...t.columns],
    measures: [...t.measures],
    hierarchies: [...t.hierarchies],
  }))
}

/** The names of `table`'s members of `kind` the dialog offers (no row-number column). */
export function membersOf(table: TableDto, kind: MemberKind): string[] {
  switch (kind) {
    case 'columns':
      return table.columns.filter((c) => c.kind !== 'rowNumber').map((c) => c.name)
    case 'measures':
      return table.measures.map((m) => m.name)
    case 'hierarchies':
      return table.hierarchies.map((h) => h.name)
  }
}

function entryOf(membership: Membership, table: string): PerspectiveTableParam | null {
  return membership.find((t) => same(t.table, table)) ?? null
}

/** Whether `name` (a member of `kind` of `table`) is in the perspective. */
export function isMember(membership: Membership, table: string, kind: MemberKind, name: string): boolean {
  const entry = entryOf(membership, table)
  if (!entry) return false
  return entry.includeAll === true || (entry[kind] ?? []).some((n) => same(n, name))
}

/** Whether `table` is in the perspective with all its objects (also those added later), some, or none. */
export function tableState(membership: Membership, table: string): TableState {
  const entry = entryOf(membership, table)
  if (!entry) return 'none'
  return entry.includeAll ? 'all' : 'some'
}

/** The membership with `table` included with all its objects (`on`) or left out. */
export function setTable(membership: Membership, table: string, on: boolean): Membership {
  if (!on) return membership.filter((t) => !same(t.table, table))
  const entry = { table, includeAll: true, columns: [], measures: [], hierarchies: [] }
  return entryOf(membership, table) ? membership.map((t) => (same(t.table, table) ? { ...entry, table: t.table } : t)) : [...membership, entry]
}

/**
 * The membership with one member of `table` added (`on`) or removed. Leaving out a member of a
 * table included with all its objects lists the others instead; a table left without members
 * leaves the perspective.
 */
export function setMember(membership: Membership, table: TableDto, kind: MemberKind, name: string, on: boolean): Membership {
  const entry = entryOf(membership, table.name)
  if (!entry) return on ? [...membership, { table: table.name, includeAll: false, columns: [], measures: [], hierarchies: [], [kind]: [name] }] : membership
  if (on === isMember(membership, table.name, kind, name)) return membership
  let next: PerspectiveTableParam
  if (entry.includeAll) {
    const all = (k: MemberKind) => membersOf(table, k).filter((n) => !(k === kind && same(n, name)))
    next = { table: entry.table, includeAll: false, columns: all('columns'), measures: all('measures'), hierarchies: all('hierarchies') }
  } else {
    const list = entry[kind] ?? []
    next = { ...entry, [kind]: on ? [...list, name] : list.filter((n) => !same(n, name)) }
  }
  const empty = !next.includeAll && (next.columns ?? []).length + (next.measures ?? []).length + (next.hierarchies ?? []).length === 0
  return empty ? membership.filter((t) => t !== entry) : membership.map((t) => (t === entry ? next : t))
}

/** `model.perspective.update` parameters replacing the membership of `perspective`. */
export function membershipParams(docId: string, perspective: string, membership: Membership): PerspectiveUpdateParams {
  return {
    docId,
    perspective,
    tables: membership.map((t) => ({
      table: t.table,
      includeAll: t.includeAll,
      columns: t.columns ?? [],
      measures: t.measures ?? [],
      hierarchies: t.hierarchies ?? [],
    })),
  }
}

/** How many objects of the model the perspective shows ("12 objects"), for the list. */
export function memberCount(perspective: Pick<PerspectiveOut, 'tables'>, tables: readonly TableDto[]): number {
  let n = 0
  for (const t of perspective.tables) {
    const table = tables.find((x) => same(x.name, t.table))
    if (t.includeAll) n += table ? membersOf(table, 'columns').length + table.measures.length + table.hierarchies.length : 0
    else n += t.columns.length + t.measures.length + t.hierarchies.length
  }
  return n
}

/** Why `name` cannot be the name of the perspective `current` (null when it can). */
export function perspectiveNameError(name: string, perspectives: readonly Pick<PerspectiveOut, 'name'>[], current: string | null): string | null {
  const n = name.trim()
  if (n === '') return 'Enter a name'
  if (perspectives.some((p) => same(p.name, n) && !(current !== null && same(p.name, current)))) return `A perspective named '${n}' already exists`
  return null
}

/** The objects the view's perspective shows, or `null` when the view shows no perspective. */
export function perspectiveObjects(viewAs: Pick<ViewAsOut, 'active' | 'perspectiveObjects'> | null | undefined): PerspectiveTableOut[] | null {
  return viewAs?.active ? (viewAs.perspectiveObjects ?? null) : null
}

/**
 * The model tree the Data pane shows when View as shows a perspective: only its tables and, in
 * each, its columns, measures and hierarchies (in model order). Relationships stay between the
 * remaining tables. The same tree without a perspective.
 */
export function perspectiveTree<T extends ModelTreeDto>(tree: T, viewAs: Pick<ViewAsOut, 'active' | 'perspectiveObjects'> | null | undefined): T {
  const objects = perspectiveObjects(viewAs)
  if (!objects) return tree
  const has = (list: readonly string[], name: string) => list.some((n) => same(n, name))
  const tables = tree.tables.flatMap((t) => {
    const entry = objects.find((o) => same(o.table, t.name))
    if (!entry) return []
    const columns = t.columns.filter((c) => c.kind === 'rowNumber' || has(entry.columns, c.name))
    const measures = t.measures.filter((m) => has(entry.measures, m.name))
    const hierarchies = t.hierarchies.filter((h) => has(entry.hierarchies, h.name))
    const unchanged = columns.length === t.columns.length && measures.length === t.measures.length && hierarchies.length === t.hierarchies.length
    return [unchanged ? t : { ...t, columns, measures, hierarchies }]
  })
  const relationships = tree.relationships.filter((r) => tables.some((t) => same(t.name, r.fromTable)) && tables.some((t) => same(t.name, r.toTable)))
  return { ...tree, tables, relationships }
}

/**
 * "East, West as bob@contoso.com · perspective 'Sales' · culture 'pt-PT'": who and what the data
 * is viewed as.
 */
export function viewAsLabel(view: Pick<ViewAsOut, 'roles' | 'userName' | 'perspective' | 'culture'>): string {
  const roles = view.roles.join(', ')
  const who = view.userName ? (roles ? `${roles} as ${view.userName}` : view.userName) : roles
  const perspective = view.perspective ? `perspective '${view.perspective}'` : ''
  const culture = view.culture ? `culture '${view.culture}'` : ''
  return [who, perspective, culture].filter(Boolean).join(' · ') || 'a user'
}
