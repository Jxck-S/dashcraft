// Tests of the Formatting controls (src/lib/formatString.ts) and the KPI dialog's draft
// (src/lib/kpi.ts): which controls show for a format, the `FormatSpec` each control change
// makes, the edits of a measure's dynamic format string, and a KPI read into the dialog and back
// into `model.measure.kpi.set` parameters. Run by `npm test`.

import assert from 'node:assert/strict'
import { test } from 'node:test'
import type { FormatControlsDto } from '../src/lib/bindings.ts'
import {
  DYNAMIC,
  dynamicEdit,
  dynamicStart,
  formatChange,
  formatExpressionEdit,
  formatFields,
  formatKinds,
  formatOptions,
  measureFormatEdit,
  setCurrency,
  setThousands,
  stepDecimals,
  togglePercent,
  type FormatCatalog,
  type FormatState,
} from '../src/lib/formatString.ts'
import { kpiDraft, kpiParams } from '../src/lib/kpi.ts'

const CATALOG: FormatCatalog = {
  currencies: [
    { tag: 'en-US', label: '$ English (United States)', symbol: '$', example: '$123.00', formatString: '\\$#,0.00;(\\$#,0.00);\\$#,0.00' },
    { tag: 'de-DE', label: '€ German (Germany)', symbol: '€', example: '123,00 €', formatString: '#,0.00 \\€;-#,0.00 \\€;#,0.00 \\€' },
  ],
  dateTimeFormats: [
    { formatString: 'General Date', sample: '3/14/2001 1:30:55 PM', date: true, time: true },
    { formatString: 'Short Date', sample: '3/14/2001', date: true, time: false },
  ],
}

const controls = (kind: FormatControlsDto['kind'], decimals: number | null = null, thousands = false, currency: string | null = null): FormatControlsDto => ({ kind, decimals, thousands, currency })
const measure = (c: FormatControlsDto, formatString: string | null = null, dynamic = false): FormatState => ({ owner: { kind: 'measure', dynamic }, controls: c, formatString })
const column = (c: FormatControlsDto, dataType: string, formatString: string | null = null): FormatState => ({ owner: { kind: 'column', dataType }, controls: c, formatString })

test('the Format list follows the data type; Custom only when current; Dynamic for measures', () => {
  assert.deepEqual(formatKinds({ kind: 'column', dataType: 'string' }, 'general'), ['general'])
  assert.deepEqual(formatKinds({ kind: 'column', dataType: 'dateTime' }, 'general'), ['general', 'dateTime'])
  assert.deepEqual(formatKinds({ kind: 'column', dataType: 'int64' }, 'custom'), ['general', 'wholeNumber', 'decimalNumber', 'currency', 'percentage', 'scientific', 'custom'])
  const options = formatOptions({ kind: 'measure', dynamic: false }, controls('general'))
  assert.deepEqual(options.at(-1), { value: DYNAMIC, label: 'Dynamic' })
  assert.ok(options.some((o) => o.value === 'dateTime'))
  assert.ok(!options.some((o) => o.value === 'custom'))
})

test('the Properties pane shows the controls that apply to the format', () => {
  const currency = formatFields(measure(controls('currency', 2, true, 'de-DE'), '#,0.00 \\€;-#,0.00 \\€;#,0.00 \\€'), CATALOG)
  assert.equal(currency.kind, 'currency')
  assert.equal(currency.currency, 'de-DE')
  assert.equal(currency.decimals, '2')
  assert.equal(currency.thousands, 'true')
  assert.equal(currency.dateTime, null)
  const auto = formatFields(measure(controls('currency', null, true, 'fr-CH'), '#,0.###############'), CATALOG)
  assert.equal(auto.decimals, '')
  assert.deepEqual(auto.currencyOptions[0], { value: 'fr-CH', label: 'fr-CH' })
  const date = formatFields(column(controls('dateTime'), 'dateTime', 'yyyy-mm-dd'), CATALOG)
  assert.equal(date.dateTime, 'yyyy-mm-dd')
  assert.deepEqual(date.dateTimeOptions[0], { value: 'yyyy-mm-dd', label: 'yyyy-mm-dd' })
  assert.equal(date.decimals, null)
  assert.equal(date.thousands, null)
  const dynamic = formatFields(measure(controls('general'), null, true), CATALOG)
  assert.equal(dynamic.kind, DYNAMIC)
  assert.equal(dynamic.decimals, null)
  assert.equal(dynamic.thousands, null)
})

test('each Format choice gives the spec of its preset', () => {
  const general = measure(controls('general'))
  assert.equal(formatChange(general, 'kind', 'general', CATALOG), null)
  assert.deepEqual(formatChange(general, 'kind', 'wholeNumber', CATALOG), { spec: { kind: 'wholeNumber', thousands: false } })
  assert.deepEqual(formatChange(general, 'kind', 'decimalNumber', CATALOG), { spec: { kind: 'decimalNumber', decimals: 2, thousands: false } })
  assert.deepEqual(formatChange(general, 'kind', 'currency', CATALOG), { spec: { kind: 'currency', currency: 'en-US', decimals: 2, thousands: true } })
  assert.deepEqual(formatChange(general, 'kind', 'scientific', CATALOG), { spec: { kind: 'scientific', decimals: 2 } })
  assert.deepEqual(formatChange(general, 'kind', 'dateTime', CATALOG), { spec: { kind: 'dateTime', formatString: 'General Date' } })
  assert.deepEqual(formatChange(measure(controls('decimalNumber', 3, true)), 'kind', 'percentage', CATALOG), { spec: { kind: 'percentage', decimals: 3, thousands: true } })
  assert.deepEqual(formatChange(general, 'kind', DYNAMIC, CATALOG), { dynamic: true })
})

test('leaving Dynamic applies a format even of the current kind', () => {
  const dynamic = measure(controls('general'), null, true)
  assert.equal(formatChange(dynamic, 'kind', DYNAMIC, CATALOG), null)
  assert.deepEqual(formatChange(dynamic, 'kind', 'general', CATALOG), { spec: { kind: 'general' } })
  assert.deepEqual(measureFormatEdit(4, { kind: 'general' }, true), { type: 'updateMeasure', measureId: 4, format: { kind: 'general' }, formatStringDefinition: '' })
  assert.deepEqual(measureFormatEdit(4, { kind: 'general' }, false), { type: 'updateMeasure', measureId: 4, format: { kind: 'general' } })
})

test('currency, thousands, percent and decimal buttons', () => {
  const currency = controls('currency', 2, true, 'en-US')
  assert.equal(setCurrency(currency, 'en-US'), null)
  assert.deepEqual(setCurrency(currency, 'de-DE'), { kind: 'currency', decimals: 2, thousands: true, currency: 'de-DE' })
  assert.deepEqual(setCurrency(controls('wholeNumber', null, true), 'de-DE'), { kind: 'currency', currency: 'de-DE', decimals: 2, thousands: true })
  assert.deepEqual(setThousands(controls('general'), true), { kind: 'wholeNumber', thousands: true })
  assert.equal(setThousands(controls('general'), false), null)
  assert.deepEqual(setThousands(controls('decimalNumber', 1, true), false), { kind: 'decimalNumber', decimals: 1, thousands: false })
  assert.equal(setThousands(controls('scientific', 2), true), null)
  assert.deepEqual(togglePercent(controls('decimalNumber', 1, false)), { kind: 'percentage', decimals: 1, thousands: false })
  assert.deepEqual(togglePercent(controls('percentage', 0, false)), { kind: 'decimalNumber', decimals: 0, thousands: false })
  assert.equal(togglePercent(controls('dateTime')), null)
  assert.deepEqual(stepDecimals(controls('general'), 1), { kind: 'decimalNumber', decimals: 1, thousands: false })
  assert.deepEqual(stepDecimals(controls('wholeNumber', null, true), 1), { kind: 'decimalNumber', decimals: 1, thousands: true })
  assert.equal(stepDecimals(controls('wholeNumber'), -1), null)
  assert.deepEqual(stepDecimals(controls('currency', null, true, 'de-DE'), -1), { kind: 'currency', decimals: 1, thousands: true, currency: 'de-DE' })
  assert.equal(stepDecimals(controls('decimalNumber', 15), 1), null)
})

test('decimal places are a whole number from 0 to 15', () => {
  const state = measure(controls('decimalNumber', 2, true))
  assert.deepEqual(formatChange(state, 'decimals', '4', CATALOG), { spec: { kind: 'decimalNumber', decimals: 4, thousands: true } })
  assert.equal(formatChange(state, 'decimals', '2', CATALOG), null)
  for (const bad of ['', '-1', '16', '1.5', 'Auto']) assert.ok(formatChange(state, 'decimals', bad, CATALOG) && 'error' in (formatChange(state, 'decimals', bad, CATALOG) as object))
  assert.deepEqual(formatChange(measure(controls('general')), 'decimals', '0', CATALOG), { spec: { kind: 'wholeNumber', thousands: false } })
})

test('a dynamic format starts from the static format string as DAX text', () => {
  assert.equal(dynamicStart('\\$#,0.00;(\\$#,0.00);\\$#,0.00'), '"\\$#,0.00;(\\$#,0.00);\\$#,0.00"')
  assert.equal(dynamicStart('0 "units"'), '"0 ""units"""')
  assert.equal(dynamicStart(null), '"General Number"')
  assert.deepEqual(dynamicEdit(7, '0.0'), { type: 'updateMeasure', measureId: 7, formatStringDefinition: '"0.0"' })
  assert.deepEqual(formatExpressionEdit(7, '  IF([x] > 1, "0", "0.00") \n'), { type: 'updateMeasure', measureId: 7, formatStringDefinition: 'IF([x] > 1, "0", "0.00")' })
})

test('a new KPI starts from the first target measure and 40/80% thresholds', () => {
  const draft = kpiDraft(null, ['Target', 'Budget'])
  assert.equal(draft.targetKind, 'measure')
  assert.equal(draft.targetMeasure, 'Target')
  const out = kpiParams(draft, null)
  assert.deepEqual(out, { ok: true, params: { target: { measure: 'Target' }, status: { thresholds: [0.4, 0.8], direction: 'higherIsBetter', graphic: 'Three Circles Colored' } } })
  assert.equal(kpiDraft(null, []).targetKind, 'value')
})

test('a KPI reads back into the dialog and out unchanged', () => {
  const kpi = {
    targetValue: 1000,
    statusThresholds: { low: 0.29, high: 1, direction: 'lowerIsBetter' as const },
    statusExpression: 'VAR x = 1 RETURN x',
    statusGraphic: 'Traffic Light',
    trendExpression: '1',
    trendGraphic: 'Standard Arrow',
    description: 'Sales KPI',
    targetDescription: 'Budget',
  }
  const draft = kpiDraft(kpi, ['Target'])
  assert.equal(draft.targetKind, 'value')
  assert.equal(draft.targetValue, '1000')
  assert.equal(draft.low, '29')
  assert.equal(draft.high, '100')
  assert.equal(draft.statusKind, 'thresholds')
  assert.equal(draft.trend, true)
  assert.deepEqual(kpiParams(draft, kpi), {
    ok: true,
    params: {
      target: { value: 1000 },
      status: { thresholds: [0.29, 1], direction: 'lowerIsBetter', graphic: 'Traffic Light' },
      trend: { expression: '1', graphic: 'Standard Arrow' },
      description: 'Sales KPI',
      targetDescription: 'Budget',
    },
  })
  const custom = kpiDraft({ statusExpression: 'IF([Total] > 5, 1, -1)', statusGraphic: 'Shapes' }, [])
  assert.equal(custom.statusKind, 'expression')
  assert.deepEqual(kpiParams(custom, null), { ok: true, params: { status: { expression: 'IF([Total] > 5, 1, -1)', graphic: 'Shapes' } } })
})

test('the KPI dialog refuses what model.measure.kpi.set would', () => {
  const draft = kpiDraft(null, ['Target'])
  assert.deepEqual(kpiParams({ ...draft, low: '90', high: '10' }, null), { ok: false, error: 'The low threshold must not be above the high one' })
  assert.equal(kpiParams({ ...draft, targetKind: 'value', targetValue: 'abc' }, null).ok, false)
  assert.equal(kpiParams({ ...draft, trend: true, trendExpression: ' ' }, null).ok, false)
  assert.equal(kpiParams({ ...draft, targetMeasure: '', statusKind: 'expression', statusExpression: '' }, null).ok, false)
  // Without a target the thresholds are values, not percentages.
  assert.deepEqual(kpiParams({ ...draft, targetMeasure: '', low: '5', high: '10' }, null), { ok: true, params: { status: { thresholds: [5, 10], direction: 'higherIsBetter', graphic: 'Three Circles Colored' } } })
})
