// User-defined functions (M11.9): the checks and `model.function.*` parameters behind the Model
// explorer's Functions node and its New/Edit function dialog. A model function is a named DAX
// definition, `(params) => body`, that measures, calculated columns and queries call by name. No
// backend calls, so they are unit-tested with `node --test`.

import type { DependentOut, FunctionCreateParams, FunctionOut, FunctionUpdateParams } from './ops.gen.ts'

/** What the dialog edits. */
export interface FunctionDraft {
  name: string
  description: string
  expression: string
}

const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase()

/** The draft of a new function, or of `fn` to edit it. */
export function draftOf(fn: Pick<FunctionOut, 'name' | 'description' | 'expression'> | null | undefined): FunctionDraft {
  return fn ? { name: fn.name, description: fn.description ?? '', expression: fn.expression } : { name: '', description: '', expression: '(x) => x' }
}

/**
 * Why `name` cannot name the function `current` (null when it can): a letter or `_` first, then
 * letters, digits, `_` or `.` (`Sales.Net`), not ending in `.`, and not used by another function.
 * Built-in DAX function names are refused by the backend.
 */
export function functionNameError(name: string, functions: readonly Pick<FunctionOut, 'name'>[], current: string | null): string | null {
  const n = name.trim()
  if (n === '') return 'Enter a name'
  if (!/^[\p{L}_][\p{L}\p{N}_.]*$/u.test(n) || n.endsWith('.') || n.includes('..')) {
    return 'Use letters, digits, _ and . (a letter or _ first), e.g. Sales.Net'
  }
  if (functions.some((f) => same(f.name, n) && !(current !== null && same(f.name, current)))) return `A function named '${n}' already exists`
  return null
}

/** Why `expression` cannot be saved as a definition (null when it can; the backend warns about DAX that does not parse). */
export function definitionError(expression: string): string | null {
  const e = expression.trim()
  if (e === '') return 'Enter a definition, e.g. (x) => x * 2'
  if (!e.startsWith('(') || !e.includes('=>')) return 'A definition has parameters and a body: (x) => x * 2'
  return null
}

/** `model.function.create` parameters for `draft`. */
export function createParams(docId: string, draft: FunctionDraft): FunctionCreateParams {
  const description = draft.description.trim()
  return { docId, name: draft.name.trim(), expression: draft.expression, ...(description ? { description } : {}) }
}

/** `model.function.update` parameters changing `fn` to `draft` (only what changed), or `null` when nothing did. */
export function updateParams(docId: string, fn: Pick<FunctionOut, 'name' | 'description' | 'expression'>, draft: FunctionDraft): FunctionUpdateParams | null {
  const params: FunctionUpdateParams = { docId, function: fn.name }
  let changed = false
  const name = draft.name.trim()
  if (name !== fn.name) {
    params.name = name
    changed = true
  }
  if (draft.expression !== fn.expression) {
    params.expression = draft.expression
    changed = true
  }
  const description = draft.description.trim()
  if (description !== (fn.description ?? '')) {
    params.description = description || null
    changed = true
  }
  return changed ? params : null
}

/** `Sales.Net(amount, rate)`: the function with its parameters, for titles and the status bar. */
export function signature(fn: Pick<FunctionOut, 'name' | 'parameters'>): string {
  return `${fn.name}(${fn.parameters.map((p) => p.name).join(', ')})`
}

/**
 * What breaks when a function is deleted or renamed: "measure 'Sales'[Net] and 2 more call it",
 * or `null` when nothing calls it.
 */
export function callersSummary(dependents: readonly Pick<DependentOut, 'location'>[] | null | undefined): string | null {
  const list = dependents ?? []
  if (list.length === 0) return null
  const first = list[0]?.location ?? ''
  return list.length === 1 ? `${first} calls it` : `${first} and ${list.length - 1} more call it`
}
