// The KPI dialog of a measure (M10.4; Measure tools → KPI, the Properties pane): the draft its
// fields edit, read from `model.measure.kpi.get` and turned into `model.measure.kpi.set`'s
// parameters. Power BI Desktop has no KPI editor; this follows Visual Studio's KPI dialog: a
// target (a measure or an absolute value), two thresholds of the value as a percentage of the
// target, a status graphic and an optional trend. No backend calls, so they are unit-tested with
// `node --test`.

import type { KpiDirection, KpiOut, KpiSetParams } from './ops.gen.ts'

export type KpiTargetKind = 'measure' | 'value' | 'expression'
export type KpiStatusKind = 'thresholds' | 'expression'

export interface KpiDraft {
  targetKind: KpiTargetKind
  targetMeasure: string
  targetValue: string
  targetExpression: string
  statusKind: KpiStatusKind
  /** The thresholds: a percentage of the target, or values without a target. */
  low: string
  high: string
  direction: KpiDirection
  statusExpression: string
  statusGraphic: string
  trend: boolean
  trendExpression: string
  trendGraphic: string
  description: string
}

export const DEFAULT_STATUS_GRAPHIC = 'Three Circles Colored'
export const DEFAULT_TREND_GRAPHIC = 'Standard Arrow'
/** Visual Studio's default thresholds: 40% and 80% of the target. */
const DEFAULT_THRESHOLDS = ['40', '80']

/** `x` without binary noise (`0.29 * 100` is 29). */
const clean = (x: number) => String(Number(x.toPrecision(12)))

/** Whether the target makes the thresholds a percentage of it. */
export function hasTarget(draft: Pick<KpiDraft, 'targetKind' | 'targetMeasure' | 'targetValue' | 'targetExpression'>): boolean {
  if (draft.targetKind === 'measure') return draft.targetMeasure !== ''
  if (draft.targetKind === 'value') return draft.targetValue.trim() !== ''
  return draft.targetExpression.trim() !== ''
}

/** The dialog's fields for `kpi` (a new KPI without one; `measures`: the target choices). */
export function kpiDraft(kpi: KpiOut | null | undefined, measures: string[]): KpiDraft {
  const target: Pick<KpiDraft, 'targetKind' | 'targetMeasure' | 'targetValue' | 'targetExpression'> =
    kpi?.targetMeasure != null
      ? { targetKind: 'measure', targetMeasure: kpi.targetMeasure, targetValue: '', targetExpression: '' }
      : kpi?.targetValue != null
        ? { targetKind: 'value', targetMeasure: '', targetValue: clean(kpi.targetValue), targetExpression: '' }
        : kpi?.targetExpression
          ? { targetKind: 'expression', targetMeasure: '', targetValue: '', targetExpression: kpi.targetExpression }
          : { targetKind: kpi || measures.length > 0 ? 'measure' : 'value', targetMeasure: kpi ? '' : (measures[0] ?? ''), targetValue: '', targetExpression: '' }
  const percent = hasTarget(target) ? 100 : 1
  const t = kpi?.statusThresholds
  const expression = kpi?.statusExpression != null && !t
  return {
    ...target,
    statusKind: expression ? 'expression' : 'thresholds',
    low: t ? clean(t.low * percent) : DEFAULT_THRESHOLDS[0],
    high: t ? clean(t.high * percent) : DEFAULT_THRESHOLDS[1],
    direction: t?.direction ?? 'higherIsBetter',
    statusExpression: expression ? (kpi?.statusExpression ?? '') : '',
    statusGraphic: kpi?.statusGraphic ?? DEFAULT_STATUS_GRAPHIC,
    trend: kpi?.trendExpression != null,
    trendExpression: kpi?.trendExpression ?? '',
    trendGraphic: kpi?.trendGraphic ?? DEFAULT_TREND_GRAPHIC,
    description: kpi?.description ?? '',
  }
}

type KpiFields = Omit<KpiSetParams, 'docId' | 'measureId' | 'table' | 'measure' | 'remove'>

const number = (text: string): number | null => {
  const t = text.trim()
  if (t === '') return null
  const n = Number(t)
  return Number.isFinite(n) ? n : null
}

/**
 * The `model.measure.kpi.set` fields of `draft` (they replace the KPI), or why OK cannot apply
 * it. `kpi` keeps the descriptions the dialog does not show.
 */
export function kpiParams(draft: KpiDraft, kpi: KpiOut | null | undefined): { ok: true; params: KpiFields } | { ok: false; error: string } {
  const params: KpiFields = {}
  if (draft.targetKind === 'measure' && draft.targetMeasure) params.target = { measure: draft.targetMeasure }
  else if (draft.targetKind === 'value' && draft.targetValue.trim() !== '') {
    const value = number(draft.targetValue)
    if (value === null) return { ok: false, error: 'The target value must be a number' }
    params.target = { value }
  } else if (draft.targetKind === 'expression' && draft.targetExpression.trim() !== '') params.target = { expression: draft.targetExpression.trim() }
  if (draft.statusKind === 'thresholds') {
    const low = number(draft.low)
    const high = number(draft.high)
    if (low === null || high === null) return { ok: false, error: 'Both thresholds must be numbers' }
    if (low > high) return { ok: false, error: 'The low threshold must not be above the high one' }
    const percent = params.target ? 100 : 1
    params.status = { thresholds: [low / percent, high / percent], direction: draft.direction, graphic: draft.statusGraphic || DEFAULT_STATUS_GRAPHIC }
  } else if (draft.statusExpression.trim() !== '') {
    params.status = { expression: draft.statusExpression.trim(), graphic: draft.statusGraphic || DEFAULT_STATUS_GRAPHIC }
  }
  if (draft.trend) {
    if (draft.trendExpression.trim() === '') return { ok: false, error: 'Type the trend expression (DAX returning -1, 0 or 1), or turn the trend off' }
    params.trend = { expression: draft.trendExpression.trim(), graphic: draft.trendGraphic || DEFAULT_TREND_GRAPHIC }
  }
  if (!params.target && !params.status && !params.trend) return { ok: false, error: 'Choose a target, a status or a trend' }
  if (draft.description.trim() !== '') params.description = draft.description.trim()
  if (params.target && kpi?.targetFormatString) params.targetFormatString = kpi.targetFormatString
  if (params.target && kpi?.targetDescription) params.targetDescription = kpi.targetDescription
  if (params.status && kpi?.statusDescription) params.statusDescription = kpi.statusDescription
  if (params.trend && kpi?.trendDescription) params.trendDescription = kpi.trendDescription
  return { ok: true, params }
}

