<script lang="ts">
  import { tick, untrack } from 'svelte'
  import Icon from '../Icon.svelte'
  import Menu from '../shell/Menu.svelte'
  import * as backend from '../../lib/backend'
  import type { CanvasAction, FilterSpec, PageDto, RenderedPage, ReportDto, TooltipLine, TooltipPage, VisualDto } from '../../lib/backend'
  import type { CanvasInteractionOut } from '../../lib/ops'
  import { contains, parseHit, sanitizeSvg, scrollableAt, wheelPixels, type Hit } from '../../lib/canvas'
  import { DRILL_COMMANDS, canDrill, drillMenu, drillthroughMenu } from '../../lib/drillthrough'
  import type { DrillActionParam } from '../../lib/ops'
  import type { IconName } from '../../lib/icons'
  import type { MenuItem } from '../../lib/shell'
  import { visualKind } from '../../lib/visuals'
  import { applyMoveDelta, applyResizeDelta, headerShown, keyboardEdit, nudgeDeltaForKey, type ResizeHandle, type VisualRect } from '../../lib/canvasEdit'
  import { handleX, parseRangeInput, periodFor, rangeBound, rangeText, relativePeriods, snap, step, valueAt } from '../../lib/slicerRange'
  import type { RangeBound, RangeOut, RelativeAnchorArg, RelativeOut, RelativePeriodArg } from '../../lib/ops'

  /*
   * ReportCanvas — the report page surface of the Report view: the page rendered by the Rust
   * renderer (pbi-render → SVG, the registry's `canvas.render`), made interactive like Power BI's
   * reading view; every interaction is a `canvas.*` registry command (shared with the CLI and
   * agents).
   *
   * - The SVG is parsed with DOMParser and sanitized (no scripts / handlers / external links,
   *   ids prefixed) before insertion, then scaled to `zoom` by the page box (vector, so crisp).
   * - Hit-testing uses the SVG's `data-hit` groups: slicer items select (Ctrl+click toggles),
   *   slicer dropdown boxes open their popup (drawn in an overlay layer above the page, not
   *   clipped to it), data points cross-filter the other visuals (click again or the empty
   *   canvas to clear), action buttons report their action (`onaction`). Right-click on a data
   *   point opens its "Drill through" menu (`canvas.drillthroughTargets`, `canvas.drillthrough`).
   * - A visual with drill levels (an axis or matrix rows with several fields) shows drill buttons
   *   in its header while hovered or selected and drill items in its right-click menu
   *   (`canvas.drill`): drill up, drill mode (a click on a data point drills down), show next
   *   level, expand to next level.
   * - Every visual's header (hovered or selected) has Focus mode (`canvas.focus`; "Back to report"
   *   ends it) and "More options": Show as a table, Spotlight, Sort axis (`canvas.sortVisual`)
   *   and Export data (`export.visualData`). Right-click on a data point also copies its value
   *   or the selection (`canvas.contextMenu`).
   * - Wheel over a table, matrix, slicer list or open popup scrolls it; hovering data points
   *   shows a tooltip; Esc closes popups, then clears the cross-filter.
   * - Every render is reported with `onrendered` (selections and effective filters for the
   *   Filters pane and the Measures panel); `incoming` injects a render made elsewhere (Reset
   *   to default, Filters pane clear buttons).
   * - Update model: the newest render wins. Responses older than the shown one (by the page's
   *   render generation) are dropped, so out-of-order completions never move the page back;
   *   the SVG is parsed and swapped at most once per animation frame (renders arriving faster
   *   than the display refreshes are skipped) and only when its text changed. Wheel deltas
   *   are coalesced per visual with one scroll request in flight. The backend re-renders only
   *   the visuals whose inputs changed (pbi-render's visual cache); the page SVG is still
   *   replaced whole (see app/README.md, "Canvas update model").
   *
   * Props: `report`, `page` (the page to draw); `zoom` (1 = 100%, page units → CSS px);
   * `filters` (report + page filters, informational); `dataVersion` (bumped when table data
   * changes: re-render); `selectedVisualId` / `onselectvisual(id | null)` (selection, null =
   * the page itself). Without a backend (browser preview) the page is drawn as a wireframe.
   */
  let {
    report,
    page,
    zoom,
    filters,
    dataVersion,
    selectedVisualId,
    onselectvisual,
    incoming = null,
    onrendered,
    onaction,
    onerror,
    canEdit = false,
    onmovevisual,
    onresizevisual,
    ondeletevisual,
  }: {
    report: ReportDto
    page: PageDto
    zoom: number
    filters: FilterSpec | null
    dataVersion: number
    selectedVisualId: number | null
    onselectvisual: (id: number | null) => void
    /** A render produced outside the canvas (reset, Filters pane): shown if it is newer. */
    incoming?: RenderedPage | null
    onrendered?: (page: RenderedPage) => void
    onaction?: (action: CanvasAction) => void
    onerror?: (message: string) => void
    canEdit?: boolean
    onmovevisual?: (visualId: number, x: number, y: number) => void
    onresizevisual?: (visualId: number, x: number, y: number, width: number, height: number) => void
    ondeletevisual?: (visualId: number) => void
  } = $props()
  const uid = $props.id()
  const editHelpId = `${uid}-edit-help`

  const wireframe = !backend.hasBackend

  let rendered = $state.raw<RenderedPage | null>(null)
  let failure = $state<string | null>(null)
  let pending = $state(0)
  let slow = $state(false)
  let pageEl = $state<HTMLDivElement | null>(null)
  let svgHost = $state<HTMLDivElement | null>(null)
  let overlayHost = $state<HTMLDivElement | null>(null)
  let svgSeq = 0
  let loadSeq = 0
  let slowTimer: ReturnType<typeof setTimeout> | undefined

  const width = $derived(rendered?.width || page.width)
  const height = $derived(rendered?.height || page.height)
  /** Diameter of a range handle, as the slicer draws it (page units). */
  const HANDLE_SIZE = 26
  const px = (v: number) => `${Math.round(v * zoom * 100) / 100}px`
  const byName = $derived(new Map(page.visuals.map((v) => [v.name, v])))
  const selectedDto = $derived(page.visuals.find((v) => v.id === selectedVisualId) ?? null)
  const selectedName = $derived(selectedDto?.name ?? null)
  const visualInfo = $derived(new Map((rendered?.visuals ?? []).map((v) => [v.name, v])))

  interface DragState {
    visualId: number
    mode: 'move' | ResizeHandle
    startX: number
    startY: number
    orig: VisualRect
    current: VisualRect
  }

  const RESIZE_HANDLES: ResizeHandle[] = ['nw', 'n', 'ne', 'e', 'se', 's', 'sw', 'w']
  const MOVE_EDGES = ['top', 'bottom', 'left', 'right'] as const
  let dragState = $state<DragState | null>(null)

  function scaleToPage(): number {
    if (!pageEl) return 1 / zoom
    const rect = pageEl.getBoundingClientRect()
    return rect.width > 0 ? width / rect.width : 1 / zoom
  }

  function dtoRect(v: VisualDto): VisualRect {
    return { x: v.position.x, y: v.position.y, width: v.position.width, height: v.position.height }
  }

  function beginDrag(e: PointerEvent, mode: 'move' | ResizeHandle) {
    if (!canEdit || !selectedDto || !selectedRect || e.button !== 0) return
    e.preventDefault()
    e.stopPropagation()
    ;(e.currentTarget as HTMLElement).setPointerCapture(e.pointerId)
    dragState = {
      visualId: selectedDto.id,
      mode,
      startX: e.clientX,
      startY: e.clientY,
      orig: { ...selectedRect },
      current: { ...selectedRect },
    }
  }

  function moveDrag(e: PointerEvent) {
    if (!dragState) return
    const scale = scaleToPage()
    const dx = (e.clientX - dragState.startX) * scale
    const dy = (e.clientY - dragState.startY) * scale
    const bounds = { width, height }
    const next =
      dragState.mode === 'move'
        ? applyMoveDelta(dragState.orig, dx, dy, bounds)
        : applyResizeDelta(dragState.orig, dragState.mode, dx, dy, bounds)
    dragState = { ...dragState, current: next }
  }

  function endDrag(e: PointerEvent) {
    if (!dragState) return
    const d = dragState
    dragState = null
    const el = e.currentTarget as HTMLElement
    if (el.hasPointerCapture(e.pointerId)) el.releasePointerCapture(e.pointerId)
    const moved = d.current.x !== d.orig.x || d.current.y !== d.orig.y
    const resized = d.current.width !== d.orig.width || d.current.height !== d.orig.height
    if (d.mode === 'move') {
      if (moved) onmovevisual?.(d.visualId, d.current.x, d.current.y)
    } else if (moved || resized) {
      onresizevisual?.(d.visualId, d.current.x, d.current.y, d.current.width, d.current.height)
    }
  }

  // ---------------------------------------------------------------------------------------------
  // Requests
  // ---------------------------------------------------------------------------------------------

  /** `dto` is a render of the page this canvas shows (renders name pages by report and page name). */
  const isShown = (dto: RenderedPage) => dto.report === report.name && dto.page === page.name

  /** Shows `dto` unless it is for another page or older than what is shown. */
  function accept(dto: RenderedPage | null | undefined): boolean {
    if (!dto || !isShown(dto)) return false
    if (rendered && isShown(rendered) && dto.generation < rendered.generation) return false
    rendered = dto
    failure = null
    tipCache.clear()
    onrendered?.(dto)
    return true
  }

  /** Runs a canvas command with the busy indicator; errors other than `cancelled` are reported. */
  async function run<T>(op: () => Promise<backend.Outcome<T>>, fatal = false): Promise<T | null> {
    pending += 1
    if (pending === 1) {
      clearTimeout(slowTimer)
      slowTimer = setTimeout(() => (slow = pending > 0), 250)
    }
    try {
      const result = await op()
      if (result.ok) return result.value
      if (result.kind !== 'cancelled') {
        if (fatal) failure = result.error
        else onerror?.(result.error)
      }
      return null
    } finally {
      pending -= 1
      if (pending === 0) {
        clearTimeout(slowTimer)
        slow = false
      }
    }
  }

  async function load(reportId: number, pageId: number) {
    const mine = ++loadSeq
    const dto = await run(() => backend.renderPage(reportId, pageId), true)
    if (mine === loadSeq) accept(dto)
  }

  // Render on page change and whenever table data changes.
  $effect(() => {
    const r = report.id
    const p = page.id
    void dataVersion
    if (wireframe) return
    untrack(() => {
      if (rendered && !isShown(rendered)) {
        rendered = null
        tip = null
        searchEdit = null
        scrollQueue.clear()
      }
      failure = null
      void load(r, p)
    })
  })

  $effect(() => {
    const dto = incoming
    if (dto) untrack(() => accept(dto))
  })

  // ---------------------------------------------------------------------------------------------
  // SVG insertion
  // ---------------------------------------------------------------------------------------------

  function insert(host: HTMLDivElement | null, text: string | null | undefined, label: string) {
    if (!host) return
    const el = text ? sanitizeSvg(text, `pbi${++svgSeq}-`) : null
    if (el) {
      el.setAttribute('width', '100%')
      el.setAttribute('height', '100%')
      el.setAttribute('aria-label', label)
      el.setAttribute('role', 'img')
      host.replaceChildren(el)
    } else {
      host.replaceChildren()
      if (text) failure = 'The renderer returned an unreadable SVG.'
    }
  }

  /** What each layer shows (host element and SVG text), to skip re-parsing identical SVG. */
  const shown = new Map<string, { host: HTMLDivElement | null; text: string | null }>()
  let insertFrame = 0

  function update(layer: string, host: HTMLDivElement | null, text: string | null, label: string) {
    const prev = shown.get(layer)
    if (prev && prev.host === host && prev.text === text) return
    insert(host, text, label)
    shown.set(layer, { host, text })
  }

  /** Inserts the newest render's SVGs (once per animation frame). */
  function flushInsert() {
    insertFrame = 0
    const dto = rendered
    update('page', svgHost, dto?.svg ?? null, `${report.name} › ${page.displayName}`)
    update('overlay', overlayHost, dto?.overlaySvg ?? null, 'Slicer dropdown')
  }

  $effect(() => {
    void rendered
    void svgHost
    void overlayHost
    if (!insertFrame) insertFrame = requestAnimationFrame(flushInsert)
  })

  $effect(() => () => cancelAnimationFrame(insertFrame))

  // ---------------------------------------------------------------------------------------------
  // Hit-testing
  // ---------------------------------------------------------------------------------------------

  /** Pointer position in page units. */
  function toPage(event: MouseEvent): { x: number; y: number } {
    const box = pageEl?.getBoundingClientRect()
    if (!box || box.width <= 0 || box.height <= 0) return { x: -1, y: -1 }
    return { x: ((event.clientX - box.left) * width) / box.width, y: ((event.clientY - box.top) * height) / box.height }
  }

  function hitOf(event: Event): Hit | null {
    const target = event.target as Element | null
    const el = target?.closest?.('[data-hit]')
    if (!el || !pageEl?.contains(el)) return null
    return parseHit(el.getAttribute('data-hit') ?? '')
  }

  const inOverlay = (event: Event) => !!(event.target as Element | null)?.closest?.('.overlay-layer')
  const modifiers = (event: MouseEvent | KeyboardEvent) => ({ ctrl: event.ctrlKey || event.metaKey, shift: event.shiftKey })

  function selectVisual(name: string | null) {
    const v = name ? byName.get(name) : undefined
    onselectvisual(v ? v.id : null)
  }

  async function click(hitId: string | null, mods: { ctrl: boolean; shift: boolean }) {
    if (!rendered) return
    const { id: reportId } = report
    const { id: pageId } = page
    const result = await run(() => backend.canvasClick(reportId, pageId, hitId, mods))
    if (!result) return
    accept(result.page)
    if (result.action) onaction?.(result.action)
  }

  function onclick(event: MouseEvent) {
    if (!rendered || wireframe) return
    const point = toPage(event)
    const search = rendered.interactions.find((i) => contains(i.search, point.x, point.y))
    if (search) {
      void openSearch(search)
      return
    }
    const hit = hitOf(event)
    if (!hit && inOverlay(event)) return
    tip = null
    if (hit && (event.target as Element).closest('.pbi-expander')) {
      void toggleRow(hit.id)
      return
    }
    selectVisual(hit?.visual ?? null)
    if (hit?.kind === 'dataPoint' && drillMode.includes(hit.visual) && visualInfo.get(hit.visual)?.drill?.canDrillDown) {
      void drillAct(report.id, page.id, hit.visual, 'down', hit.id)
      return
    }
    void click(hit?.id ?? null, modifiers(event))
  }

  let menu = $state<{ items: MenuItem[]; x: number; y: number; label: string } | null>(null)

  const SEPARATOR: MenuItem = { label: '', separator: true }

  /** Joins menu sections with separators, dropping empty ones. */
  const sections = (...parts: MenuItem[][]): MenuItem[] => parts.filter((p) => p.length > 0).flatMap((p, i) => (i > 0 ? [SEPARATOR, ...p] : p))

  async function oncontextmenu(event: MouseEvent) {
    if (!rendered || wireframe) return
    const hit = hitOf(event)
    if (!hit) return
    const onPoint = hit.kind === 'dataPoint'
    const levels = visualInfo.get(hit.visual)?.drill
    const options = visualOptions(hit.visual)
    if (!onPoint && !levels && options.length === 0) return
    event.preventDefault()
    tip = null
    const { id: reportId } = report
    const { id: pageId } = page
    const at = { x: event.clientX, y: event.clientY }
    const drillItems: MenuItem[] = drillMenu(levels, onPoint, (a) => void drillAct(reportId, pageId, hit.visual, a, onPoint ? hit.id : null))
    if (!onPoint) {
      menu = { ...at, label: 'Visual', items: sections(drillItems, options) }
      return
    }
    const [targets, copy] = await Promise.all([
      run(() => backend.drillthroughTargets(reportId, pageId, hit.id)),
      run(() => backend.contextMenu(reportId, pageId, hit.id)),
    ])
    if (!targets || report.id !== reportId || page.id !== pageId) return
    const copyItems: MenuItem[] = [
      { label: 'Copy value', icon: 'copy', enabled: copy?.copyValue != null, onclick: () => void copyText(copy?.copyValue) },
      { label: 'Copy selection', enabled: copy?.copySelection != null, onclick: () => void copyText(copy?.copySelection) },
    ]
    menu = {
      ...at,
      label: 'Data point',
      items: sections(
        copyItems,
        drillItems,
        drillthroughMenu(targets, (t) => void drill(reportId, pageId, hit.id, t.page, t.report ?? null)),
        options,
      ),
    }
  }

  async function copyText(text: string | null | undefined) {
    if (text == null) return
    try {
      await navigator.clipboard.writeText(text)
    } catch (e) {
      onerror?.(`Copy failed: ${e instanceof Error ? e.message : String(e)}`)
    }
  }

  // ---------------------------------------------------------------------------------------------
  // Visual header: focus mode, spotlight, sort, show as a table, export data (M9.8)
  // ---------------------------------------------------------------------------------------------

  /** The visual has a header: shown, not a group, not the data table of focus mode. */
  function hasHeader(name: string | null): boolean {
    const info = name ? visualInfo.get(name) : undefined
    return !!info?.rect && !info.hidden && !byName.get(info.name)?.isGroup && !info.name.endsWith('~table')
  }

  /** The "More options" items of `visual` (empty when it has no header). */
  function visualOptions(visual: string): MenuItem[] {
    if (!rendered || !hasHeader(visual)) return []
    const info = visualInfo.get(visual)
    const { id: reportId } = report
    const { id: pageId } = page
    const focus = rendered.focus
    const tableShown = focus?.visual === visual && focus.showAsTable
    const items: MenuItem[] = [
      {
        label: tableShown ? 'Show as a visual' : 'Show as a table',
        icon: 'table',
        onclick: () => void pageOp(() => backend.focusVisual(reportId, pageId, visual, !tableShown)),
      },
      {
        label: 'Spotlight',
        checked: rendered.spotlight === visual,
        onclick: () => void pageOp(() => backend.setSpotlight(reportId, pageId, rendered?.spotlight === visual ? null : visual)),
      },
    ]
    const sort = info?.sort
    if (sort && sort.fields.length > 0) {
      const current = sort.current[0]
      items.push(
        SEPARATOR,
        { label: 'Sort axis', header: true },
        {
          label: 'Sort descending',
          icon: 'sortDesc',
          checked: current?.direction === 'descending',
          enabled: !!current,
          onclick: () => void pageOp(() => backend.sortVisual(reportId, pageId, visual, null, 'descending')),
        },
        {
          label: 'Sort ascending',
          icon: 'sortAsc',
          checked: current?.direction === 'ascending',
          enabled: !!current,
          onclick: () => void pageOp(() => backend.sortVisual(reportId, pageId, visual, null, 'ascending')),
        },
        ...sort.fields.map(
          (f): MenuItem => ({
            label: f.label,
            checked: current?.queryRef === f.queryRef,
            onclick: () => void pageOp(() => backend.sortVisual(reportId, pageId, visual, f.queryRef, null)),
          }),
        ),
      )
      if (sort.changed) items.push({ label: 'Reset to saved sort', onclick: () => void pageOp(() => backend.sortVisual(reportId, pageId, visual, null, null)) })
    }
    items.push(
      SEPARATOR,
      { label: 'Export data (summarized)', icon: 'export', onclick: () => void exportData(visual, 'summarized') },
      { label: 'Export data (underlying)', onclick: () => void exportData(visual, 'underlying') },
    )
    return items
  }

  async function pageOp(op: () => Promise<backend.Outcome<RenderedPage>>) {
    if (!rendered) return
    tip = null
    accept(await run(op))
  }

  async function exportData(visual: string, mode: 'summarized' | 'underlying') {
    const { id: reportId } = report
    const { id: pageId } = page
    const name = visualInfo.get(visual)?.title || visual
    const path = await backend.pickSavePath('Export data', `${name.replace(/[\\/:*?"<>|]/g, '_')}.csv`, [{ name: 'CSV', extensions: ['csv'] }])
    if (!path) return
    const out = await run(() => backend.exportVisualData(reportId, pageId, visual, mode, path))
    if (out?.truncated) onerror?.(`Exported the first ${out.rows} rows of ${name}; the rest was cut at the row limit.`)
  }

  function openOptions(event: MouseEvent, visual: string) {
    event.stopPropagation()
    const r = (event.currentTarget as HTMLElement).getBoundingClientRect()
    tip = null
    menu = { x: r.left, y: r.bottom, label: 'More options', items: visualOptions(visual) }
  }

  function toggleFocus(visual: string) {
    const { id: reportId } = report
    const { id: pageId } = page
    const on = rendered?.focus?.visual === visual
    void pageOp(() => backend.focusVisual(reportId, pageId, on ? null : visual))
  }

  /** Visuals in drill mode: a click on a data point drills down. */
  let drillMode = $state<string[]>([])

  async function drillAct(reportId: number, pageId: number, visual: string, action: DrillActionParam, hitId: string | null = null) {
    if (!rendered) return
    accept(await run(() => backend.drillVisual(reportId, pageId, visual, action, hitId)))
  }

  /**
   * The header of the hovered (else selected) visual, top right of its box: drill buttons for
   * visuals with drill levels, then Focus mode and More options.
   */
  const header = $derived.by(() => {
    for (const name of [hoverVisual, selectedName]) {
      const info = name ? visualInfo.get(name) : undefined
      if (!info?.rect || !hasHeader(info.name) || !headerShown(info.header, canEdit)) continue
      const w = ((info.drill ? DRILL_BUTTONS.length : 0) + 2) * 22
      return {
        visual: info.name,
        drill: info.drill ?? null,
        x: info.rect.x + info.rect.width - w - 4,
        y: info.rect.y + 2,
        background: info.header?.background ?? null,
        foreground: info.header?.foreground ?? null,
      }
    }
    return null
  })

  const DRILL_BUTTONS: { action: DrillActionParam | 'mode'; icon: IconName; label: string }[] = [
    { action: 'up', icon: 'chevronUp', label: 'Drill up' },
    { action: 'mode', icon: 'chevronDown', label: 'Drill mode: a click on a data point drills down' },
    { action: 'next', icon: 'chevronDoubleRight', label: DRILL_COMMANDS[2].label },
    { action: 'expand', icon: 'hierarchy', label: DRILL_COMMANDS[3].label },
  ]

  function toggleDrillMode(visual: string) {
    drillMode = drillMode.includes(visual) ? drillMode.filter((v) => v !== visual) : [...drillMode, visual]
  }

  async function drill(reportId: number, pageId: number, hitId: string, target: string, targetReport: string | null) {
    const action = await run(() => backend.drillthrough(reportId, pageId, hitId, target, targetReport))
    if (action) onaction?.(action)
  }

  function ondblclick(event: MouseEvent) {
    const hit = hitOf(event)
    const type = hit ? visualInfo.get(hit.visual)?.visualType : undefined
    if (hit?.kind === 'dataPoint' && (type === 'pivotTable' || type === 'matrix') && !(event.target as Element).closest('.pbi-expander')) void toggleRow(hit.id)
  }

  async function toggleRow(hitId: string) {
    if (!rendered) return
    const { id: reportId } = report
    const { id: pageId } = page
    accept(await run(() => backend.toggleMatrixRow(reportId, pageId, hitId)))
  }

  // ---------------------------------------------------------------------------------------------
  // Wheel scrolling (tables, matrices, slicer lists, open popups)
  // ---------------------------------------------------------------------------------------------

  const scrollQueue = new Map<string, { dx: number; dy: number }>()
  let scrolling = false

  async function flushScroll() {
    if (scrolling) return
    scrolling = true
    try {
      while (scrollQueue.size > 0 && rendered) {
        const [visual, delta] = scrollQueue.entries().next().value as [string, { dx: number; dy: number }]
        scrollQueue.delete(visual)
        const { id: reportId } = report
        const { id: pageId } = page
        const dto = await run(() => backend.canvasScroll(reportId, pageId, visual, delta.dx, delta.dy))
        accept(dto)
      }
    } finally {
      scrolling = false
    }
  }

  function canScroll(it: CanvasInteractionOut, dx: number, dy: number): { x: boolean; y: boolean } {
    const s = it.scroll
    if (!s) return { x: false, y: false }
    return {
      x: (dx > 0 && s.x < s.maxX - 0.5) || (dx < 0 && s.x > 0.5),
      y: (dy > 0 && s.y < s.maxY - 0.5) || (dy < 0 && s.y > 0.5),
    }
  }

  $effect(() => {
    const el = pageEl
    if (!el || wireframe) return
    const wheel = (event: WheelEvent) => {
      // Ctrl/⌘ + wheel zooms the canvas (ReportView).
      if (event.ctrlKey || event.metaKey || !rendered) return
      const point = toPage(event)
      const it = scrollableAt(rendered.interactions, point.x, point.y)
      if (!it) return
      const { dx, dy } = wheelPixels(event)
      const can = canScroll(it, dx, dy)
      const queued = scrollQueue.has(it.visual)
      if (!can.x && !can.y && !queued) return
      event.preventDefault()
      const scale = zoom > 0 ? zoom : 1
      const prev = scrollQueue.get(it.visual) ?? { dx: 0, dy: 0 }
      scrollQueue.set(it.visual, { dx: prev.dx + dx / scale, dy: prev.dy + dy / scale })
      void flushScroll()
    }
    el.addEventListener('wheel', wheel, { passive: false })
    return () => el.removeEventListener('wheel', wheel)
  })

  // ---------------------------------------------------------------------------------------------
  // Tooltips
  // ---------------------------------------------------------------------------------------------

  interface Tip {
    x: number
    y: number
    lines: TooltipLine[]
    text: string | null
    code: string | null
    warn: boolean
    /** A report-page tooltip shown instead of the lines. */
    page?: TooltipPage | null
  }

  let tip = $state<Tip | null>(null)
  let tipPageHost = $state<HTMLDivElement | null>(null)
  let hoverId: string | null = null
  let hoverVisual = $state<string | null>(null)
  let tipTimer: ReturnType<typeof setTimeout> | undefined
  const tipCache = new Map<string, TooltipLine[]>()
  /** Report-page tooltips by hit (`null`: the visual has none), for the current render. */
  const tipPageCache = new Map<string, TooltipPage | null>()
  let tipCacheGeneration = -1

  /** Visual-level tooltip text: the query error with its DAX, or a button's tooltip. */
  function visualTip(hit: Hit): Omit<Tip, 'x' | 'y'> | null {
    const info = visualInfo.get(hit.visual)
    if (!info) return null
    if (info.error) {
      const full = info.tooltip ?? info.error
      const cut = full.indexOf('\n\n')
      return { lines: [], text: cut >= 0 ? full.slice(0, cut) : full, code: cut >= 0 ? full.slice(cut + 2) : null, warn: true }
    }
    if (hit.kind === 'button' && info.tooltip) return { lines: [], text: info.tooltip, code: null, warn: false }
    if (info.truncated && hit.kind === 'visual') return { lines: [], text: 'Not all data is shown: the query was cut at the row limit.', code: null, warn: false }
    return null
  }

  async function showTip(hit: Hit, x: number, y: number) {
    const local = visualTip(hit)
    if (local) {
      tip = { ...local, x, y }
      return
    }
    if (hit.kind !== 'dataPoint' || !rendered) return
    const { generation } = rendered
    const { id: reportId } = report
    const { id: pageId } = page
    if (tipCacheGeneration !== generation) {
      tipCacheGeneration = generation
      tipPageCache.clear()
    }
    let tipPage = tipPageCache.get(hit.id)
    if (tipPage === undefined) {
      const result = await backend.tooltipPage(reportId, pageId, hit.id)
      if (hoverId !== hit.id || rendered?.generation !== generation) return
      tipPage = result.ok ? result.value : null
      tipPageCache.set(hit.id, tipPage)
    }
    if (tipPage) {
      tip = { lines: [], text: null, code: null, warn: false, page: tipPage, x, y }
      return
    }
    let lines = tipCache.get(hit.id)
    if (!lines) {
      const result = await backend.visualTooltip(reportId, pageId, hit.id)
      if (!result.ok || hoverId !== hit.id || rendered?.generation !== generation) return
      lines = result.value.lines
      tipCache.set(hit.id, lines)
    }
    if (lines.length > 0 && hoverId === hit.id) tip = { lines, text: null, code: null, warn: false, x, y }
  }

  function onpointermove(event: PointerEvent) {
    if (!rendered || (event.target as Element | null)?.closest?.('.chrome-control')) return
    const hit = hitOf(event)
    hoverVisual = hit?.visual ?? null
    const key = hit?.id ?? null
    if (key !== hoverId) {
      hoverId = key
      clearTimeout(tipTimer)
      tip = null
      if (hit) {
        const { clientX, clientY } = event
        tipTimer = setTimeout(() => void showTip(hit, clientX, clientY), hit.kind === 'dataPoint' ? 250 : 500)
      }
    } else if (tip) {
      tip = { ...tip, x: event.clientX, y: event.clientY }
    }
  }

  function onpointerleave() {
    hoverId = null
    hoverVisual = null
    clearTimeout(tipTimer)
    tip = null
  }

  const tipWidth = $derived(tip?.page ? tip.page.width + 2 : 300)
  const tipHeight = $derived(tip?.page ? tip.page.height + 2 : 160)
  const tipLeft = $derived(tip ? (tip.x + tipWidth > window.innerWidth ? Math.max(4, tip.x - tipWidth) : tip.x + 14) : 0)
  const tipTop = $derived(tip ? (tip.y + tipHeight > window.innerHeight ? Math.max(4, tip.y - tipHeight) : tip.y + 16) : 0)

  $effect(() => {
    const p = tip?.page
    if (!tipPageHost || !p) return
    const el = sanitizeSvg(p.svg, `pbi${++svgSeq}-`)
    if (el) {
      el.setAttribute('width', '100%')
      el.setAttribute('height', '100%')
      el.setAttribute('aria-label', `Tooltip: ${p.displayName}`)
      el.setAttribute('role', 'img')
    }
    tipPageHost.replaceChildren(...(el ? [el] : []))
  })

  // ---------------------------------------------------------------------------------------------
  // Slicer search box and "Clear selections"
  // ---------------------------------------------------------------------------------------------

  let searchEdit = $state<{ visual: string; text: string } | null>(null)
  let searchInput = $state<HTMLInputElement | null>(null)
  let searchTimer: ReturnType<typeof setTimeout> | undefined
  const searchRect = $derived(searchEdit ? (rendered?.interactions.find((i) => i.visual === searchEdit?.visual)?.search ?? null) : null)

  async function openSearch(it: CanvasInteractionOut) {
    searchEdit = { visual: it.visual, text: it.searchText }
    await tick()
    searchInput?.focus()
    searchInput?.select()
  }

  function applySearch(delay: number) {
    const edit = searchEdit
    if (!edit || !rendered) return
    clearTimeout(searchTimer)
    const { id: reportId } = report
    const { id: pageId } = page
    searchTimer = setTimeout(() => {
      void run(() => backend.setSlicerSearch(reportId, pageId, edit.visual, edit.text)).then(accept)
    }, delay)
  }

  function searchKeydown(event: KeyboardEvent) {
    if (!searchEdit) return
    if (event.key === 'Escape') {
      event.stopPropagation()
      if (searchEdit.text) {
        searchEdit.text = ''
        applySearch(0)
      } else searchEdit = null
    } else if (event.key === 'Enter') {
      applySearch(0)
    }
  }

  /** The hovered slicer's "Clear selections" eraser (right end of its header). */
  const eraser = $derived.by(() => {
    const it = rendered?.interactions.find((i) => i.visual === hoverVisual && i.kind === 'slicer' && i.hasSelection)
    return it?.header ? { visual: it.visual, x: it.header.x + it.header.width - 22, y: it.header.y + 1 } : null
  })

  /** "Apply" buttons of slicers with a pending selection (query reduction: one per slicer). */
  const applyButtons = $derived(
    (rendered?.interactions ?? [])
      .filter((i) => i.kind === 'slicer' && i.applyButton && i.pending)
      .flatMap((i) => {
        const r = visualInfo.get(i.visual)?.rect
        return r ? [{ visual: i.visual, x: r.x + r.width - 52, y: r.y + r.height - 26 }] : []
      }),
  )

  async function applySlicer(visual: string) {
    if (!rendered) return
    const { id: reportId } = report
    const { id: pageId } = page
    accept(await run(() => backend.applySlicers(reportId, pageId, visual)))
  }

  async function clearSlicer(visual: string) {
    if (!rendered) return
    const { id: reportId } = report
    const { id: pageId } = page
    accept(await run(() => backend.clearSelections(reportId, pageId, visual)))
  }

  // ---------------------------------------------------------------------------------------------
  // Range ("Between") and relative date slicers
  // ---------------------------------------------------------------------------------------------

  const rangeSlicers = $derived((rendered?.interactions ?? []).flatMap((i) => (i.range ? [{ visual: i.visual, range: i.range }] : [])))
  const relativeSlicers = $derived((rendered?.interactions ?? []).flatMap((i) => (i.relative ? [{ visual: i.visual, rel: i.relative }] : [])))
  /** A handle being dragged (or stepped with the keyboard) and its value. */
  let drag = $state<{ visual: string; which: 'low' | 'high'; value: number } | null>(null)

  const bound = (r: RangeOut, which: 'low' | 'high') => (which === 'low' ? (r.low ?? r.min) : (r.high ?? r.max))
  const handleValue = (visual: string, r: RangeOut, which: 'low' | 'high') => (drag?.visual === visual && drag.which === which ? drag.value : bound(r, which))

  async function setRange(visual: string, low: RangeBound | null, high: RangeBound | null) {
    if (!rendered) return
    const { id: reportId } = report
    const { id: pageId } = page
    accept(await run(() => backend.setRange(reportId, pageId, visual, low, high)))
  }

  function commitRange(visual: string, r: RangeOut, which: 'low' | 'high', value: number) {
    if (r.single) {
      void setRange(visual, rangeBound(r, value), null)
      return
    }
    const other = which === 'low' ? r.high : r.low
    const otherBound = other == null ? null : rangeBound(r, other)
    const v = rangeBound(r, value)
    void setRange(visual, which === 'low' ? v : otherBound, which === 'low' ? otherBound : v)
  }

  /** The value of a dragged handle, kept between the other handle and the data range (a single value slider's on its steps). */
  function clampHandle(r: RangeOut, which: 'low' | 'high', v: number): number {
    if (r.single) return Math.min(r.max ?? v, Math.max(r.min ?? v, snap(r, v)))
    const lo = which === 'low' ? (r.min ?? v) : (bound(r, 'low') ?? r.min ?? v)
    const hi = which === 'high' ? (r.max ?? v) : (bound(r, 'high') ?? r.max ?? v)
    return Math.min(hi, Math.max(lo, v))
  }

  function handleDown(event: PointerEvent, visual: string, which: 'low' | 'high', r: RangeOut) {
    event.stopPropagation()
    const value = bound(r, which)
    if (value == null) return
    ;(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId)
    drag = { visual, which, value }
  }

  function handleMove(event: PointerEvent, r: RangeOut) {
    if (!drag) return
    event.stopPropagation()
    const v = valueAt(r, toPage(event).x)
    if (v != null) drag.value = clampHandle(r, drag.which, v)
  }

  function handleUp(event: PointerEvent, r: RangeOut) {
    const d = drag
    drag = null
    if (!d) return
    event.stopPropagation()
    if (d.value !== bound(r, d.which)) commitRange(d.visual, r, d.which, d.value)
  }

  function handleKey(event: KeyboardEvent, visual: string, which: 'low' | 'high', r: RangeOut) {
    const value = bound(r, which)
    if (value == null) return
    const delta = { ArrowLeft: -1, ArrowDown: -1, ArrowRight: 1, ArrowUp: 1 }[event.key]
    let next: number | undefined
    if (delta) next = value + delta * step(r)
    else if (event.key === 'Home') next = r.min ?? undefined
    else if (event.key === 'End') next = r.max ?? undefined
    if (next == null) return
    event.preventDefault()
    event.stopPropagation()
    next = clampHandle(r, which, next)
    if (next !== value) commitRange(visual, r, which, next)
  }

  function boxChange(event: Event, visual: string, which: 'low' | 'high', r: RangeOut) {
    const input = event.currentTarget as HTMLInputElement
    const text = input.value.trim()
    const v = text === '' ? null : parseRangeInput(r, text)
    if (text !== '' && v == null) {
      input.value = which === 'low' ? r.lowText : r.highText
      return
    }
    if (r.single) {
      void setRange(visual, typeof v === 'number' ? snap(r, v) : v, null)
      return
    }
    const other = which === 'low' ? r.high : r.low
    const otherBound = other == null ? null : rangeBound(r, other)
    void setRange(visual, which === 'low' ? v : otherBound, which === 'low' ? otherBound : v)
  }

  async function setRelative(visual: string, rel: RelativeOut, change: { anchor?: RelativeAnchorArg; duration?: number; period?: RelativePeriodArg }) {
    if (!rendered) return
    const anchor = change.anchor ?? rel.anchor
    const duration = Math.max(1, Math.min(100_000, Math.round(change.duration ?? rel.duration ?? 1)))
    const period = periodFor(anchor, rel.time, change.period ?? rel.period)
    const { id: reportId } = report
    const { id: pageId } = page
    accept(await run(() => backend.setRelativeDate(reportId, pageId, visual, { anchor, duration, period, includeToday: rel.includeToday })))
  }

  // ---------------------------------------------------------------------------------------------
  // Keyboard
  // ---------------------------------------------------------------------------------------------

  async function onkeydown(event: KeyboardEvent) {
    // An open context menu takes Esc for itself (its window listener is registered after this one).
    if (event.key !== 'Escape' || event.defaultPrevented || !rendered || menu) return
    const target = event.target as HTMLElement | null
    if (target && (target.isContentEditable || ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName))) return
    if (document.querySelector('[aria-modal="true"]')) return
    tip = null
    const { id: reportId } = report
    const { id: pageId } = page
    if (rendered.interactions.some((i) => i.dropdownOpen)) {
      accept(await run(() => backend.closePopups(reportId, pageId)))
    } else if (rendered.selections.some((s) => s.kind === 'crossFilter')) {
      accept(await run(() => backend.clearSelections(reportId, pageId, null)))
    }
  }

  function focusKey(event: KeyboardEvent, v: VisualDto) {
    if (event.key === 'Enter' || event.key === ' ') {
      event.preventDefault()
      onselectvisual(v.id)
      return
    }
    if (!canEdit) return
    if (event.key === 'Delete' || event.key === 'Backspace') {
      event.preventDefault()
      ondeletevisual?.(v.id)
      return
    }
    if (event.ctrlKey || event.metaKey) return
    const base = visualInfo.get(v.name)?.rect ?? dtoRect(v)
    const edit = keyboardEdit(event.key, event, base, { width, height })
    if (edit) {
      event.preventDefault()
      const r = edit.rect
      if (edit.kind === 'move') onmovevisual?.(v.id, r.x, r.y)
      else onresizevisual?.(v.id, r.x, r.y, r.width, r.height)
    } else if (nudgeDeltaForKey(event.key, event.shiftKey)) {
      event.preventDefault()
    }
  }

  // Focusable visuals (keyboard navigation): visible, non-group, in tab order.
  const focusables = $derived(
    (rendered?.visuals ?? [])
      .filter((v) => !v.hidden && v.rect && v.rect.width > 0 && !byName.get(v.name)?.isGroup)
      .map((v) => ({ info: v, dto: byName.get(v.name) }))
      .filter((v): v is { info: (typeof v)['info']; dto: VisualDto } => !!v.dto),
  )
  const selectedRect = $derived(
    dragState && dragState.visualId === selectedVisualId
      ? dragState.current
      : selectedName
        ? (visualInfo.get(selectedName)?.rect ?? (selectedDto ? dtoRect(selectedDto) : null))
        : null,
  )

  // Wireframe (browser preview without the Rust backend).
  const label = (v: VisualDto) => v.title ?? v.fields[0]?.displayName ?? visualKind(v.visualType).label
</script>

<svelte:window {onkeydown} />

<!-- Keyboard: the focusable visual targets below and Esc (window). -->
<!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_noninteractive_element_interactions -->
<div
  class="page"
  class:busy={slow}
  bind:this={pageEl}
  style:width={px(width)}
  style:height={px(height)}
  role="region"
  aria-label={`${report.name} › ${page.displayName}`}
  aria-busy={pending > 0}
  data-page-id={page.id}
  data-data-version={dataVersion}
  data-filter-count={filters?.filters.length ?? 0}
  {onclick}
  {ondblclick}
  {oncontextmenu}
  {onpointermove}
  onpointerleave={onpointerleave}
>
  {#if wireframe}
    {#each page.visuals.filter((v) => !v.isGroup && !v.hidden) as v (v.id)}
      <button
        class="wire"
        class:selected={selectedVisualId === v.id}
        style:left={px(v.position.x)}
        style:top={px(v.position.y)}
        style:width={px(v.position.width)}
        style:height={px(v.position.height)}
        onclick={(e) => {
          e.stopPropagation()
          onselectvisual(v.id)
        }}
        title={`${label(v)} (${visualKind(v.visualType).label})`}
      >
        <Icon name={visualKind(v.visualType).icon} size={14} />
        <span>{label(v)}</span>
      </button>
    {/each}
  {:else}
    <div class="svg-layer" bind:this={svgHost}></div>
    <div class="overlay-layer" bind:this={overlayHost}></div>

    <div class="chrome-layer">
      {#if selectedRect}
        <div
          class="selected-outline"
          class:editable={canEdit}
          style:left={px(selectedRect.x)}
          style:top={px(selectedRect.y)}
          style:width={px(selectedRect.width)}
          style:height={px(selectedRect.height)}
        >
          {#if canEdit}
            {#each MOVE_EDGES as edge (edge)}
              <!-- svelte-ignore a11y_no_static_element_interactions -->
              <span
                class={`move-edge ${edge}`}
                aria-hidden="true"
                onpointerdown={(e) => beginDrag(e, 'move')}
                onpointermove={moveDrag}
                onpointerup={endDrag}
                onpointercancel={endDrag}
              ></span>
            {/each}
            {#each RESIZE_HANDLES as h (h)}
              <!-- svelte-ignore a11y_no_static_element_interactions -->
              <span
                class={`handle ${h}`}
                aria-hidden="true"
                onpointerdown={(e) => beginDrag(e, h)}
                onpointermove={moveDrag}
                onpointerup={endDrag}
                onpointercancel={endDrag}
              ></span>
            {/each}
          {:else}
            <span class="handle tl"></span><span class="handle tr"></span><span class="handle bl"></span><span class="handle br"></span>
          {/if}
        </div>
      {/if}
      {#if canEdit}
        <span id={editHelpId} class="visually-hidden">Arrow keys move the visual, Alt+arrow keys resize it, add Shift for 10 pixel steps, Delete removes it.</span>
      {/if}
      {#each focusables as { info, dto } (info.name)}
        {#if info.rect}
          <div
            class="focus-target"
            tabindex="0"
            role="button"
            aria-label={`${info.title ?? visualKind(info.visualType).label} (${visualKind(info.visualType).label})${info.error ? ' — error' : ''}`}
            aria-keyshortcuts={canEdit ? 'ArrowLeft ArrowRight ArrowUp ArrowDown Alt+ArrowLeft Alt+ArrowRight Alt+ArrowUp Alt+ArrowDown Delete' : undefined}
            aria-describedby={canEdit ? editHelpId : undefined}
            style:left={px(info.rect.x)}
            style:top={px(info.rect.y)}
            style:width={px(info.rect.width)}
            style:height={px(info.rect.height)}
            onkeydown={(e) => focusKey(e, dto)}
          ></div>
        {/if}
      {/each}
      {#if eraser}
        <button
          class="chrome-control eraser"
          style:left={px(eraser.x)}
          style:top={px(eraser.y)}
          title="Clear selections"
          aria-label="Clear selections"
          onclick={(e) => {
            e.stopPropagation()
            void clearSlicer(eraser.visual)
          }}
        >
          <Icon name="close" size={12} />
        </button>
      {/if}
      {#each applyButtons as b (b.visual)}
        <button
          class="chrome-control apply-slicer"
          style:left={px(b.x)}
          style:top={px(b.y)}
          title="Apply the pending selection"
          onclick={(e) => {
            e.stopPropagation()
            void applySlicer(b.visual)
          }}
        >
          Apply
        </button>
      {/each}
      {#if header}
        {@const h = header}
        {@const focused = rendered?.focus?.visual === h.visual}
        <div
          class="chrome-control drill-header"
          role="toolbar"
          aria-label="Visual header"
          style:left={px(h.x)}
          style:top={px(h.y)}
          style:--header-bg={h.background}
          style:--header-fg={h.foreground}
        >
          {#if h.drill}
            {@const levels = h.drill}
            {#each DRILL_BUTTONS as b (b.action)}
              {@const on = b.action === 'mode' && drillMode.includes(h.visual)}
              <button
                class="drill-button"
                class:on
                title={b.label}
                aria-label={b.label}
                aria-pressed={b.action === 'mode' ? on : undefined}
                disabled={b.action === 'mode' ? !levels.canDrillDown && !on : !canDrill(levels, b.action, false)}
                onclick={(e) => {
                  e.stopPropagation()
                  if (b.action === 'mode') toggleDrillMode(h.visual)
                  else void drillAct(report.id, page.id, h.visual, b.action)
                }}
              >
                <Icon name={b.icon} size={12} />
              </button>
            {/each}
          {/if}
          <button
            class="drill-button"
            class:on={focused}
            title={focused ? 'Back to report' : 'Focus mode'}
            aria-label={focused ? 'Back to report' : 'Focus mode'}
            aria-pressed={focused}
            onclick={(e) => {
              e.stopPropagation()
              toggleFocus(h.visual)
            }}
          >
            <Icon name="fitPage" size={12} />
          </button>
          <button class="drill-button" title="More options" aria-label="More options" aria-haspopup="menu" onclick={(e) => openOptions(e, h.visual)}>
            <Icon name="more" size={12} />
          </button>
        </div>
      {/if}
      {#if rendered?.focus}
        <button
          class="chrome-control back-to-report"
          style:left={px(4)}
          style:top={px(2)}
          onclick={(e) => {
            e.stopPropagation()
            void pageOp(() => backend.focusVisual(report.id, page.id, null))
          }}
        >
          <Icon name="back" size={12} /> Back to report
        </button>
      {/if}
      {#if searchEdit && searchRect}
        <input
          class="chrome-control slicer-search"
          bind:this={searchInput}
          type="search"
          placeholder="Search"
          aria-label="Search the slicer"
          style:left={px(searchRect.x)}
          style:top={px(searchRect.y)}
          style:width={px(searchRect.width)}
          style:height={px(searchRect.height)}
          style:font-size={px(12)}
          bind:value={searchEdit.text}
          oninput={() => applySearch(200)}
          onkeydown={searchKeydown}
          onblur={() => (searchEdit = null)}
          onclick={(e) => e.stopPropagation()}
        />
      {/if}
      {#each rangeSlicers as { visual, range: r } (visual)}
        {#each [['low', r.lowBox], ['high', r.highBox]] as const as [which, box] (which)}
          {@const v = handleValue(visual, r, which)}
          {#if box}
            <input
              class="chrome-control range-box"
              type="text"
              aria-label={r.single ? 'Value' : which === 'low' ? 'Start of the range' : 'End of the range'}
              style:left={px(box.x)}
              style:top={px(box.y)}
              style:width={px(box.width)}
              style:height={px(box.height)}
              value={drag?.visual === visual && drag.which === which && v != null ? rangeText(r, v) : which === 'low' ? r.lowText : r.highText}
              onchange={(e) => boxChange(e, visual, which, r)}
              onkeydown={(e) => {
                if (e.key === 'Enter') (e.currentTarget as HTMLInputElement).blur()
              }}
              onclick={(e) => e.stopPropagation()}
            />
          {/if}
          {@const t = r.track}
          {#if t && (box || (!r.lowBox && !r.highBox)) && v != null && r.min != null && r.max != null}
            <div
              class="chrome-control range-handle"
              class:dragging={drag?.visual === visual && drag.which === which}
              role="slider"
              tabindex="0"
              aria-label={r.single ? 'Value' : which === 'low' ? 'Range start' : 'Range end'}
              aria-valuemin={r.min}
              aria-valuemax={r.max}
              aria-valuenow={v}
              aria-valuetext={rangeText(r, v)}
              style:left={px(handleX(r, v))}
              style:top={px(t.y + t.height / 2)}
              style:width={px(HANDLE_SIZE)}
              style:height={px(HANDLE_SIZE)}
              onpointerdown={(e) => handleDown(e, visual, which, r)}
              onpointermove={(e) => handleMove(e, r)}
              onpointerup={(e) => handleUp(e, r)}
              onpointercancel={() => (drag = null)}
              onkeydown={(e) => handleKey(e, visual, which, r)}
              onclick={(e) => e.stopPropagation()}
            ></div>
          {/if}
        {/each}
      {/each}
      {#each relativeSlicers as { visual, rel } (visual)}
        <select
          class="chrome-control relative-box"
          aria-label="Relative date anchor"
          style:left={px(rel.anchorBox.x)}
          style:top={px(rel.anchorBox.y)}
          style:width={px(rel.anchorBox.width)}
          style:height={px(rel.anchorBox.height)}
          value={rel.anchor}
          onchange={(e) => void setRelative(visual, rel, { anchor: (e.currentTarget as HTMLSelectElement).value as RelativeAnchorArg })}
          onclick={(e) => e.stopPropagation()}
        >
          <option value="last">Last</option>
          <option value="next">Next</option>
          <option value="this">This</option>
        </select>
        {#if rel.durationBox}
          <input
            class="chrome-control relative-box"
            type="number"
            min="1"
            max="100000"
            aria-label="Number of periods"
            style:left={px(rel.durationBox.x)}
            style:top={px(rel.durationBox.y)}
            style:width={px(rel.durationBox.width)}
            style:height={px(rel.durationBox.height)}
            value={rel.duration ?? ''}
            onchange={(e) => {
              const n = Number((e.currentTarget as HTMLInputElement).value)
              if (Number.isFinite(n) && n >= 1) void setRelative(visual, rel, { duration: n })
            }}
            onclick={(e) => e.stopPropagation()}
          />
        {/if}
        <select
          class="chrome-control relative-box"
          aria-label="Relative date period"
          style:left={px(rel.periodBox.x)}
          style:top={px(rel.periodBox.y)}
          style:width={px(rel.periodBox.width)}
          style:height={px(rel.periodBox.height)}
          value={periodFor(rel.anchor, rel.time, rel.period)}
          onchange={(e) => void setRelative(visual, rel, { period: (e.currentTarget as HTMLSelectElement).value as RelativePeriodArg })}
          onclick={(e) => e.stopPropagation()}
        >
          {#each relativePeriods(rel.anchor, rel.time) as o (o.value)}
            <option value={o.value}>{o.label}</option>
          {/each}
        </select>
      {/each}
    </div>

    {#if !rendered && pending > 0}
      <div class="shimmer" aria-hidden="true"></div>
    {/if}
    {#if slow && rendered}
      <div class="progress" aria-hidden="true"></div>
    {/if}
    {#if failure && !rendered}
      <div class="failure" role="alert">
        <Icon name="warning" size={20} />
        <p>The page could not be rendered.</p>
        <p class="detail">{failure}</p>
        <button
          onclick={(e) => {
            e.stopPropagation()
            void load(report.id, page.id)
          }}>Try again</button
        >
      </div>
    {/if}
  {/if}
</div>

{#if tip}
  <div class="tooltip" class:warn={tip.warn} class:page-tip={!!tip.page} role="tooltip" style:left={`${tipLeft}px`} style:top={`${tipTop}px`}>
    {#if tip.page}
      <div class="tip-page" bind:this={tipPageHost} style:width={`${tip.page.width}px`} style:height={`${tip.page.height}px`}></div>
    {/if}
    {#if tip.text}
      <p class="tip-text">{#if tip.warn}<Icon name="warning" size={14} />{/if}{tip.text}</p>
    {/if}
    {#if tip.code}<pre>{tip.code}</pre>{/if}
    {#each tip.lines as l, i (i)}
      <div class="tip-line"><span class="tip-label">{l.label}</span><span class="tip-value">{l.value}</span></div>
    {/each}
  </div>
{/if}

{#if menu}
  <Menu items={menu.items} x={menu.x} y={menu.y} label={menu.label} onclose={() => (menu = null)} />
{/if}

<style>
  .page {
    position: relative;
    flex: none;
    background: #fff;
    box-shadow:
      0 1.6px 3.6px rgb(0 0 0 / 0.13),
      0 0.3px 0.9px rgb(0 0 0 / 0.11);
    user-select: none;
  }

  .svg-layer,
  .overlay-layer,
  .chrome-layer {
    position: absolute;
    inset: 0;
  }

  .svg-layer :global(svg) {
    display: block;
  }

  /* Popups overflow the page; only the popup itself takes pointer events. */
  .overlay-layer {
    z-index: 2;
    pointer-events: none;
  }

  .overlay-layer :global(svg) {
    display: block;
    overflow: visible;
    pointer-events: none;
  }

  .overlay-layer :global(.pbi-slicer-popup) {
    pointer-events: auto;
  }

  .page :global([data-hit*='|dataPoint|']),
  .page :global([data-hit*='|slicerItem|']),
  .page :global([data-hit$='|button']),
  .page :global([data-hit*='|navItem|']),
  .page :global(.pbi-expander) {
    cursor: pointer;
  }

  .chrome-layer {
    z-index: 3;
    pointer-events: none;
  }

  .selected-outline {
    position: absolute;
    border: 1px solid #8a8886;
    pointer-events: none;
  }

  .selected-outline.editable {
    border-color: var(--color-brand);
  }

  .move-edge {
    position: absolute;
    pointer-events: auto;
    cursor: move;
  }

  .move-edge.top {
    top: -4px;
    right: 6px;
    left: 6px;
    height: 8px;
  }

  .move-edge.bottom {
    right: 6px;
    bottom: -4px;
    left: 6px;
    height: 8px;
  }

  .move-edge.left {
    top: 6px;
    bottom: 6px;
    left: -4px;
    width: 8px;
  }

  .move-edge.right {
    top: 6px;
    right: -4px;
    bottom: 6px;
    width: 8px;
  }

  .handle {
    position: absolute;
    width: 6px;
    height: 6px;
    border: 1px solid #605e5c;
    background: #fff;
  }

  .selected-outline.editable .handle {
    width: 7px;
    height: 7px;
    border-color: var(--color-brand);
    pointer-events: auto;
  }

  .tl,
  .nw {
    top: -4px;
    left: -4px;
    cursor: nwse-resize;
  }

  .n {
    top: -4px;
    left: 50%;
    transform: translateX(-50%);
    cursor: ns-resize;
  }

  .tr,
  .ne {
    top: -4px;
    right: -4px;
    cursor: nesw-resize;
  }

  .e {
    top: 50%;
    right: -4px;
    transform: translateY(-50%);
    cursor: ew-resize;
  }

  .br,
  .se {
    right: -4px;
    bottom: -4px;
    cursor: nwse-resize;
  }

  .s {
    bottom: -4px;
    left: 50%;
    transform: translateX(-50%);
    cursor: ns-resize;
  }

  .bl,
  .sw {
    bottom: -4px;
    left: -4px;
    cursor: nesw-resize;
  }

  .w {
    top: 50%;
    left: -4px;
    transform: translateY(-50%);
    cursor: ew-resize;
  }

  /* Keyboard focus only (reading view shows no outline on click). */
  .focus-target {
    position: absolute;
    pointer-events: none;
  }

  .focus-target:focus {
    outline: none;
  }

  .focus-target:focus-visible {
    outline: 2px solid var(--color-brand);
    outline-offset: 1px;
  }

  .chrome-control {
    position: absolute;
    pointer-events: auto;
  }

  .eraser {
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    padding: 0;
    border: none;
    border-radius: 2px;
    background: var(--header-bg, rgb(255 255 255 / 0.85));
    color: var(--header-fg, #605e5c);
    cursor: pointer;
  }

  .apply-slicer {
    width: 48px;
    height: 22px;
    padding: 0;
    border: none;
    border-radius: 2px;
    background: #117865;
    color: #fff;
    font: inherit;
    font-size: 12px;
    cursor: pointer;
  }

  .apply-slicer:hover {
    background: #0e6253;
  }

  .eraser:hover {
    background: #f3f2f1;
    color: #252423;
  }

  .drill-header {
    display: flex;
    gap: 2px;
  }

  .drill-button {
    display: grid;
    place-items: center;
    width: 20px;
    height: 20px;
    padding: 0;
    border: none;
    border-radius: 2px;
    background: var(--header-bg, rgb(255 255 255 / 0.85));
    color: var(--header-fg, #605e5c);
    cursor: pointer;
  }

  .drill-button:hover:not(:disabled) {
    background: #f3f2f1;
    color: #252423;
  }

  .drill-button.on {
    background: var(--color-brand);
    color: #fff;
  }

  .back-to-report {
    display: flex;
    align-items: center;
    gap: 4px;
    height: 22px;
    padding: 0 8px;
    border: none;
    border-radius: 2px;
    background: rgb(255 255 255 / 0.9);
    color: #252423;
    font: inherit;
    font-size: 12px;
    cursor: pointer;
  }

  .back-to-report:hover {
    background: #f3f2f1;
  }

  .drill-button:disabled {
    color: #c8c6c4;
    cursor: default;
  }

  .slicer-search {
    box-sizing: border-box;
    padding: 0 6px 0 24px;
    border: 1px solid var(--color-brand);
    border-radius: 0;
    outline: none;
    background: #fff;
    color: #252423;
    font-family: Selawik, 'Segoe UI', sans-serif;
  }

  .range-box,
  .relative-box {
    box-sizing: border-box;
    padding: 0 4px;
    border: 1px solid #c8c6c4;
    border-radius: 0;
    background: #fff;
    color: #252423;
    font-family: Selawik, 'Segoe UI', sans-serif;
    font-size: 12px;
  }

  .range-box:focus,
  .relative-box:focus {
    border-color: var(--color-brand);
    outline: none;
  }

  .range-handle {
    box-sizing: border-box;
    transform: translate(-50%, -50%);
    border: 2px solid #605e5c;
    border-radius: 50%;
    background: #fff;
    cursor: grab;
    touch-action: none;
  }

  .range-handle.dragging {
    cursor: grabbing;
  }

  .range-handle:focus-visible {
    outline: 2px solid var(--color-brand);
    outline-offset: 1px;
  }

  .shimmer {
    position: absolute;
    inset: 0;
    background: linear-gradient(100deg, #fff 30%, #f3f2f1 50%, #fff 70%);
    background-size: 300% 100%;
    animation: shimmer 1.2s linear infinite;
  }

  @keyframes shimmer {
    from {
      background-position: 100% 0;
    }
    to {
      background-position: 0 0;
    }
  }

  .progress {
    position: absolute;
    top: 0;
    left: 0;
    z-index: 4;
    width: 100%;
    height: 2px;
    overflow: hidden;
    background: linear-gradient(90deg, transparent, var(--color-brand), transparent);
    background-size: 40% 100%;
    background-repeat: no-repeat;
    animation: progress 1s ease-in-out infinite;
  }

  @keyframes progress {
    from {
      background-position: -40% 0;
    }
    to {
      background-position: 140% 0;
    }
  }

  .failure {
    position: absolute;
    inset: 0;
    display: flex;
    flex-direction: column;
    align-items: center;
    justify-content: center;
    gap: 6px;
    padding: 24px;
    color: var(--color-text-muted);
    text-align: center;
  }

  .failure p {
    margin: 0;
  }

  .failure .detail {
    max-width: 60ch;
    font-size: 12px;
    word-break: break-word;
  }

  /* Desktop-like visual tooltip: white card, gray labels, dark values. */
  .tooltip {
    position: fixed;
    z-index: 300;
    max-width: 320px;
    padding: 8px 10px;
    border: 1px solid #e1dfdd;
    border-radius: 2px;
    background: #fff;
    box-shadow: 0 3.2px 7.2px rgb(0 0 0 / 0.13), 0 0.6px 1.8px rgb(0 0 0 / 0.11);
    color: #252423;
    font-family: 'Segoe UI', Selawik, sans-serif;
    font-size: 12px;
    pointer-events: none;
  }

  .tooltip.warn {
    max-width: 420px;
  }

  /* A report-page tooltip: the page at its own size. */
  .tooltip.page-tip {
    max-width: none;
    padding: 0;
  }

  .tip-page :global(svg) {
    display: block;
  }

  .tip-line {
    display: flex;
    gap: 12px;
    justify-content: space-between;
    line-height: 18px;
  }

  .tip-label {
    color: #605e5c;
  }

  .tip-value {
    font-weight: 600;
    text-align: right;
    overflow-wrap: anywhere;
  }

  .tip-text {
    display: flex;
    align-items: flex-start;
    gap: 6px;
    margin: 0;
    white-space: pre-wrap;
  }

  .warn .tip-text :global(svg) {
    flex: none;
    color: #c50f1f;
  }

  .tooltip pre {
    max-height: 200px;
    margin: 6px 0 0;
    padding: 6px;
    overflow: hidden;
    background: var(--color-code-bg);
    font-family: var(--font-mono);
    font-size: 11px;
    white-space: pre-wrap;
  }

  /* Wireframe (browser preview). */
  .wire {
    position: absolute;
    display: flex;
    align-items: flex-start;
    gap: 5px;
    padding: 6px 8px;
    overflow: hidden;
    border: 1px solid #e6e6e6;
    border-radius: 2px;
    background: #fff;
    color: var(--color-text-muted);
    font-size: 12px;
    text-align: left;
    cursor: pointer;
  }

  .wire.selected {
    border-color: #666;
  }

  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
</style>
