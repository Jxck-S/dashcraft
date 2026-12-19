// Pure helpers of the field parameter dialog (M11.2): Modeling → New parameter → Fields picks
// measures and columns, orders them and renames their display names, as
// `model.fieldParameter.create` / `.update` parameters. No backend calls, so they are unit-tested
// with `node --test`.

import type { FieldParameterFieldParam, FieldParameterOut } from './ops.gen.ts'

/** Desktop's name of a new field parameter (`Parameter 2`, … when taken). */
export const DEFAULT_NAME = 'Parameter'

export type FieldKind = 'measure' | 'column'

/** A measure or column the dialog offers. */
export interface FieldOption {
  table: string
  field: string
  kind: FieldKind
}

/** A field of the parameter being edited. */
export interface DraftField extends FieldOption {
  displayName: string
}

export interface FieldParameterDraft {
  name: string
  fields: DraftField[]
}

/** The tables the dialog offers fields of (the model tree's shape). */
export interface FieldSource {
  name: string
  kind: string
  columns: { name: string; kind: string; hidden: boolean }[]
  measures: { name: string; hidden: boolean }[]
}

/** Why Modeling → New parameter → Fields cannot run, or `null` when it can. */
export function fieldParameterBlocker(editable: boolean): string | null {
  return editable ? null : 'Field parameters need a document with a local model'
}

const lower = (s: string) => s.toLowerCase()
const same = (a: FieldOption, b: FieldOption) => lower(a.table) === lower(b.table) && lower(a.field) === lower(b.field)

/** The key of a field in lists (`Table[Field]`). */
export function fieldKey(f: FieldOption): string {
  return `${f.table}[${f.field}]`
}

/** The first of `Parameter`, `Parameter 2`, … no table has (names compare case-insensitively). */
export function nextParameterName(tables: readonly string[]): string {
  const taken = new Set(tables.map(lower))
  if (!taken.has(lower(DEFAULT_NAME))) return DEFAULT_NAME
  for (let n = 2; ; n++) {
    const name = `${DEFAULT_NAME} ${n}`
    if (!taken.has(lower(name))) return name
  }
}

/**
 * The measures and visible columns of every local table, by table then measures before columns
 * (as the Fields list of Desktop's dialog), without the parameter's own table.
 */
export function fieldOptions(tables: readonly FieldSource[], exclude: string | null = null): FieldOption[] {
  const out: FieldOption[] = []
  for (const t of tables) {
    if (t.kind === 'remote' || (exclude !== null && lower(t.name) === lower(exclude))) continue
    for (const m of t.measures) if (!m.hidden) out.push({ table: t.name, field: m.name, kind: 'measure' })
    for (const c of t.columns) if (!c.hidden && c.kind !== 'rowNumber') out.push({ table: t.name, field: c.name, kind: 'column' })
  }
  return out
}

/** The options matching `query` (case-insensitive, in the table or field name). */
export function filterOptions(options: readonly FieldOption[], query: string): FieldOption[] {
  const q = lower(query.trim())
  return q === '' ? [...options] : options.filter((o) => lower(o.field).includes(q) || lower(o.table).includes(q))
}

/** The dialog's starting state: the parameter's fields in order, or a new parameter's name. */
export function draftOf(info: FieldParameterOut | null, tables: readonly string[]): FieldParameterDraft {
  if (!info) return { name: nextParameterName(tables), fields: [] }
  return {
    name: info.name,
    fields: info.fields.map((f) => ({ table: f.table, field: f.field, kind: f.kind === 'column' ? 'column' : 'measure', displayName: f.displayName })),
  }
}

/** `draft` with `option` added at the end (display name: its name); unchanged when it is listed. */
export function addField(draft: FieldParameterDraft, option: FieldOption): FieldParameterDraft {
  if (draft.fields.some((f) => same(f, option))) return draft
  return { ...draft, fields: [...draft.fields, { ...option, displayName: option.field }] }
}

/** `draft` without field `index`. */
export function removeField(draft: FieldParameterDraft, index: number): FieldParameterDraft {
  if (index < 0 || index >= draft.fields.length) return draft
  return { ...draft, fields: draft.fields.filter((_, i) => i !== index) }
}

/** `draft` with field `index` moved one step up (`-1`) or down (`1`); unchanged at the edges. */
export function moveField(draft: FieldParameterDraft, index: number, delta: -1 | 1): FieldParameterDraft {
  const to = index + delta
  if (index < 0 || index >= draft.fields.length || to < 0 || to >= draft.fields.length) return draft
  const fields = [...draft.fields]
  const [moved] = fields.splice(index, 1)
  if (moved) fields.splice(to, 0, moved)
  return { ...draft, fields }
}

/** `draft` with field `index` shown as `displayName`. */
export function renameField(draft: FieldParameterDraft, index: number, displayName: string): FieldParameterDraft {
  if (index < 0 || index >= draft.fields.length) return draft
  return { ...draft, fields: draft.fields.map((f, i) => (i === index ? { ...f, displayName } : f)) }
}

/**
 * What stops OK, or `null`: a blank or taken name (new parameters), no fields, or a blank,
 * multi-line or repeated display name.
 */
export function draftProblem(draft: FieldParameterDraft, taken: readonly string[], editing: boolean): string | null {
  const name = draft.name.trim()
  if (!editing) {
    if (name === '' || /[\r\n]/.test(name)) return 'Enter a name for the parameter.'
    if (taken.some((t) => lower(t) === lower(name))) return `The model already has a table '${name}'.`
  }
  if (draft.fields.length === 0) return 'Add at least one field.'
  const seen = new Set<string>()
  for (const f of draft.fields) {
    const d = f.displayName.trim()
    if (d === '' || /[\r\n]/.test(d)) return `Enter a display name for ${fieldKey(f)}.`
    if (seen.has(lower(d))) return `Two fields are shown as '${d}': give each its own display name.`
    seen.add(lower(d))
  }
  return null
}

/** The `fields` of `model.fieldParameter.create` / `.update`, in order. */
export function fieldParams(draft: FieldParameterDraft): FieldParameterFieldParam[] {
  return draft.fields.map((f) => ({ table: f.table, field: f.field, displayName: f.displayName.trim() }))
}
