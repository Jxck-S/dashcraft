// The Problems tab of the diagnostics panel (M10.11): the linter's findings on the document as
// edited. `doc.lint` runs after each edit, debounced (a burst of edits lints once) and as the
// `latest` request (a newer run cancels the older one); the backend lints off the UI thread.

import type { FindingOut } from './ops.gen.ts'

/** A lint finding as the panel shows it. */
export interface Problem {
  rule: string
  severity: 'error' | 'warning' | 'info'
  message: string
  suggestion: string | null
  /** The model or report object to select, when the finding names one. */
  objectId: number | null
  /** `file:line` of the finding, when it has one. */
  origin: string | null
}

const RANK: Record<Problem['severity'], number> = { error: 0, warning: 1, info: 2 }

function severityOf(s: string): Problem['severity'] {
  const lower = s.toLowerCase()
  return lower === 'error' || lower === 'warning' ? lower : 'info'
}

/** The findings as problems: errors first, then warnings and notes, each in the linter's order. */
export function toProblems(findings: FindingOut[]): Problem[] {
  return findings
    .map((f, i) => {
      const origin = f.origin ? `${f.origin.path}${f.origin.line != null ? `:${f.origin.line}` : ''}` : null
      return {
        i,
        p: { rule: f.rule, severity: severityOf(f.severity), message: f.message, suggestion: f.suggestion ?? null, objectId: f.object ?? null, origin },
      }
    })
    .sort((a, b) => RANK[a.p.severity] - RANK[b.p.severity] || a.i - b.i)
    .map((x) => x.p)
}

/** The tab's label: "Problems (3)", or "Problems" with none. */
export function problemsLabel(problems: Problem[]): string {
  return problems.length > 0 ? `Problems (${problems.length})` : 'Problems'
}

/** "2 errors, 1 warning" (the counts that are not zero), or "No problems". */
export function problemsSummary(problems: Problem[]): string {
  const counts = { error: 0, warning: 0, info: 0 }
  for (const p of problems) counts[p.severity] += 1
  const parts: string[] = []
  if (counts.error > 0) parts.push(`${counts.error} ${counts.error === 1 ? 'error' : 'errors'}`)
  if (counts.warning > 0) parts.push(`${counts.warning} ${counts.warning === 1 ? 'warning' : 'warnings'}`)
  if (counts.info > 0) parts.push(`${counts.info} ${counts.info === 1 ? 'note' : 'notes'}`)
  return parts.length > 0 ? parts.join(', ') : 'No problems'
}

/** Runs `run` once `delay` ms after the last `schedule()`; `cancel()` drops a pending run. */
export function debounce(run: () => void, delay: number): { schedule: () => void; cancel: () => void } {
  let timer: ReturnType<typeof setTimeout> | null = null
  const cancel = () => {
    if (timer != null) clearTimeout(timer)
    timer = null
  }
  return {
    schedule() {
      cancel()
      timer = setTimeout(() => {
        timer = null
        run()
      }, delay)
    },
    cancel,
  }
}
