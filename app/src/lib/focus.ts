// Focus and selection rules shared by the modal dialogs (src/lib/modal.ts). Free of document globals,
// so `npm run test` covers it with stand-in elements.

/** Where Tab (Shift+Tab with `back`) goes from `from` in a modal: `null` when the browser's own move stays inside. */
export function wrapFocus<T>(items: readonly T[], from: T | null, back: boolean): T | null {
  const first = items[0] ?? null
  const last = items[items.length - 1] ?? null
  const i = from === null ? -1 : items.indexOf(from)
  if (i < 0) return back ? last : first
  if (back && i === 0) return last
  if (!back && i === items.length - 1) return first
  return null
}

/** The parts of a radio `<input>` that `keepRadio` uses (an `HTMLInputElement` has them all). */
export interface RadioLike {
  name: string
  value: string
  checked: boolean
  ownerDocument: { activeElement: unknown }
  closest(selector: string): { querySelectorAll(selector: string): Iterable<RadioLike> } | null
  focus(): void
}

/**
 * Undoes a radio button's change while its dialog applies an edit, so the selection the edit
 * started on stays: `current`'s radio in the same radio group is checked again and, when the
 * changed one has focus (a click or an arrow key moved it), takes the focus back.
 */
export function keepRadio(input: RadioLike, current: string | null): void {
  const group = input.closest('[role="radiogroup"]')
  const radios = group ? Array.from(group.querySelectorAll('input[type="radio"]')).filter((r) => r.name === input.name) : [input]
  const keep = radios.find((r) => r.value === current) ?? null
  input.checked = false
  if (!keep) return
  keep.checked = true
  if (input.ownerDocument.activeElement === input) keep.focus()
}

/** Whether a list still selects the item an edit started on (names compare case-insensitively). */
export function sameSelection(start: string | null, now: string | null): boolean {
  return start === null || now === null ? start === now : start.toLowerCase() === now.toLowerCase()
}
