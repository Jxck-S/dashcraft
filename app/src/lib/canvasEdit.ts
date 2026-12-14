export interface VisualRect {
  x: number
  y: number
  width: number
  height: number
}

export type ResizeHandle = 'nw' | 'n' | 'ne' | 'e' | 'se' | 's' | 'sw' | 'w'

export interface PageBounds {
  width: number
  height: number
}

export interface WellMetadata {
  role: string
  displayName: string
  maxFields: number
  acceptsMeasures: boolean
}

export interface WellRow<F extends { role: string }> {
  role: string
  displayName: string
  maxFields: number
  acceptsMeasures: boolean
  items: Array<{ dto: F; roleIndex: number }>
}

export const MIN_VISUAL_SIZE = 24

const clamp = (v: number, min: number, max: number) => Math.max(min, Math.min(max, v))

/** Moves `rect` by `(dx, dy)`, rounded and clamped inside `page`. */
export function applyMoveDelta(rect: VisualRect, dx: number, dy: number, page?: PageBounds): VisualRect {
  const maxX = page ? Math.max(0, page.width - rect.width) : Number.POSITIVE_INFINITY
  const maxY = page ? Math.max(0, page.height - rect.height) : Number.POSITIVE_INFINITY
  return {
    x: Math.round(clamp(rect.x + dx, 0, maxX)),
    y: Math.round(clamp(rect.y + dy, 0, maxY)),
    width: Math.round(rect.width),
    height: Math.round(rect.height),
  }
}

/** Resizes `rect` from any of 8 handles while enforcing `MIN_VISUAL_SIZE` and `page` bounds. */
export function applyResizeDelta(rect: VisualRect, handle: ResizeHandle, dx: number, dy: number, page?: PageBounds): VisualRect {
  let left = rect.x
  let top = rect.y
  let right = rect.x + rect.width
  let bottom = rect.y + rect.height

  if (handle.includes('w')) left = clamp(rect.x + dx, 0, right - MIN_VISUAL_SIZE)
  if (handle.includes('e')) {
    const maxRight = page ? Math.max(left + MIN_VISUAL_SIZE, page.width) : Number.POSITIVE_INFINITY
    right = clamp(rect.x + rect.width + dx, left + MIN_VISUAL_SIZE, maxRight)
  }
  if (handle.includes('n')) top = clamp(rect.y + dy, 0, bottom - MIN_VISUAL_SIZE)
  if (handle.includes('s')) {
    const maxBottom = page ? Math.max(top + MIN_VISUAL_SIZE, page.height) : Number.POSITIVE_INFINITY
    bottom = clamp(rect.y + rect.height + dy, top + MIN_VISUAL_SIZE, maxBottom)
  }

  return {
    x: Math.round(left),
    y: Math.round(top),
    width: Math.round(right - left),
    height: Math.round(bottom - top),
  }
}

/** Keyboard nudge delta in page units (`1` px default, `10` px with Shift). */
export function nudgeDeltaForKey(key: string, shiftKey: boolean): { dx: number; dy: number } | null {
  const step = shiftKey ? 10 : 1
  switch (key) {
    case 'ArrowLeft':
      return { dx: -step, dy: 0 }
    case 'ArrowRight':
      return { dx: step, dy: 0 }
    case 'ArrowUp':
      return { dx: 0, dy: -step }
    case 'ArrowDown':
      return { dx: 0, dy: step }
    default:
      return null
  }
}

/**
 * Keyboard equivalent of dragging the selected visual: arrows move it, Alt+arrows resize it from
 * its bottom-right corner (Right/Down grow, Left/Up shrink); Shift makes the step 10 px.
 */
export function keyboardEdit(
  key: string,
  modifiers: { shiftKey: boolean; altKey: boolean },
  rect: VisualRect,
  page: PageBounds,
): { kind: 'move' | 'resize'; rect: VisualRect } | null {
  const delta = nudgeDeltaForKey(key, modifiers.shiftKey)
  if (!delta) return null
  const next = modifiers.altKey ? applyResizeDelta(rect, 'se', delta.dx, delta.dy, page) : applyMoveDelta(rect, delta.dx, delta.dy, page)
  const changed = next.x !== rect.x || next.y !== rect.y || next.width !== rect.width || next.height !== rect.height
  return changed ? { kind: modifiers.altKey ? 'resize' : 'move', rect: next } : null
}

/** Staggered default placement for a newly inserted visual inside page bounds. */
export function nextVisualPlacement(page: { width: number; height: number; count: number }): VisualRect {
  const width = Math.min(360, Math.max(MIN_VISUAL_SIZE, Math.round(page.width)))
  const height = Math.min(240, Math.max(MIN_VISUAL_SIZE, Math.round(page.height)))
  const step = page.count % 6
  const x = Math.round(clamp(24 + step * 24, 0, Math.max(0, page.width - width)))
  const y = Math.round(clamp(24 + step * 24, 0, Math.max(0, page.height - height)))
  return { x, y, width, height }
}

/** Merges backend `WellMetadata` specs with bound visual fields and 0-based per-role indices. */
export function buildWellRows<F extends { role: string }>(fields: F[], specs: WellMetadata[]): WellRow<F>[] {
  const grouped = new Map<string, Array<{ dto: F; roleIndex: number }>>()
  for (const dto of fields) {
    const bucket = grouped.get(dto.role) ?? []
    bucket.push({ dto, roleIndex: bucket.length })
    grouped.set(dto.role, bucket)
  }

  const rows: WellRow<F>[] = []
  const seen = new Set<string>()
  for (const s of specs) {
    seen.add(s.role)
    rows.push({
      role: s.role,
      displayName: s.displayName,
      maxFields: s.maxFields,
      acceptsMeasures: s.acceptsMeasures,
      items: grouped.get(s.role) ?? [],
    })
  }
  for (const [role, items] of grouped) {
    if (seen.has(role)) continue
    rows.push({
      role,
      displayName: role,
      maxFields: 64,
      acceptsMeasures: true,
      items,
    })
  }
  return rows
}

/** Roving tabindex target index for a grid toolbar of `count` items and `cols` columns. */
export function rovingGridIndex(key: string, current: number, count: number, cols: number): number | null {
  if (count <= 0) return null
  switch (key) {
    case 'ArrowRight':
      return (current + 1) % count
    case 'ArrowLeft':
      return (current - 1 + count) % count
    case 'ArrowDown':
      return current + cols < count ? current + cols : current
    case 'ArrowUp':
      return current - cols >= 0 ? current - cols : current
    case 'Home':
      return 0
    case 'End':
      return count - 1
    default:
      return null
  }
}

/** A visual header's formatting (`CanvasVisualOut.header`), structurally. */
export interface HeaderFormat {
  show: boolean
  background?: string | null
  foreground?: string | null
}

/**
 * Whether the hover toolbar of a visual shows: `visualHeader.show` off hides it in reading view,
 * authoring keeps it (as Desktop does). No header formatting: shown.
 */
export function headerShown(header: HeaderFormat | null | undefined, canEdit: boolean): boolean {
  return !header || header.show || canEdit
}
