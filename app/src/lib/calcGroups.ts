// Pure helpers of the calculation group editor (M11.1): Modeling → Calculation group, the Model
// explorer's items, the formula bar of a calculation item and the Properties pane's group and item
// fields, as `model.calcGroup.*` / `model.calcItem.*` parameters. No backend calls, so they are
// unit-tested with `node --test`.

import type { CalcGroupOut, CalcItemOut, SelectionExpressionParam } from './ops.gen.ts'

/** Desktop's name of a new item (`Calculation item 2`, … when taken). */
export const NEW_ITEM_NAME = 'Calculation item'
export const NEW_ITEM_EXPRESSION = 'SELECTEDMEASURE()'

/** Why Modeling → Calculation group cannot create one, or `null` when it can. */
export function calcGroupBlocker(editable: boolean): string | null {
  return editable ? null : 'Calculation group needs a document with a local model'
}

/** The first of `Calculation item`, `Calculation item 2`, … no item of the group has (names compare case-insensitively). */
export function nextItemName(items: Pick<CalcItemOut, 'name'>[]): string {
  const taken = new Set(items.map((i) => i.name.toLowerCase()))
  if (!taken.has(NEW_ITEM_NAME.toLowerCase())) return NEW_ITEM_NAME
  for (let n = 2; ; n++) {
    const name = `${NEW_ITEM_NAME} ${n}`
    if (!taken.has(name.toLowerCase())) return name
  }
}

/** `items` in ordinal order (the group's column sort order and the positions `model.calcItem.move` takes), items without an ordinal last in list order. */
export function orderedItems<T extends Pick<CalcItemOut, 'ordinal'>>(items: readonly T[]): T[] {
  return items
    .map((item, at) => ({ item, at }))
    .sort((a, b) => (a.item.ordinal ?? Infinity) - (b.item.ordinal ?? Infinity) || a.at - b.at)
    .map((e) => e.item)
}

/** The index (in ordinal order) `item` moves to one step up (`-1`) or down (`1`), or `null` at the edge or when it is missing. */
export function moveIndex(items: readonly Pick<CalcItemOut, 'name' | 'ordinal'>[], item: string, delta: -1 | 1): number | null {
  const ordered = orderedItems(items)
  const at = ordered.findIndex((i) => i.name === item)
  if (at < 0) return null
  const to = at + delta
  return to < 0 || to >= ordered.length ? null : to
}

/** What the formula bar's `Name = expression` changes of `item`: `{}` when nothing. */
export function itemFormulaPatch(item: Pick<CalcItemOut, 'name' | 'expression'>, name: string, expression: string): { name?: string; expression?: string } {
  const patch: { name?: string; expression?: string } = {}
  if (name !== item.name) patch.name = name
  if (expression !== item.expression) patch.expression = expression
  return patch
}

/** The undo label of a formula bar commit (Desktop's wording for measures). */
export function itemFormulaLabel(item: string, patch: { name?: string; expression?: string }): string {
  return patch.expression === undefined && patch.name !== undefined ? `Rename calculation item '${item}'` : `Edit calculation item '${item}'`
}

/** Parses the Precedence field: a whole number from 0. */
export function parsePrecedence(text: string): { ok: true; value: number } | { ok: false; error: string } {
  const t = text.trim()
  if (!/^\d+$/.test(t)) return { ok: false, error: 'Precedence is a whole number from 0.' }
  const value = Number(t)
  return Number.isSafeInteger(value) ? { ok: true, value } : { ok: false, error: 'Precedence is too large.' }
}

export type SelectionKind = 'multipleOrEmptySelectionExpression' | 'noSelectionExpression'
export type SelectionField = 'expression' | 'formatStringDefinition'

/**
 * The new selection expression when one field changes (`''` clears it): clearing the expression
 * removes the selection expression with its format string; a format string needs an expression.
 */
export function selectionChange(
  current: SelectionExpressionParam | null | undefined,
  field: SelectionField,
  text: string,
): { ok: true; value: SelectionExpressionParam | null } | { ok: false; error: string } {
  const value = text.trim() === '' ? null : text
  if (field === 'expression') {
    if (value === null) return { ok: true, value: null }
    return { ok: true, value: { ...(current ?? {}), expression: value } }
  }
  if (!current) return value === null ? { ok: true, value: null } : { ok: false, error: 'Write the expression first: a format string expression applies to its results.' }
  const next: SelectionExpressionParam = { ...current }
  if (value === null) delete next.formatStringDefinition
  else next.formatStringDefinition = value
  return { ok: true, value: next }
}

/** The undo label of a group property change. */
export function groupLabel(group: Pick<CalcGroupOut, 'name'>, what: string): string {
  return `Change the ${what} of calculation group '${group.name}'`
}

export const SELECTION_LABELS: Record<SelectionKind, string> = {
  multipleOrEmptySelectionExpression: 'Multiple or empty selection expression',
  noSelectionExpression: 'No selection expression',
}
