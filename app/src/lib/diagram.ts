// Pure helpers of the Model view (M10.7): where each table card goes in a layout (a saved card's
// position, else a layered auto-layout), the `model.diagram.update` operations of a drag, a new or
// renamed layout and "Add related tables", the relationship a column dragged onto another column
// proposes, and the checks of a layout name. No backend calls, so they are unit-tested with
// `node --test`.

import type { RelationshipDto } from './bindings.ts'
import type { DiagramOperation, DiagramOut, ModelDiagramOut, TablePlacement } from './ops.gen.ts'
import type { RelationshipDraft } from './modeling.ts'

/** Power BI Desktop's card width and the card parts' heights, in pixels at 100% zoom. */
export const CARD_W = 234
export const HEADER_H = 34
export const ROW_H = 22
export const FOOTER_H = 22
export const MAX_ROWS = 12
/** The longest layout name. */
export const MAX_LAYOUT_NAME = 256

/** A table as the diagram needs it: its name and how many field rows its card lists. */
export interface CardTable {
  name: string
  rows: number
}

/** A card's box, and whether the layout saved it (`false`: placed by the auto-layout). */
export interface CardBox {
  name: string
  x: number
  y: number
  w: number
  h: number
  saved: boolean
  /** The saved card is collapsed to its header. */
  collapsed: boolean
}

type Link = Pick<RelationshipDto, 'fromTable' | 'toTable' | 'cardinality'>

const lower = (s: string) => s.toLowerCase()

/** A card's height when it shows `rows` fields (at most `MAX_ROWS`, then it scrolls). */
export function naturalHeight(rows: number): number {
  return HEADER_H + Math.min(MAX_ROWS, rows) * ROW_H + FOOTER_H
}

/**
 * The layout a tab shows: the named one, else the file's selected one, else the default one;
 * `null` for the default layout ("All tables") when the model has not saved it yet.
 */
export function currentLayout(diagram: ModelDiagramOut | null, name: string | null): DiagramOut | null {
  const layouts = diagram?.layouts ?? []
  const find = (n: string | null | undefined) => (n == null ? undefined : layouts.find((l) => lower(l.name) === lower(n)))
  const fallback = layouts.find((l) => l.isDefault) ?? null
  if (name != null && diagram && lower(name) === lower(diagram.defaultLayout)) return fallback
  return find(name) ?? find(diagram?.selectedLayout) ?? fallback
}

/** The tab names: the layouts in file order, the default one first when it is not saved yet. */
export function layoutTabs(diagram: ModelDiagramOut | null): string[] {
  const layouts = diagram?.layouts ?? []
  const names = layouts.map((l) => l.name)
  return layouts.some((l) => l.isDefault) ? names : [diagram?.defaultLayout ?? 'All tables', ...names]
}

/**
 * The columns on the "one" side of a relationship, or marked as the table's key, as
 * `table|column` (lower-cased): a column dropped on another proposes them as the "one" side.
 */
export function oneSideColumns(
  tables: Array<{ name: string; columns: Array<{ name: string; isKey: boolean }> }>,
  relationships: Array<Pick<RelationshipDto, 'fromTable' | 'fromColumn' | 'toTable' | 'toColumn' | 'cardinality'>>,
): Set<string> {
  const out = new Set<string>()
  const add = (table: string, column: string) => out.add(`${lower(table)}|${lower(column)}`)
  for (const t of tables) for (const c of t.columns) if (c.isKey) add(t.name, c.name)
  for (const r of relationships) {
    if (r.cardinality === 'manyToOne' || r.cardinality === 'oneToOne') add(r.toTable, r.toColumn)
    if (r.cardinality === 'oneToMany' || r.cardinality === 'oneToOne') add(r.fromTable, r.fromColumn)
  }
  return out
}

/**
 * Layered auto-layout: a table's column is the longest chain of many → one relationships leading
 * to it (fact tables left, the tables they look up to the right); tables without relationships
 * go in a grid of three columns after them. Starts at (`left`, 40).
 */
export function autoLayout(tables: CardTable[], relationships: Link[], left = 0): Map<string, { x: number; y: number }> {
  const names = new Set(tables.map((t) => lower(t.name)))
  const rank = new Map<string, number>(tables.map((t) => [lower(t.name), 0]))
  const edges = relationships
    .map((r) => (r.cardinality === 'oneToMany' ? [lower(r.toTable), lower(r.fromTable)] : [lower(r.fromTable), lower(r.toTable)]))
    .filter(([a, b]) => names.has(a) && names.has(b))
  for (let i = 0; i < tables.length; i++) {
    let changed = false
    for (const [from, to] of edges) {
      const next = (rank.get(from) ?? 0) + 1
      if (next > (rank.get(to) ?? 0) && next < tables.length) {
        rank.set(to, next)
        changed = true
      }
    }
    if (!changed) break
  }
  const linked = new Set(edges.flat())
  const columns = new Map<number, CardTable[]>()
  const loose: CardTable[] = []
  for (const t of tables) {
    if (!linked.has(lower(t.name))) loose.push(t)
    else {
      const r = rank.get(lower(t.name)) ?? 0
      columns.set(r, [...(columns.get(r) ?? []), t])
    }
  }
  const pos = new Map<string, { x: number; y: number }>()
  let maxRank = -1
  for (const [r, ts] of [...columns.entries()].sort((a, b) => a[0] - b[0])) {
    let y = 40
    for (const t of ts) {
      pos.set(t.name, { x: left + 40 + r * (CARD_W + 140), y })
      y += naturalHeight(t.rows) + 48
    }
    maxRank = Math.max(maxRank, r)
  }
  const startX = left + 40 + (maxRank + 1) * (CARD_W + 140)
  loose.forEach((t, i) => {
    const col = i % 3
    const row = Math.floor(i / 3)
    pos.set(t.name, { x: startX + col * (CARD_W + 48), y: 40 + row * (naturalHeight(MAX_ROWS) + 48) })
  })
  return pos
}

/**
 * The cards of `layout`, in model order. The default layout ("All tables") shows every table:
 * the ones it lacks are auto-laid-out to the right of the saved ones; another layout shows only
 * its own tables. Without any layout, every table is auto-laid-out.
 */
export function layoutCards(tables: CardTable[], relationships: Link[], layout: DiagramOut | null): CardBox[] {
  const nodes = new Map((layout?.nodes ?? []).filter((n) => n.tableId != null).map((n) => [lower(n.table), n]))
  const showsAll = !layout || layout.isDefault
  const placed = tables.filter((t) => nodes.has(lower(t.name)))
  const unplaced = showsAll ? tables.filter((t) => !nodes.has(lower(t.name))) : []
  const right = placed.length > 0 ? Math.max(...placed.map((t) => {
    const n = nodes.get(lower(t.name))
    return n ? n.x + Math.max(n.width, CARD_W) : 0
  })) + 40 : 0
  const auto = autoLayout(unplaced, relationships, right)
  const out: CardBox[] = []
  for (const t of tables) {
    const n = nodes.get(lower(t.name))
    if (n) {
      out.push({
        name: t.name,
        x: n.x,
        y: n.y,
        w: n.width > 80 ? n.width : CARD_W,
        h: n.height > HEADER_H ? n.height : naturalHeight(t.rows),
        saved: true,
        collapsed: n.collapsed,
      })
    } else if (showsAll) {
      const p = auto.get(t.name) ?? { x: right + 40, y: 40 }
      out.push({ name: t.name, x: p.x, y: p.y, w: CARD_W, h: naturalHeight(t.rows), saved: false, collapsed: false })
    }
  }
  return out
}

/**
 * The operation of dropping card `table` at (`x`, `y`) (rounded to whole pixels). Without a
 * default layout yet, every shown card is placed so that the new "All tables" keeps them where
 * they are.
 */
export function moveOperation(layout: DiagramOut | null, cards: CardBox[], table: string, x: number, y: number): DiagramOperation {
  const at = { x: Math.round(x), y: Math.round(y) }
  if (!layout) {
    const tables: TablePlacement[] = cards.map((c) =>
      lower(c.name) === lower(table) ? { table: c.name, ...at } : { table: c.name, x: Math.round(c.x), y: Math.round(c.y) },
    )
    return { type: 'placeTables', tables }
  }
  return { type: 'placeTables', layout: layout.name, tables: [{ table, ...at }] }
}

/** "Add related tables": the tables related to `table` that `layout` lacks, placed beside it. */
export function addRelatedOperation(layout: DiagramOut, table: string): DiagramOperation {
  return { type: 'placeTables', layout: layout.name, tables: [{ table }], related: true }
}

/** Adds `tables` to `layout` (auto-placed), keeping the cards it has where they are. */
export function addTablesOperation(layout: DiagramOut, tables: string[]): DiagramOperation {
  return { type: 'placeTables', layout: layout.name, tables: tables.map((table) => ({ table })) }
}

/** Why `name` cannot name a layout (`except`: the layout being renamed), or `null`. */
export function layoutNameProblem(name: string, layouts: DiagramOut[], except: string | null = null): string | null {
  const n = name.trim()
  if (n === '') return 'A layout needs a name.'
  if (n.length > MAX_LAYOUT_NAME) return `A layout name has at most ${MAX_LAYOUT_NAME} characters.`
  const other = layouts.find((l) => lower(l.name) === lower(n) && (except === null || lower(l.name) !== lower(except)))
  return other ? `A layout named '${other.name}' already exists.` : null
}

/** A dragged or dropped column of a card. */
export interface ColumnEnd {
  table: string
  column: string
  /** The column is a key (unique) column. */
  isKey: boolean
}

/**
 * The Create relationship form for column `from` dropped on column `to`: the key side is the
 * "one" side (both keys: one to one, cross-filtering both ways), else the dropped-on column.
 * `null` for two columns of the same table.
 */
export function columnDraft(from: ColumnEnd, to: ColumnEnd): RelationshipDraft | null {
  if (lower(from.table) === lower(to.table)) return null
  const [many, one] = from.isKey && !to.isKey ? [to, from] : [from, to]
  const oneToOne = from.isKey && to.isKey
  return {
    fromTable: many.table,
    fromColumn: many.column,
    toTable: one.table,
    toColumn: one.column,
    cardinality: oneToOne ? 'oneToOne' : 'manyToOne',
    crossFilter: oneToOne ? 'both' : 'single',
    active: true,
    securityBoth: false,
  }
}
