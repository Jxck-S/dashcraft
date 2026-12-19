// UI helpers over the IPC DTOs generated from Rust (bindings.ts): selection, search filtering,
// labels and tooltips. No data lives here: everything comes from the backend.

import type {
  CodeLanguage,
  ColumnDto,
  CrossFilterDirection,
  DetectionDto,
  DiagnosticDto,
  DocumentSummary,
  FieldDto,
  HierarchyDto,
  LevelDto,
  MeasureDto,
  ModelTreeDto,
  RelationshipCardinality,
  ReportDto,
  TableDto,
} from './bindings.ts'
import { captionOf, displayFolderOf, type Translations } from './translations.ts'

/** A loaded document: the summary from `open_document` plus every pane's data. */
export interface LoadedDocument {
  summary: DocumentSummary
  tree: ModelTreeDto
  reports: ReportDto[]
  diagnostics: DiagnosticDto[]
  detection: DetectionDto
}

/** Selected object: its backend ID (document-unique) for `object_details`. */
export type SelectedId = number | null

/** A field (column, measure or hierarchy) as listed under a table in the Data pane. */
export type TreeField =
  | { kind: 'column'; item: ColumnDto }
  | { kind: 'measure'; item: MeasureDto }
  | { kind: 'hierarchy'; item: HierarchyDto }

/** A Data pane row under a table: a display folder with its rows, or a field. */
export type TreeNode = { kind: 'folder'; name: string; path: string; nodes: TreeNode[] } | { kind: 'field'; field: TreeField }

export interface TreeTable {
  table: TableDto
  fields: TreeField[]
  /** `fields` in their display folders: folders first (sorted by name), then the other fields. */
  nodes: TreeNode[]
  /** The table itself matches the search (all its fields are shown). */
  tableMatches: boolean
}

const compareNames = (a: string, b: string) => a.localeCompare(b, undefined, { sensitivity: 'base', numeric: true })
const byName = (a: TreeField, b: TreeField) => compareNames(a.item.name, b.item.name)

/**
 * The folders of a display folder, each as its path of names: `;` separates folders (the field
 * shows in each), `\` nests them (`Sales\Margins`). Blank names are skipped; a folder listed
 * twice (ignoring case) counts once.
 */
export function folderPaths(displayFolder: string | null | undefined): string[][] {
  if (!displayFolder) return []
  const seen = new Set<string>()
  const paths: string[][] = []
  for (const folder of displayFolder.split(';')) {
    const parts = folder
      .split('\\')
      .map((p) => p.trim())
      .filter((p) => p !== '')
    const key = parts.join('\\').toLowerCase()
    if (parts.length === 0 || seen.has(key)) continue
    seen.add(key)
    paths.push(parts)
  }
  return paths
}

/**
 * `fields` (sorted) arranged in their display folders, as the Data pane shows them: at each level
 * the folders first, sorted by name, then the fields in their order. Folder names match ignoring
 * case; the first spelling is shown. A folder's `path` is its names joined with `\`.
 */
export function folderTree(fields: TreeField[], folderOf: (field: TreeField) => string | null | undefined = (f) => f.item.displayFolder): TreeNode[] {
  interface Folder {
    name: string
    path: string
    folders: Map<string, Folder>
    fields: TreeField[]
  }
  const root: Folder = { name: '', path: '', folders: new Map(), fields: [] }
  for (const field of fields) {
    const paths = folderPaths(folderOf(field))
    if (paths.length === 0) root.fields.push(field)
    for (const parts of paths) {
      let at = root
      for (const part of parts) {
        const key = part.toLowerCase()
        let next = at.folders.get(key)
        if (!next) {
          next = { name: part, path: at.path ? `${at.path}\\${part}` : part, folders: new Map(), fields: [] }
          at.folders.set(key, next)
        }
        at = next
      }
      at.fields.push(field)
    }
  }
  const nodes = (folder: Folder): TreeNode[] => [
    ...[...folder.folders.values()].sort((a, b) => compareNames(a.name, b.name)).map((f): TreeNode => ({ kind: 'folder', name: f.name, path: f.path, nodes: nodes(f) })),
    ...folder.fields.map((field): TreeNode => ({ kind: 'field', field })),
  ]
  return nodes(root)
}

/** The object ids of the fields in `nodes` in display order, skipping folders `isOpen` rejects. */
export function visibleFieldIds(nodes: TreeNode[], isOpen: (path: string) => boolean): number[] {
  const ids: number[] = []
  for (const node of nodes) {
    if (node.kind === 'field') ids.push(node.field.item.id)
    else if (isOpen(node.path)) ids.push(...visibleFieldIds(node.nodes, isOpen))
  }
  return ids
}

/** Ctrl+click in the Data pane: `id` joins the multi-selection `ids`, or leaves it. */
export function toggleId(ids: readonly number[], id: number): number[] {
  return ids.includes(id) ? ids.filter((x) => x !== id) : [...ids, id]
}

/**
 * Shift+click in the Data pane: the fields from `anchor` to `id` in display `order` (either way);
 * just `id` when the anchor is not shown.
 */
export function rangeIds(order: readonly number[], anchor: number, id: number): number[] {
  const from = order.indexOf(anchor)
  const to = order.indexOf(id)
  if (from < 0 || to < 0) return [id]
  return order.slice(Math.min(from, to), Math.max(from, to) + 1)
}

/**
 * Data-pane rows: tables with their measures, columns and hierarchies sorted by name (as Power
 * BI Desktop does) in their display folders, filtered by `query` (table, field or source-column
 * names, case-insensitive). With the 	ranslations of the culture View as shows (M11.7), fields
 * sort and match by their captions too and sit in their translated display folders.
 */
export function treeTables(tree: ModelTreeDto, query: string, showHidden: boolean, translations: Translations | null = null): TreeTable[] {
  const q = query.trim().toLowerCase()
  const hit = (...names: Array<string | null | undefined>) => names.some((n) => n?.toLowerCase().includes(q))
  return tree.tables
    .filter((t) => showHidden || !t.hidden)
    .map((table) => {
      const caption = (f: TreeField) => captionOf(translations, f.kind, table.name, f.item.name)
      const shown = (f: TreeField) => caption(f) ?? f.item.name
      const tableMatches = !q || hit(table.name, captionOf(translations, 'table', null, table.name))
      const fields: TreeField[] = [
        ...table.measures.map((item): TreeField => ({ kind: 'measure', item })),
        ...table.columns.filter((c) => c.kind !== 'rowNumber').map((item): TreeField => ({ kind: 'column', item })),
        ...table.hierarchies.map((item): TreeField => ({ kind: 'hierarchy', item })),
      ]
        .filter((f) => showHidden || !f.item.hidden)
        .filter((f) => tableMatches || hit(f.item.name, caption(f), f.kind === 'column' ? f.item.sourceColumn : null))
        .sort(translations ? (a, b) => compareNames(shown(a), shown(b)) : byName)
      const folderOf = (f: TreeField) => (translations ? (displayFolderOf(translations, f.kind, table.name, f.item.name) ?? f.item.displayFolder) : f.item.displayFolder)
      return { table, fields, nodes: folderTree(fields, folderOf), tableMatches }
    })
    .filter((t) => t.tableMatches || t.fields.length > 0)
}

/** Tooltip text: the source name when it differs from the display name, then extra lines. */
export function nameTooltip(name: string, source: string | null | undefined, ...extra: Array<string | null | undefined>): string {
  const lines: string[] = []
  if (source && source !== name) lines.push(`Source: ${source}`)
  for (const e of extra) if (e) lines.push(e)
  return lines.join('\n')
}

/** Tooltip of a projected field: display name, model reference and role. */
export function fieldTooltip(f: FieldDto): string {
  return [`${f.role}: ${f.displayName}`, `Source: ${f.sourceName}`, f.aggregation ? `Aggregation: ${f.aggregation}` : '']
    .filter(Boolean)
    .join('\n')
}

/** Table that owns an object (table itself, column, measure, partition, hierarchy or level). */
export function ownerTables(tree: ModelTreeDto): Map<number, TableDto> {
  const owners = new Map<number, TableDto>()
  for (const t of tree.tables) {
    owners.set(t.id, t)
    for (const c of t.columns) owners.set(c.id, t)
    for (const m of t.measures) owners.set(m.id, t)
    for (const p of t.partitions) owners.set(p.id, t)
    for (const h of t.hierarchies) {
      owners.set(h.id, t)
      for (const l of h.levels) owners.set(l.id, t)
    }
  }
  return owners
}

/** The hierarchy `id` is, or whose level it is, with its table; `level` is set for a level. */
export function findHierarchy(tree: ModelTreeDto, id: number): { table: TableDto; hierarchy: HierarchyDto; level: LevelDto | null } | null {
  for (const table of tree.tables) {
    for (const hierarchy of table.hierarchies) {
      if (hierarchy.id === id) return { table, hierarchy, level: null }
      const level = hierarchy.levels.find((l) => l.id === id)
      if (level) return { table, hierarchy, level }
    }
  }
  return null
}

export const CARDINALITY: Record<RelationshipCardinality, { short: string; long: string }> = {
  manyToOne: { short: '*:1', long: 'Many to one' },
  oneToMany: { short: '1:*', long: 'One to many' },
  oneToOne: { short: '1:1', long: 'One to one' },
  manyToMany: { short: '*:*', long: 'Many to many' },
  unknown: { short: '?', long: 'Unknown cardinality' },
}

export const CROSS_FILTER: Record<CrossFilterDirection, string> = {
  single: 'Single direction',
  both: 'Both directions',
  automatic: 'Automatic',
  unknown: 'Unknown direction',
}

/** DAX table reference: `Orders`, `'Web Sessions'`. */
export function daxTableRef(table: string): string {
  return /^[A-Za-z_][A-Za-z0-9_]*$/.test(table) ? table : `'${table.replaceAll("'", "''")}'`
}

/** DAX column reference: `Orders[Status]`, `'Web Sessions'[Device]`. */
export function daxColumnRef(table: string, column: string): string {
  return `${daxTableRef(table)}[${column.replaceAll(']', ']]')}]`
}

/** An entry of the Queries view: an M query, parameter or DAX expression with its code. */
export interface QueryItem {
  /** Object to select (partition, expression, measure, column or table). */
  id: number
  name: string
  section: 'M queries' | 'Parameters' | 'Measures (DAX)' | 'Calculated columns (DAX)' | 'Calculated tables (DAX)' | 'Other'
  subtitle: string
  language: CodeLanguage
  code: string
}

export const QUERY_SECTIONS: ReadonlyArray<QueryItem['section']> = [
  'M queries',
  'Parameters',
  'Measures (DAX)',
  'Calculated columns (DAX)',
  'Calculated tables (DAX)',
  'Other',
]

export function queryItems(tree: ModelTreeDto): QueryItem[] {
  const items: QueryItem[] = []
  for (const e of tree.expressions) {
    items.push({
      id: e.id,
      name: e.name,
      section: e.isParameter ? 'Parameters' : e.language === 'm' ? 'M queries' : 'Other',
      subtitle: e.isParameter
        ? `Parameter${e.parameterType ? ` · ${e.parameterType}` : ''}`
        : `Shared ${e.language === 'm' ? 'M' : e.language.toUpperCase()} expression`,
      language: e.language,
      code: e.expression,
    })
  }
  for (const t of tree.tables) {
    for (const p of t.partitions) {
      if (p.kind === 'calculated') continue
      items.push({
        id: p.id,
        name: t.partitions.length > 1 ? `${t.name} · ${p.name}` : t.name,
        section: p.kind === 'm' ? 'M queries' : 'Other',
        subtitle: `${p.kind === 'm' ? 'M partition' : `${p.sourceType} partition`} of ${t.name} · ${p.mode}`,
        language: p.kind === 'm' ? 'm' : 'text',
        code: p.expression ?? '',
      })
    }
    if (t.expression != null) {
      items.push({
        id: t.id,
        name: t.name,
        section: 'Calculated tables (DAX)',
        subtitle: 'Calculated table',
        language: 'dax',
        code: t.expression,
      })
    }
    for (const m of t.measures) {
      items.push({
        id: m.id,
        name: m.name,
        section: 'Measures (DAX)',
        subtitle: `Measure in ${t.name}${m.formatString ? ` · format ${m.formatString}` : ''}`,
        language: 'dax',
        code: m.expression,
      })
    }
    for (const c of t.columns) {
      if (c.kind !== 'calculated' || c.expression == null) continue
      items.push({
        id: c.id,
        name: `${t.name}[${c.name}]`,
        section: 'Calculated columns (DAX)',
        subtitle: `Calculated column · ${c.dataType}`,
        language: 'dax',
        code: c.expression,
      })
    }
  }
  return items
}
