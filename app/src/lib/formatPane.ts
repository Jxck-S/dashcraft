// Pure helpers of the Format pane (components/panes/FormatPane.svelte): grouping the
// `report.visual.formatCatalog` properties into sections, search, dependent properties and
// the value an editor shows.

import type { FormatPropertyOut, JsonValue, ThemeColorOut } from './ops.gen.ts'

export interface FormatSection {
  /** `object` + section title (unique per tab). */
  key: string
  title: string
  properties: FormatPropertyOut[]
}

/** The properties of `tab` grouped by section in catalog order, filtered by `search` (section or label). */
export function formatSections(properties: FormatPropertyOut[], tab: 'visual' | 'general', search = ''): FormatSection[] {
  const q = search.trim().toLowerCase()
  const out: FormatSection[] = []
  for (const p of properties) {
    if (p.tab !== tab) continue
    if (q && !p.section.toLowerCase().includes(q) && !p.label.toLowerCase().includes(q) && !p.id.toLowerCase().includes(q)) continue
    const key = `${p.section}|${p.object}`
    let s = out.find((x) => x.key === key)
    if (!s) {
      s = { key, title: p.section, properties: [] }
      out.push(s)
    }
    s.properties.push(p)
  }
  return out
}

/** The value an editor shows: the visual's, else the effective one, else the default. */
export function shownValue(p: FormatPropertyOut): JsonValue | undefined {
  return p.value ?? p.effective ?? p.default ?? undefined
}

/** `true` when the property this one requires (same object) has the required value. */
export function isSatisfied(p: FormatPropertyOut, all: FormatPropertyOut[], depth = 0): boolean {
  if (!p.requires || depth > 4) return true
  const req = all.find((x) => x.object === p.object && x.property === p.requires?.property)
  if (!req) return true
  return shownValue(req) === p.requires.value && isSatisfied(req, all, depth + 1)
}

/** `#RRGGBB` of a color value (`"#hex"` or `{themeColor, percent}`), or `null` when automatic. */
export function colorHex(value: JsonValue | null | undefined, themeColors: ThemeColorOut[]): string | null {
  if (typeof value === 'string') return /^#[0-9a-fA-F]{6}$/.test(value) ? value.toUpperCase() : null
  if (value && typeof value === 'object' && !Array.isArray(value) && typeof value.themeColor === 'number') {
    const base = themeColors.find((c) => c.colorId === value.themeColor)?.hex
    if (!base) return null
    const percent = typeof value.percent === 'number' ? value.percent : 0
    return shade(base, percent)
  }
  return null
}

/** Power BI shading: negative darkens toward black, positive lightens toward white. */
export function shade(hex: string, percent: number): string {
  const n = Number.parseInt(hex.slice(1), 16)
  const ch = [(n >> 16) & 255, (n >> 8) & 255, n & 255].map((c) => {
    const v = percent < 0 ? c * (1 + percent) : c + (255 - c) * percent
    return Math.max(0, Math.min(255, Math.round(v)))
  })
  return `#${ch.map((c) => c.toString(16).padStart(2, '0')).join('').toUpperCase()}`
}
