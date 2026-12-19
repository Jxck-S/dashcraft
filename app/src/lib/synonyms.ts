// Q&A synonyms (M11.8): the Synonyms fields the Properties pane shows for the selected table,
// column or measure (one per culture, as Desktop's Model view edits those of the default
// culture), the terms of a field's text and the `model.synonyms.set` parameters of an edit. No
// backend calls, so they are unit-tested with `node --test`.

import type { ModelSynonymsOut, SynonymCultureOut, SynonymsSetParams } from './ops.gen.ts'

/** The object a field is about: a table, or a column or measure of it. */
export interface SynonymObject {
  table: string
  column?: string
  measure?: string
}

/** One Synonyms field: a culture's synonyms of the object, as comma-separated text. */
export interface SynonymField {
  /** Unique among the fields (the culture name, lower case). */
  key: string
  /** The culture; `null`: the model's default culture, which the first edit adds. */
  culture: string | null
  /** `Synonyms`, or `Synonyms (en-US)` when there are several cultures. */
  label: string
  value: string
  /** Why the field cannot be edited (XML linguistic metadata), or `null`. */
  disabledReason: string | null
}

/** The fallback culture when the model has none (as `model.synonyms.set`). */
export const FALLBACK_CULTURE = 'en-US'

export const XML_REASON = "This culture's linguistic schema is XML (an older model): its synonyms are read-only."

const same = (a: string | null | undefined, b: string | null | undefined) => (a ?? '').toLowerCase() === (b ?? '').toLowerCase()

/** The terms of a Synonyms field: comma-separated, trimmed, blank and repeated (ignoring case) ones dropped. */
export function parseSynonyms(text: string): string[] {
  const out: string[] = []
  for (const part of text.split(',')) {
    const term = part.trim()
    if (term !== '' && !out.some((o) => same(o, term))) out.push(term)
  }
  return out
}

/** A field's text: the terms separated by commas. */
export function formatSynonyms(terms: readonly string[]): string {
  return terms.join(', ')
}

/** The synonyms Q&A uses for `o` in `culture`, from every entity bound to it. */
export function synonymsOf(culture: Pick<SynonymCultureOut, 'entities'>, o: SynonymObject): string[] {
  const field = o.column ?? o.measure ?? null
  const kind = o.column != null ? 'column' : o.measure != null ? 'measure' : 'table'
  const out: string[] = []
  for (const e of culture.entities) {
    if (!same(e.table, o.table)) continue
    if (field === null ? e.field != null : !same(e.field, field)) continue
    if (e.kind != null && e.kind !== kind) continue
    for (const s of e.synonyms) if (!out.some((x) => same(x, s))) out.push(s)
  }
  return out
}

/**
 * The Synonyms fields of `o`: one per culture, the default culture first (also when the model
 * does not have it yet: the first edit adds it). Empty until the synonyms are read.
 */
export function synonymFields(data: ModelSynonymsOut | null | undefined, o: SynonymObject): SynonymField[] {
  if (!data) return []
  const defaultName = data.defaultCulture ?? FALLBACK_CULTURE
  const cultures = [...data.cultures].sort((a, b) => Number(same(b.name, defaultName)) - Number(same(a.name, defaultName)))
  const fields: SynonymField[] = cultures.map((c) => ({
    key: c.name.toLowerCase(),
    culture: c.name,
    label: c.name,
    value: formatSynonyms(synonymsOf(c, o)),
    disabledReason: c.editable ? null : XML_REASON,
  }))
  if (!cultures.some((c) => same(c.name, defaultName))) {
    fields.unshift({ key: defaultName.toLowerCase(), culture: null, label: defaultName, value: '', disabledReason: null })
  }
  return fields.map((f) => ({ ...f, label: fields.length === 1 ? 'Synonyms' : `Synonyms (${f.label})` }))
}

/** The `model.synonyms.set` parameters making `text` the synonyms of `o` in the field's culture. */
export function synonymsParams(docId: string, field: Pick<SynonymField, 'culture'>, o: SynonymObject, text: string): SynonymsSetParams {
  return {
    docId,
    culture: field.culture,
    table: o.table,
    column: o.column ?? null,
    measure: o.measure ?? null,
    synonyms: parseSynonyms(text),
  }
}

/** The status line of an edit: "Set 2 synonyms of 'Orders'[Total Sales] (en-US)". */
export function synonymsMessage(o: SynonymObject, culture: string | null, count: number): string {
  const field = o.column ?? o.measure
  const name = field != null ? `'${o.table}'[${field}]` : `'${o.table}'`
  const where = culture ? ` (${culture})` : ''
  return count === 0 ? `Removed the synonyms of ${name}${where}` : `Set ${count === 1 ? '1 synonym' : `${count} synonyms`} of ${name}${where}`
}
