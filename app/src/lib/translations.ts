// Translations and cultures (M11.7): the objects the Translations dialog lists, the
// `model.translation.set` parameters of an edit, and the captions the Data pane shows when View
// as shows a culture. A culture only relabels: it restricts no query. No backend calls, so they
// are unit-tested with `node --test`.

import type { CultureOut, TranslatableObjectOut, TranslationKindOut, TranslationOut, TranslationSetParams, ViewAsOut } from './ops.gen.ts'

/** A translated property, as the dialog's grid columns list them. */
export type TranslationProperty = 'caption' | 'description' | 'displayFolder'

/** An object's translations by [`translationKey`]. */
export type Translations = Map<string, TranslationOut>

/** The object a translation is about: its kind, name and, for a member, its table (and hierarchy). */
export type TranslationRef = Pick<TranslationOut, 'kind' | 'table' | 'hierarchy' | 'name'>

const lower = (s: string | null | undefined) => (s ?? '').toLowerCase()
const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase()

/** The key of an object (case-insensitive, as model names are). */
export function translationKey(ref: TranslationRef): string {
  const table = ref.kind === 'model' || ref.kind === 'table' ? '' : lower(ref.table)
  const hierarchy = ref.kind === 'level' ? lower(ref.hierarchy) : ''
  return [ref.kind, table, hierarchy, ref.kind === 'model' ? '' : lower(ref.name)].join('\u0000')
}

/** The translations of a culture by object. */
export function translationIndex(translations: readonly TranslationOut[] | null | undefined): Translations {
  return new Map((translations ?? []).map((t) => [translationKey(t), t]))
}

/** The translations of the culture View as shows, or `null` when the view shows no culture. */
export function viewTranslations(viewAs: Pick<ViewAsOut, 'active' | 'culture' | 'translations'> | null | undefined): Translations | null {
  return viewAs?.active && viewAs.culture ? translationIndex(viewAs.translations) : null
}

function value(translations: Translations | null | undefined, ref: TranslationRef, property: TranslationProperty): string | null {
  const v = translations?.get(translationKey(ref))?.[property]
  return v && v.trim() !== '' ? v : null
}

/** The translated caption of an object (`null`: none, the Data pane shows its name). */
export function captionOf(translations: Translations | null | undefined, kind: TranslationKindOut, table: string | null, name: string, hierarchy: string | null = null): string | null {
  return value(translations, { kind, table, hierarchy, name }, 'caption')
}

/** The translated display folder of a column, measure or hierarchy (`null`: none). */
export function displayFolderOf(translations: Translations | null | undefined, kind: TranslationKindOut, table: string, name: string): string | null {
  return value(translations, { kind, table, hierarchy: null, name }, 'displayFolder')
}

/** "Name: Total Sales" for the tooltip of an object shown with its caption (null without one). */
export function captionTooltip(name: string, caption: string | null): string | null {
  return caption && caption !== name ? `Name: ${name}` : null
}

/** How the dialog names an object: `Model`, `'Orders'`, `'Orders'[Total Sales]`, `'Date'[Calendar] › Year`. */
export function objectLabel(o: TranslationRef): string {
  switch (o.kind) {
    case 'model':
      return 'Model'
    case 'table':
      return `'${o.name}'`
    case 'level':
      return `'${o.table ?? ''}'[${o.hierarchy ?? ''}] › ${o.name}`
    default:
      return `'${o.table ?? ''}'[${o.name}]`
  }
}

/** The kind as the dialog shows it. */
export function kindLabel(kind: TranslationKindOut): string {
  return { model: 'Model', table: 'Table', column: 'Column', measure: 'Measure', hierarchy: 'Hierarchy', level: 'Level' }[kind]
}

/** The properties an object can have translated (a display folder only for columns, measures and hierarchies). */
export function propertiesOf(o: Pick<TranslatableObjectOut, 'hasDisplayFolder'>): TranslationProperty[] {
  return o.hasDisplayFolder ? ['caption', 'description', 'displayFolder'] : ['caption', 'description']
}

/** The property as the grid's column header names it. */
export function propertyLabel(property: TranslationProperty): string {
  return { caption: 'Caption', description: 'Description', displayFolder: 'Display folder' }[property]
}

/** The translated `property` of `o` in `translations` (`''` when untranslated). */
export function translatedValue(translations: Translations, o: TranslationRef, property: TranslationProperty): string {
  return translations.get(translationKey(o))?.[property] ?? ''
}

/** `model.translation.set` parameters setting (or, blank, clearing) one property of `o`. */
export function translationParams(docId: string, culture: string, o: TranslationRef, property: TranslationProperty, text: string): TranslationSetParams {
  const params: TranslationSetParams = { docId, culture }
  switch (o.kind) {
    case 'model':
      break
    case 'table':
      params.table = o.name
      break
    case 'column':
      params.table = o.table
      params.column = o.name
      break
    case 'measure':
      params.table = o.table
      params.measure = o.name
      break
    case 'hierarchy':
      params.table = o.table
      params.hierarchy = o.name
      break
    case 'level':
      params.table = o.table
      params.hierarchy = o.hierarchy
      params.level = o.name
      break
  }
  params[property] = text.trim() === '' ? null : text
  return params
}

/**
 * The objects the grid lists: those whose name, table or translation contains `query` (any
 * case), only the untranslated ones (no caption) with `untranslatedOnly`, hidden ones only with
 * `showHidden`.
 */
export function visibleObjects(
  objects: readonly TranslatableObjectOut[],
  translations: Translations,
  query: string,
  untranslatedOnly: boolean,
  showHidden: boolean,
): TranslatableObjectOut[] {
  const q = query.trim().toLowerCase()
  return objects.filter((o) => {
    if (!showHidden && o.hidden) return false
    const t = translations.get(translationKey(o))
    if (untranslatedOnly && t?.caption) return false
    if (!q) return true
    return [o.name, o.table, o.hierarchy, t?.caption, t?.description, t?.displayFolder].some((s) => s?.toLowerCase().includes(q))
  })
}

/** How many of `objects` have a caption in `culture` ("12 of 40 captions"). */
export function captionCount(culture: Pick<CultureOut, 'translations'>, objects: readonly TranslatableObjectOut[]): number {
  const translations = translationIndex(culture.translations)
  return objects.filter((o) => !!translations.get(translationKey(o))?.caption).length
}

/** Why `name` cannot be a new culture's name (null when it can): a language tag such as `pt-PT`, not taken. */
export function cultureNameError(name: string, cultures: readonly Pick<CultureOut, 'name'>[]): string | null {
  const n = name.trim()
  if (n === '') return 'Enter a culture such as pt-PT'
  if (!/^[A-Za-z]{2,3}(-[A-Za-z0-9]{1,8})*$/.test(n) || n.length > 85) return `'${n}' is not a culture name such as pt-PT or de-DE`
  if (cultures.some((c) => same(c.name, n))) return `The model already has the culture '${n}'`
  return null
}
