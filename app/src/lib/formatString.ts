// Desktop's Formatting controls of a measure or column (Measure tools / Column tools → Formatting
// and the Properties pane; M10.3, M10.4): the Format preset, the currency, the date/time format,
// the thousands separator, the percentage and the decimal places, plus a measure's dynamic format
// string. The registry reads a format string back into the controls (`FormatControlsDto`); each
// control here gives the `FormatSpec` the registry turns into Desktop's format string and
// `PBI_FormatHint` (`updateMeasure` / `updateColumn` `format`), or nothing when it changes nothing.
// No backend calls, so they are unit-tested with `node --test`.

import type { FormatControlsDto, FormatKindDto } from './bindings.ts'
import type { CurrencyOut, DateTimeFormatOut, EditOperation, FormatSpec } from './ops.gen.ts'

/** A select option. */
export interface FormatOption {
  value: string
  label: string
}

/** The most decimal places a format takes. */
export const MAX_DECIMALS = 15

/** The Format list's value of a measure with a dynamic format string. */
export const DYNAMIC = 'dynamic'

export const KIND_LABELS: Record<FormatKindDto, string> = {
  general: 'General',
  wholeNumber: 'Whole number',
  decimalNumber: 'Decimal number',
  currency: 'Currency',
  percentage: 'Percentage',
  scientific: 'Scientific',
  dateTime: 'Date/time',
  custom: 'Custom',
}

/** What the controls format: a measure (every kind, and Dynamic) or a column of a data type. */
export type FormatOwner = { kind: 'measure'; dynamic: boolean } | { kind: 'column'; dataType: string }

/** The lists of `model.format.catalog` the controls show. */
export interface FormatCatalog {
  currencies: CurrencyOut[]
  dateTimeFormats: DateTimeFormatOut[]
}

/** A measure's or column's format: its owner, the controls read back and the format string. */
export interface FormatState {
  owner: FormatOwner
  controls: FormatControlsDto
  formatString: string | null
}

/** The controls a change comes from. */
export type FormatControl = 'kind' | 'currency' | 'dateTime' | 'decimals' | 'thousands'

/** What a control does: a new format, Format → Dynamic, a refusal to show, or nothing. */
export type FormatChange = { spec: FormatSpec } | { dynamic: true } | { error: string } | null

const NUMBER_KINDS: FormatKindDto[] = ['wholeNumber', 'decimalNumber', 'currency', 'percentage', 'scientific']
const NUMBER_TYPES = ['int64', 'double', 'decimal']
const DECIMAL_KINDS: FormatKindDto[] = ['decimalNumber', 'currency', 'percentage', 'scientific']
const THOUSANDS_KINDS: FormatKindDto[] = ['wholeNumber', 'decimalNumber', 'currency', 'percentage']
const DEFAULT_CURRENCY = 'en-US'

const isDynamic = (owner: FormatOwner) => owner.kind === 'measure' && owner.dynamic

/** The kinds of the Format list (Custom only when the format is one). */
export function formatKinds(owner: FormatOwner, current: FormatKindDto): FormatKindDto[] {
  let kinds: FormatKindDto[]
  if (owner.kind === 'measure') kinds = ['general', ...NUMBER_KINDS, 'dateTime']
  else if (NUMBER_TYPES.includes(owner.dataType)) kinds = ['general', ...NUMBER_KINDS]
  else if (owner.dataType === 'dateTime') kinds = ['general', 'dateTime']
  else kinds = ['general']
  return kinds.includes(current) ? kinds : [...kinds, current]
}

/** The Format list: the kinds, and Dynamic for a measure. */
export function formatOptions(owner: FormatOwner, controls: FormatControlsDto): FormatOption[] {
  const kinds = formatKinds(owner, controls.kind).map((k) => ({ value: k as string, label: KIND_LABELS[k] }))
  return owner.kind === 'measure' ? [...kinds, { value: DYNAMIC, label: 'Dynamic' }] : kinds
}

/** The Format list's value. */
export function formatValue(owner: FormatOwner, controls: FormatControlsDto): string {
  return isDynamic(owner) ? DYNAMIC : controls.kind
}

/** The decimal places a number format keeps when its kind changes (2 from General and whole numbers). */
function keptDecimals(c: FormatControlsDto): number {
  return DECIMAL_KINDS.includes(c.kind) && c.decimals != null ? c.decimals : 2
}

/** The spec of a number format as it is. */
function specOf(c: FormatControlsDto): FormatSpec {
  const spec: FormatSpec = { kind: c.kind }
  if (c.decimals != null) spec.decimals = c.decimals
  if (c.kind !== 'scientific') spec.thousands = c.thousands
  if (c.kind === 'currency') spec.currency = c.currency ?? DEFAULT_CURRENCY
  return spec
}

/**
 * Format → `kind`. `force`: a measure leaving Dynamic, which needs a format even of its current
 * kind. Custom is typed as a format string, so it is no choice.
 */
export function setKind(c: FormatControlsDto, kind: FormatKindDto, formatString: string | null, catalog: FormatCatalog | null, force = false): FormatSpec | null {
  if (kind === c.kind && !force) return null
  switch (kind) {
    case 'general':
      return { kind }
    case 'wholeNumber':
      return { kind, thousands: c.thousands }
    case 'decimalNumber':
    case 'percentage':
      return { kind, decimals: keptDecimals(c), thousands: c.thousands }
    case 'scientific':
      return { kind, decimals: keptDecimals(c) }
    case 'currency':
      return c.kind === 'currency' ? specOf(c) : { kind, currency: DEFAULT_CURRENCY, decimals: keptDecimals(c), thousands: true }
    case 'dateTime': {
      const string = c.kind === 'dateTime' && formatString ? formatString : catalog?.dateTimeFormats[0]?.formatString
      return string ? { kind, formatString: string } : null
    }
    case 'custom':
      return force && formatString ? { kind, formatString } : null
  }
}

/** The Currency list: `$ English (United States)`, … (an unlisted current culture first). */
export function currencyOptions(catalog: FormatCatalog | null, current: string | null): FormatOption[] {
  const options = (catalog?.currencies ?? []).map((c) => ({ value: c.tag, label: c.label }))
  return current && !options.some((o) => o.value === current) ? [{ value: current, label: current }, ...options] : options
}

/** Currency → `tag`: a currency format of that culture, keeping a currency format's decimals and separator. */
export function setCurrency(c: FormatControlsDto, tag: string): FormatSpec | null {
  if (!tag || (c.kind === 'currency' && (c.currency ?? DEFAULT_CURRENCY) === tag)) return null
  if (c.kind === 'currency') return { ...specOf(c), currency: tag }
  return { kind: 'currency', currency: tag, decimals: keptDecimals(c), thousands: true }
}

/** The Date/time format list: `3/14/2001 (Short Date)`, … (an unlisted current format first). */
export function dateTimeOptions(catalog: FormatCatalog | null, current: string | null): FormatOption[] {
  const options = (catalog?.dateTimeFormats ?? []).map((f) => ({ value: f.formatString, label: f.sample === f.formatString ? f.sample : `${f.sample} (${f.formatString})` }))
  return current && !options.some((o) => o.value === current) ? [{ value: current, label: current }, ...options] : options
}

/** Date/time format → `formatString`. */
export function setDateTime(c: FormatControlsDto, current: string | null, formatString: string): FormatSpec | null {
  return formatString && (c.kind !== 'dateTime' || formatString !== current) ? { kind: 'dateTime', formatString } : null
}

/** Whether the thousands separator applies (General turns into a whole number with it). */
export function thousandsApplies(c: FormatControlsDto): boolean {
  return c.kind === 'general' || THOUSANDS_KINDS.includes(c.kind)
}

/** The "," button and the Properties pane's check box: the thousands separator on or off. */
export function setThousands(c: FormatControlsDto, on: boolean): FormatSpec | null {
  if (c.kind === 'general') return on ? { kind: 'wholeNumber', thousands: true } : null
  if (!THOUSANDS_KINDS.includes(c.kind) || c.thousands === on) return null
  return { ...specOf(c), thousands: on }
}

/** Whether the "%" button applies (number formats and General). */
export function percentApplies(c: FormatControlsDto): boolean {
  return c.kind === 'general' || NUMBER_KINDS.includes(c.kind)
}

/** The "%" button: a percentage, or a percentage back to a decimal number. */
export function togglePercent(c: FormatControlsDto): FormatSpec | null {
  if (!percentApplies(c)) return null
  if (c.kind === 'percentage') return { kind: 'decimalNumber', decimals: c.decimals ?? 2, thousands: c.thousands }
  return { kind: 'percentage', decimals: keptDecimals(c), thousands: c.kind === 'scientific' ? false : c.thousands }
}

/** Whether decimal places apply (number formats and General, whose decimals are automatic). */
export function decimalsApply(c: FormatControlsDto): boolean {
  return c.kind === 'general' || NUMBER_KINDS.includes(c.kind)
}

/** The decimal places shown: a number, or `''` when automatic (General, Desktop's automatic currency). */
export function decimalsValue(c: FormatControlsDto): string {
  if (c.kind === 'wholeNumber') return '0'
  return DECIMAL_KINDS.includes(c.kind) && c.decimals != null ? String(c.decimals) : ''
}

/** Decimal places → `n` (0–15): General and whole numbers with decimals become decimal numbers. */
export function setDecimals(c: FormatControlsDto, n: number): FormatSpec | null {
  if (!decimalsApply(c) || !Number.isInteger(n) || n < 0 || n > MAX_DECIMALS) return null
  if (c.kind === 'general' || c.kind === 'wholeNumber') {
    if (n === 0) return c.kind === 'general' ? { kind: 'wholeNumber', thousands: false } : null
    return { kind: 'decimalNumber', decimals: n, thousands: c.thousands }
  }
  if (c.decimals === n) return null
  return { ...specOf(c), decimals: n }
}

/** The decimal buttons: one place more (`1`) or fewer (`-1`); automatic decimals count as 2, General as 0. */
export function stepDecimals(c: FormatControlsDto, delta: 1 | -1): FormatSpec | null {
  const from = c.kind === 'general' || c.kind === 'wholeNumber' ? 0 : (c.decimals ?? 2)
  return setDecimals(c, from + delta)
}

/** The Properties pane's Formatting fields of a format (`null`: the field is not shown). */
export interface FormatFields {
  kind: string
  kindOptions: FormatOption[]
  currency: string | null
  currencyOptions: FormatOption[]
  dateTime: string | null
  dateTimeOptions: FormatOption[]
  /** Decimal places (`''` automatic). */
  decimals: string | null
  /** The thousands separator (`'true'` or `'false'`). */
  thousands: string | null
}

export function formatFields(state: FormatState, catalog: FormatCatalog | null): FormatFields {
  const { owner, controls: c } = state
  const dynamic = isDynamic(owner)
  const currency = !dynamic && c.kind === 'currency' ? (c.currency ?? DEFAULT_CURRENCY) : null
  const dateTime = !dynamic && c.kind === 'dateTime' ? (state.formatString ?? '') : null
  return {
    kind: formatValue(owner, c),
    kindOptions: formatOptions(owner, c),
    currency,
    currencyOptions: currency === null ? [] : currencyOptions(catalog, currency),
    dateTime,
    dateTimeOptions: dateTime === null ? [] : dateTimeOptions(catalog, dateTime),
    decimals: !dynamic && decimalsApply(c) ? decimalsValue(c) : null,
    thousands: !dynamic && thousandsApplies(c) ? String(c.thousands) : null,
  }
}

const spec = (s: FormatSpec | null): FormatChange => (s ? { spec: s } : null)

/** The change one Formatting control makes with `value` (a list value, a number, `'true'`/`'false'`). */
export function formatChange(state: FormatState, control: FormatControl, value: string, catalog: FormatCatalog | null): FormatChange {
  const { owner, controls: c, formatString } = state
  const dynamic = isDynamic(owner)
  switch (control) {
    case 'kind':
      if (value === DYNAMIC) return owner.kind === 'measure' && !dynamic ? { dynamic: true } : null
      if (!(value in KIND_LABELS)) return { error: `Unknown format '${value}'` }
      return spec(setKind(c, value as FormatKindDto, formatString, catalog, dynamic))
    case 'currency':
      return spec(setCurrency(c, value))
    case 'dateTime':
      return spec(setDateTime(c, formatString, value))
    case 'thousands':
      return spec(setThousands(c, value === 'true'))
    case 'decimals': {
      const text = value.trim()
      const n = Number(text)
      if (text === '' || !Number.isInteger(n) || n < 0 || n > MAX_DECIMALS) return { error: `Decimal places: type a whole number from 0 to ${MAX_DECIMALS}` }
      return spec(setDecimals(c, n))
    }
  }
}

/** A measure's format edit: leaving Dynamic clears its format string expression. */
export function measureFormatEdit(measureId: number, spec: FormatSpec, dynamic: boolean): EditOperation {
  return dynamic ? { type: 'updateMeasure', measureId, format: spec, formatStringDefinition: '' } : { type: 'updateMeasure', measureId, format: spec }
}

/** A column's format edit. */
export function columnFormatEdit(columnId: number, spec: FormatSpec): EditOperation {
  return { type: 'updateColumn', columnId, format: spec }
}

/**
 * Format → Dynamic: the format string expression a measure starts with, its static format string
 * as DAX text (`"General Number"` without one), edited in the formula bar's Format mode.
 */
export function dynamicStart(formatString: string | null): string {
  const s = formatString && formatString.trim() !== '' ? formatString : 'General Number'
  return `"${s.replaceAll('"', '""')}"`
}

/** Format → Dynamic: the edit. */
export function dynamicEdit(measureId: number, formatString: string | null): EditOperation {
  return { type: 'updateMeasure', measureId, formatStringDefinition: dynamicStart(formatString) }
}

/** The formula bar's Format mode: the edit of the format string expression (empty: back to a static format). */
export function formatExpressionEdit(measureId: number, text: string): EditOperation {
  return { type: 'updateMeasure', measureId, formatStringDefinition: text.trim() }
}

/** The undo label of a format change. */
export function formatLabel(kind: 'measure' | 'column', name: string, dynamic = false): string {
  return dynamic ? `Change the format string expression of measure '${name}'` : `Change the format of ${kind} '${name}'`
}
