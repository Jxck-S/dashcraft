// Pure helpers of the numeric range parameter dialog (M11.3): Modeling → New parameter → Numeric
// range, as `model.whatIf.create` parameters. No backend calls, so they are unit-tested with
// `node --test`. The checks mirror `pbi_core::what_if::validate`.

import type { CreateWhatIfParams, WhatIfDataTypeArg } from './ops.gen.ts'
import { DEFAULT_NAME } from './fieldParameters.ts'

/** Above this many values Power BI Desktop's slicer samples the values evenly. */
export const DESKTOP_VALUE_LIMIT = 1_000
/** DashCraft refuses parameters with more values. */
export const MAX_VALUES = 100_000
const MAX_MAGNITUDE = 1e15

export const DATA_TYPES: { value: WhatIfDataTypeArg; label: string }[] = [
  { value: 'whole', label: 'Whole number' },
  { value: 'decimal', label: 'Decimal number' },
  { value: 'fixed', label: 'Fixed decimal number' },
]

/** The dialog's fields, as typed. */
export interface WhatIfDraft {
  name: string
  dataType: WhatIfDataTypeArg
  minimum: string
  maximum: string
  increment: string
  default: string
  addSlicer: boolean
}

/** Why Modeling → New parameter → Numeric range cannot run, or `null` when it can. */
export function whatIfBlocker(editable: boolean): string | null {
  return editable ? null : 'Numeric range parameters need a document with a local model'
}

/** The first of `Parameter`, `Parameter 2`, … that no table has and whose `<name> Value` no measure has (as the backend numbers it). */
export function nextWhatIfName(tables: readonly string[], measures: readonly string[] = []): string {
  const t = new Set(tables.map((s) => s.toLowerCase()))
  const m = new Set(measures.map((s) => s.toLowerCase()))
  for (let n = 1; ; n++) {
    const name = n === 1 ? DEFAULT_NAME : `${DEFAULT_NAME} ${n}`
    if (!t.has(name.toLowerCase()) && !m.has(`${name} value`.toLowerCase())) return name
  }
}

/** The dialog's starting state: Desktop's defaults (whole numbers 0 to 20 by 1, a slicer). */
export function newDraft(tables: readonly string[], measures: readonly string[] = []): WhatIfDraft {
  return { name: nextWhatIfName(tables, measures), dataType: 'whole', minimum: '0', maximum: '20', increment: '1', default: '', addSlicer: true }
}

/** A typed number (`1,000.5`, ` 2 `); `null` when it is not one, `undefined` when blank. */
export function parseNumber(text: string): number | null | undefined {
  const t = text.trim().replace(/[,\s]/g, '')
  if (t === '') return undefined
  if (!/^[-+]?(\d+\.?\d*|\.\d+)(e[-+]?\d+)?$/i.test(t)) return null
  const n = Number(t)
  return Number.isFinite(n) ? n : null
}

/** How many values `minimum` to `maximum` by `increment` makes (the last kept when reached exactly). */
export function valueCount(minimum: number, maximum: number, increment: number): number {
  return Math.floor((maximum - minimum) / increment + 1e-9) + 1
}

const decimals = (v: number) => {
  const s = String(v)
  if (/e/i.test(s)) return Infinity
  const dot = s.indexOf('.')
  return dot < 0 ? 0 : s.length - dot - 1
}

/** The checked numbers of `draft`, or why OK is refused. */
export function checkDraft(
  draft: WhatIfDraft,
  tables: readonly string[],
  measures: readonly string[] = [],
): { problem: string } | { params: Omit<CreateWhatIfParams, 'docId'>; count: number } {
  const name = draft.name.trim()
  if (name === '' || /[\r\n]/.test(name)) return { problem: 'Enter a name for the parameter.' }
  const lower = name.toLowerCase()
  if (tables.some((t) => t.toLowerCase() === lower)) return { problem: `The model already has a table '${name}'.` }
  if (measures.some((m) => m.toLowerCase() === `${lower} value`)) return { problem: `The model already has a measure '${name} Value'.` }
  const fields = [
    ['Minimum', draft.minimum],
    ['Maximum', draft.maximum],
    ['Increment', draft.increment],
  ] as const
  const numbers: number[] = []
  for (const [label, text] of fields) {
    const n = parseNumber(text)
    if (n == null) return { problem: `Enter a number for ${label}.` }
    numbers.push(n)
  }
  const [minimum, maximum, increment] = numbers as [number, number, number]
  const def = parseNumber(draft.default)
  if (def === null) return { problem: 'Default is not a number: enter one or leave it blank.' }
  const all = def === undefined ? numbers : [...numbers, def]
  if (all.some((v) => Math.abs(v) > MAX_MAGNITUDE)) return { problem: 'The numbers must be between -1E15 and 1E15.' }
  if (draft.dataType === 'whole' && all.some((v) => !Number.isInteger(v))) return { problem: 'A whole number parameter takes whole numbers only.' }
  if (draft.dataType === 'fixed' && all.some((v) => decimals(v) > 4)) return { problem: 'A fixed decimal number has at most four decimals.' }
  if (minimum > maximum) return { problem: 'The minimum is greater than the maximum.' }
  if (!(increment > 0)) return { problem: 'The increment must be greater than 0.' }
  if (def !== undefined && (def < minimum || def > maximum)) return { problem: 'The default is outside the range from the minimum to the maximum.' }
  const count = valueCount(minimum, maximum, increment)
  if (count > MAX_VALUES) return { problem: `The parameter would have ${count.toLocaleString('en-US')} values: at most ${MAX_VALUES.toLocaleString('en-US')}.` }
  return {
    params: { name, dataType: draft.dataType, minimum, maximum, increment, default: def ?? null, addSlicer: draft.addSlicer },
    count,
  }
}

/** A note on the number of values: more than Desktop's slicer shows, or `null`. */
export function countNote(count: number): string | null {
  return count > DESKTOP_VALUE_LIMIT ? `${count.toLocaleString('en-US')} values: Power BI Desktop's slicer shows at most ${DESKTOP_VALUE_LIMIT.toLocaleString('en-US')} and samples the rest.` : null
}
