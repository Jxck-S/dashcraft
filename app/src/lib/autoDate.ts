// Pure helpers of auto date/time (M10.9): the CURRENT FILE → Data Load option of the Options dialog
// (`model.autoDateTime.get` / `model.autoDateTime.set`) and the date hierarchy the Data pane shows
// under a date column with a variation. No backend calls, so they are unit-tested with `node --test`.

import type { ColumnDto } from './bindings.ts'
import type { AutoDateTimeSetOut } from './ops.gen.ts'

/** Why the option cannot be changed now, or `null` when it can. */
export function autoDateBlocker(hasDocument: boolean, editable: boolean): string | null {
  if (!hasDocument) return 'Open a file to set its auto date/time option.'
  if (!editable) return 'This document cannot be edited: it has no local model.'
  return null
}

const plural = (n: number, one: string, many = `${one}s`) => `${n} ${n === 1 ? one : many}`

/** The status line after turning the option on or off. */
export function autoDateMessage(out: Pick<AutoDateTimeSetOut, 'changed' | 'enabled' | 'columns' | 'removedTables'>): string {
  const state = out.enabled ? 'on' : 'off'
  if (!out.changed) return `Auto date/time is already ${state}.`
  if (out.enabled) {
    const columns = out.columns ?? []
    return columns.length === 0 ? 'Auto date/time on: no date column needs a date hierarchy.' : `Auto date/time on: a date hierarchy for ${plural(columns.length, 'date column')}.`
  }
  const removed = (out.removedTables ?? []).filter((t) => t.startsWith('LocalDateTable_')).length
  return `Auto date/time off: ${plural(removed, 'date hierarchy', 'date hierarchies')} removed.`
}

/** The tooltip of a date column's auto date/time hierarchy in the Data pane. */
export function variationTooltip(column: Pick<ColumnDto, 'name' | 'variation'>): string | null {
  const v = column.variation
  if (!v) return null
  return `${v.hierarchy.name} of ${column.name} (auto date/time): ${v.hierarchy.levels.map((l) => l.name).join(' › ')}`
}
