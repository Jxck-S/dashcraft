<script lang="ts">
  import { tick, untrack } from 'svelte'
  import Icon, { type IconName } from '../Icon.svelte'
  import Menu from '../shell/Menu.svelte'
  import type { ModelTreeDto, RelationshipDto, TableDto } from '../../lib/bindings'
  import {
    FOOTER_H,
    HEADER_H,
    MAX_ROWS,
    ROW_H,
    addRelatedOperation,
    addTablesOperation,
    columnDraft,
    currentLayout,
    layoutCards,
    layoutNameProblem,
    layoutTabs,
    moveOperation,
    oneSideColumns,
  } from '../../lib/diagram'
  import { CARDINALITY, CROSS_FILTER, daxColumnRef, nameTooltip, type SelectedId } from '../../lib/model'
  import type { RelationshipDraft } from '../../lib/modeling'
  import type { DiagramOperation, ModelDiagramOut } from '../../lib/ops'
  import type { MenuItem } from '../../lib/shell'

  // Model view: the diagram of table cards and relationship lines (cardinality at both ends,
  // cross-filter direction arrows in the middle, inactive dashed). Positions come from the
  // model's layouts (diagramLayout.json) when it has them, else from a layered auto-layout (fact
  // tables left, the tables they look up to the right). Drag the background to pan, Ctrl/⌘ +
  // wheel to zoom. Editing (M10.7, `model.diagram.update`, each an undo step saved with the
  // model): drag a card's header to move it, drag a column onto a column of another table to
  // create a relationship, and the layout tabs at the bottom (+ for a new layout; right-click a
  // tab to rename or delete it, a card to add its related tables or remove it from a layout).
  // A card's menu and the Delete key also delete the table from the model (M10.1, in App).
  let {
    tree,
    diagram,
    selected,
    onselect,
    zoom,
    onzoom,
    fitToken,
    canEdit,
    onupdate,
    onrelate,
    deleteItems,
  }: {
    tree: ModelTreeDto | null
    diagram: ModelDiagramOut | null
    selected: SelectedId
    onselect: (id: number) => void
    /** Percent (100 = 100%). */
    zoom: number
    onzoom: (percent: number) => void
    /** Bumped by the status bar's "Fit to screen". */
    fitToken: number
    /** The document has a local model: layouts and relationships can be edited. */
    canEdit: boolean
    /** `model.diagram.update` as one undo step; resolves the layouts after it, or `null` when it failed. */
    onupdate: (operations: DiagramOperation[], label: string) => Promise<ModelDiagramOut | null>
    /** A column dropped on a column of another table: opens the Create relationship form. */
    onrelate: (draft: RelationshipDraft) => void
    /** A table card's "Delete from model" (M10.1): asks first, with what refers to the table. */
    deleteItems?: (id: number) => MenuItem[]
  } = $props()

  interface Row {
    id: number
    name: string
    icon: IconName | null
    hidden: boolean
    /** Used by a relationship. */
    key: boolean
    measure: boolean
  }

  interface Card {
    table: TableDto
    x: number
    y: number
    w: number
    h: number
    rows: Row[]
    collapsed: boolean
  }

  let layoutName = $state<string | null>(null)
  let collapsed = $state<Record<number, boolean>>({})
  let pan = $state({ x: 0, y: 0 })
  let viewport = $state<HTMLDivElement | null>(null)
  let tabStrip = $state<HTMLElement | null>(null)
  let vw = $state(0)
  let vh = $state(0)
  let menu = $state<{ items: MenuItem[]; x: number; y: number; label: string } | null>(null)
  let renaming = $state<string | null>(null)
  let renameDraft = $state('')
  let renameError = $state<string | null>(null)
  let busy = $state(false)
  /** Cards being dragged or saved: their position until the layouts show it. */
  let moved = $state<Record<string, { x: number; y: number }>>({})
  /** The column being dragged onto another one: the line from it to the pointer. */
  let link = $state<{ x1: number; y1: number; x2: number; y2: number } | null>(null)
  let dropTarget = $state<string | null>(null)

  const layouts = $derived(diagram?.layouts ?? [])
  const layout = $derived(currentLayout(diagram, layoutName))
  const tabs = $derived(layoutTabs(diagram))
  const defaultName = $derived(diagram?.defaultLayout ?? 'All tables')
  const activeName = $derived(layout?.name ?? defaultName)
  const showsAll = $derived(!layout || layout.isDefault)
  const editable = $derived(canEdit && (diagram?.editable ?? false))
  const tables = $derived(tree?.tables ?? [])
  const relationships = $derived(tree?.relationships ?? [])
  const scale = $derived(zoom / 100)
  const oneSide = $derived(oneSideColumns(tables, relationships))
  const editTitle = $derived(
    !canEdit ? 'This document cannot be edited: it has no local model.' : diagram?.error ? `The layout file could not be read: ${diagram.error}` : '',
  )

  /** Columns used by a relationship, per table (lower-cased). */
  const keys = $derived.by(() => {
    const k = new Map<string, Set<string>>()
    for (const r of relationships) {
      for (const [t, c] of [[r.fromTable, r.fromColumn], [r.toTable, r.toColumn]]) {
        const set = k.get(t.toLowerCase()) ?? new Set<string>()
        set.add(c.toLowerCase())
        k.set(t.toLowerCase(), set)
      }
    }
    return k
  })

  function rowsOf(t: TableDto): Row[] {
    const k = keys.get(t.name.toLowerCase())
    const cols = t.columns
      .filter((c) => c.kind !== 'rowNumber')
      .map((c) => ({
        id: c.id,
        name: c.name,
        icon: (c.kind === 'calculated' ? 'calcColumn' : c.dataType === 'dateTime' ? 'date' : ['int64', 'double', 'decimal'].includes(c.dataType) ? 'numeric' : null) as IconName | null,
        hidden: c.hidden,
        key: k?.has(c.name.toLowerCase()) ?? false,
        measure: false,
      }))
    const measures = t.measures.map((m) => ({ id: m.id, name: m.name, icon: 'measure' as IconName, hidden: m.hidden, key: false, measure: true }))
    const byName = (a: { name: string }, b: { name: string }) => a.name.localeCompare(b.name, undefined, { sensitivity: 'base', numeric: true })
    return [...cols.sort(byName), ...measures.sort(byName)]
  }

  const rowsByTable = $derived(new Map(tables.map((t) => [t.id, rowsOf(t)])))
  const boxes = $derived(layoutCards(tables.map((t) => ({ name: t.name, rows: rowsByTable.get(t.id)?.length ?? 0 })), relationships, layout))

  const cards = $derived.by((): Card[] => {
    const byTable = new Map(tables.map((t) => [t.name, t]))
    return boxes.flatMap((b) => {
      const t = byTable.get(b.name)
      if (!t) return []
      const isCollapsed = collapsed[t.id] ?? b.collapsed
      const p = moved[b.name] ?? b
      return [{ table: t, x: p.x, y: p.y, w: b.w, h: isCollapsed ? HEADER_H + FOOTER_H : b.h, rows: rowsByTable.get(t.id) ?? [], collapsed: isCollapsed }]
    })
  })
  const missing = $derived(showsAll ? [] : tables.filter((t) => !cards.some((c) => c.table.id === t.id)))

  const byName = $derived(new Map(cards.map((c) => [c.table.name.toLowerCase(), c])))
  const extent = $derived({
    w: Math.max(400, ...cards.map((c) => c.x + c.w + 60)),
    h: Math.max(300, ...cards.map((c) => c.y + c.h + 60)),
  })

  /** y of a column's row in a card (its header when collapsed or scrolled out of the visible rows). */
  function anchorY(card: Card, column: string): number {
    if (card.collapsed) return card.y + HEADER_H / 2
    const i = card.rows.findIndex((r) => !r.measure && r.name.toLowerCase() === column.toLowerCase())
    if (i < 0 || i >= MAX_ROWS) return card.y + HEADER_H / 2
    return card.y + HEADER_H + i * ROW_H + ROW_H / 2
  }

  interface Line {
    r: RelationshipDto
    path: string
    from: { x: number; y: number }
    to: { x: number; y: number }
    mid: { x: number; y: number }
    fromLeft: boolean
    toLeft: boolean
  }

  const lines = $derived.by((): Line[] => {
    const out: Line[] = []
    for (const r of relationships) {
      const a = byName.get(r.fromTable.toLowerCase())
      const b = byName.get(r.toTable.toLowerCase())
      if (!a || !b) continue
      const ay = anchorY(a, r.fromColumn)
      const by = anchorY(b, r.toColumn)
      let ax: number, bx: number, fromLeft: boolean, toLeft: boolean
      if (a.x + a.w < b.x) {
        ;[ax, bx, fromLeft, toLeft] = [a.x + a.w, b.x, false, true]
      } else if (b.x + b.w < a.x) {
        ;[ax, bx, fromLeft, toLeft] = [a.x, b.x + b.w, true, false]
      } else {
        ;[ax, bx, fromLeft, toLeft] = [a.x + a.w, b.x + b.w, false, false]
      }
      const midX = fromLeft === toLeft ? Math.max(ax, bx) + 40 : (ax + bx) / 2
      out.push({
        r,
        path: `M ${ax} ${ay} H ${midX} V ${by} H ${bx}`,
        from: { x: ax, y: ay },
        to: { x: bx, y: by },
        mid: { x: midX, y: (ay + by) / 2 },
        fromLeft,
        toLeft,
      })
    }
    return out
  })

  function ends(r: RelationshipDto) {
    const c = CARDINALITY[r.cardinality].short.split(':')
    return { from: c[0] ?? '?', to: c[1] ?? '?' }
  }

  function lineTitle(r: RelationshipDto): string {
    const dir = r.crossFilter === 'both' ? `${r.fromTable} and ${r.toTable} filter each other` : `${r.toTable} filters ${r.fromTable}`
    return `${daxColumnRef(r.fromTable, r.fromColumn)} ${CARDINALITY[r.cardinality].short} ${daxColumnRef(r.toTable, r.toColumn)}\n${CARDINALITY[r.cardinality].long} · ${CROSS_FILTER[r.crossFilter]} (${dir})${r.active ? '' : '\nInactive'}`
  }

  /** The point of the diagram (100% zoom) under a pointer. */
  function worldPoint(event: PointerEvent): { x: number; y: number } {
    const rect = viewport?.getBoundingClientRect()
    return { x: (event.clientX - (rect?.left ?? 0) - pan.x) / scale, y: (event.clientY - (rect?.top ?? 0) - pan.y) / scale }
  }

  async function update(operations: DiagramOperation[], label: string): Promise<ModelDiagramOut | null> {
    busy = true
    try {
      return await onupdate(operations, label)
    } finally {
      busy = false
    }
  }

  // Panning: drag the background.
  let drag = $state<{ x: number; y: number; px: number; py: number } | null>(null)
  function pointerdown(event: PointerEvent) {
    if ((event.target as Element).closest('.card, .rel-hit, .layout-tools') || event.button !== 0) return
    drag = { x: event.clientX, y: event.clientY, px: pan.x, py: pan.y }
    ;(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId)
  }
  function pointermove(event: PointerEvent) {
    if (!drag) return
    pan = { x: drag.px + event.clientX - drag.x, y: drag.py + event.clientY - drag.y }
  }
  function pointerup() {
    drag = null
  }

  // Moving a card: drag its header (a click without moving selects the table).
  const DRAG_THRESHOLD = 4
  let cardDrag: { table: string; startX: number; startY: number; x: number; y: number; moved: boolean } | null = null
  let suppressClick = false

  function cardPointerdown(event: PointerEvent, c: Card) {
    suppressClick = false
    if (event.button !== 0 || !editable) return
    cardDrag = { table: c.table.name, startX: event.clientX, startY: event.clientY, x: c.x, y: c.y, moved: false }
    ;(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId)
  }

  function cardPointermove(event: PointerEvent) {
    const d = cardDrag
    if (!d) return
    if (!d.moved && Math.hypot(event.clientX - d.startX, event.clientY - d.startY) < DRAG_THRESHOLD) return
    d.moved = true
    const x = Math.max(0, d.x + (event.clientX - d.startX) / scale)
    const y = Math.max(0, d.y + (event.clientY - d.startY) / scale)
    moved = { ...moved, [d.table]: { x, y } }
  }

  async function cardPointerup() {
    const d = cardDrag
    cardDrag = null
    if (!d?.moved) return
    suppressClick = true
    const at = moved[d.table]
    if (at) await update([moveOperation(layout, boxes, d.table, at.x, at.y)], `Move table '${d.table}'`)
    const rest = { ...moved }
    delete rest[d.table]
    moved = rest
  }

  function cardClick(c: Card) {
    if (suppressClick) {
      suppressClick = false
      return
    }
    onselect(c.table.id)
  }

  // Creating a relationship: drag a column onto a column of another table.
  let linkDrag: { from: { table: string; column: string }; startX: number; startY: number; ax: number; ay: number; moved: boolean } | null = null

  const columnKey = (table: string, column: string) => `${table.toLowerCase()}|${column.toLowerCase()}`

  function columnAt(x: number, y: number): { table: string; column: string } | null {
    const el = document.elementFromPoint(x, y)?.closest<HTMLElement>('[data-column]')
    const table = el?.dataset.table
    const column = el?.dataset.column
    return table && column ? { table, column } : null
  }

  function rowPointerdown(event: PointerEvent, c: Card, row: Row) {
    suppressClick = false
    if (event.button !== 0 || !canEdit || row.measure) return
    event.stopPropagation()
    linkDrag = { from: { table: c.table.name, column: row.name }, startX: event.clientX, startY: event.clientY, ax: c.x + c.w, ay: anchorY(c, row.name), moved: false }
    ;(event.currentTarget as HTMLElement).setPointerCapture(event.pointerId)
  }

  function rowPointermove(event: PointerEvent) {
    const d = linkDrag
    if (!d) return
    if (!d.moved && Math.hypot(event.clientX - d.startX, event.clientY - d.startY) < DRAG_THRESHOLD) return
    d.moved = true
    const p = worldPoint(event)
    link = { x1: d.ax, y1: d.ay, x2: p.x, y2: p.y }
    const over = columnAt(event.clientX, event.clientY)
    dropTarget = over && over.table.toLowerCase() !== d.from.table.toLowerCase() ? columnKey(over.table, over.column) : null
  }

  function rowPointerup(event: PointerEvent) {
    const d = linkDrag
    linkDrag = null
    link = null
    dropTarget = null
    if (!d?.moved) return
    suppressClick = true
    const to = columnAt(event.clientX, event.clientY)
    if (!to) return
    const isKey = (e: { table: string; column: string }) => oneSide.has(columnKey(e.table, e.column))
    const draft = columnDraft({ ...d.from, isKey: isKey(d.from) }, { ...to, isKey: isKey(to) })
    if (draft) onrelate(draft)
  }

  function rowClick(id: number) {
    if (suppressClick) {
      suppressClick = false
      return
    }
    onselect(id)
  }

  // Layout tabs: select, + (new layout), rename (double-click, F2, context menu), delete.
  async function newLayout(tables: string[] = [], related = false) {
    const operation: DiagramOperation = { type: 'createLayout', tables: tables.map((table, i) => (i === 0 ? { table, x: 40, y: 40 } : { table })), related }
    const out = await update([operation], 'New layout')
    if (out?.selectedLayout) layoutName = out.selectedLayout
  }

  function isDefaultTab(name: string): boolean {
    return name.toLowerCase() === defaultName.toLowerCase()
  }

  function startRename(name: string) {
    if (!editable || isDefaultTab(name)) return
    renaming = name
    renameDraft = name
    renameError = null
  }

  async function focusTab(name: string) {
    await tick()
    tabStrip?.querySelector<HTMLElement>(`[data-layout="${CSS.escape(name)}"]`)?.focus()
  }

  async function commitRename(name: string, keep: boolean) {
    if (renaming !== name) return
    const next = renameDraft.trim()
    if (next === name) {
      renaming = null
      return
    }
    const problem = layoutNameProblem(next, layouts, name)
    if (problem) {
      // Enter keeps the field open with the message; leaving it cancels.
      if (keep) renameError = problem
      else renaming = null
      return
    }
    renaming = null
    renameError = null
    const out = await update([{ type: 'renameLayout', layout: name, newName: next }], `Rename layout '${name}'`)
    if (out && activeName.toLowerCase() === name.toLowerCase()) layoutName = next
    if (keep) void focusTab(next)
  }

  async function deleteLayout(name: string) {
    const out = await update([{ type: 'deleteLayout', layout: name }], `Delete layout '${name}'`)
    if (out && (layoutName ?? '').toLowerCase() === name.toLowerCase()) layoutName = null
  }

  function tabMenu(event: MouseEvent, name: string) {
    event.preventDefault()
    const fixed = isDefaultTab(name)
    const why = editTitle || (fixed ? `'${name}' shows every table: it cannot be renamed or deleted` : '')
    menu = {
      label: `Layout ${name}`,
      x: event.clientX,
      y: event.clientY,
      items: [
        { label: 'Rename', enabled: editable && !fixed, title: why, onclick: () => startRename(name) },
        { label: 'Delete', icon: 'close', enabled: editable && !fixed, title: why, onclick: () => void deleteLayout(name) },
        { separator: true, label: '' },
        { label: 'New layout', icon: 'add', enabled: editable, title: editTitle, onclick: () => void newLayout() },
      ],
    }
  }

  function cardMenu(event: MouseEvent, c: Card) {
    event.preventDefault()
    const name = c.table.name
    const toggle: MenuItem = { label: c.collapsed ? 'Expand' : 'Collapse', icon: c.collapsed ? 'chevronDown' : 'chevronUp', onclick: () => (collapsed[c.table.id] = !c.collapsed) }
    const l = layout
    const items: MenuItem[] =
      l && !showsAll
        ? [
            { label: 'Add related tables', enabled: editable, title: editTitle, onclick: () => void update([addRelatedOperation(l, name)], `Add related tables of '${name}'`) },
            { label: 'Remove from layout', icon: 'close', enabled: editable, title: editTitle, onclick: () => void update([{ type: 'removeTables', layout: l.name, tables: [name] }], `Remove '${name}' from layout '${l.name}'`) },
            { separator: true, label: '' },
            toggle,
          ]
        : [{ label: 'New layout with related tables', icon: 'add', enabled: editable, title: editTitle, onclick: () => void newLayout([name], true) }, { separator: true, label: '' }, toggle]
    const remove = deleteItems?.(c.table.id) ?? []
    if (remove.length > 0) items.push({ separator: true, label: '' }, ...remove)
    menu = { label: `Table ${name}`, x: event.clientX, y: event.clientY, items }
  }

  function addTable(event: Event) {
    const select = event.currentTarget as HTMLSelectElement
    const name = select.value
    select.value = ''
    const l = layout
    if (name && l) void update([addTablesOperation(l, [name])], `Add '${name}' to layout '${l.name}'`)
  }

  $effect(() => {
    const el = viewport
    if (!el) return
    const wheel = (event: WheelEvent) => {
      event.preventDefault()
      if (event.ctrlKey || event.metaKey) {
        const factor = event.deltaY < 0 ? 1.1 : 1 / 1.1
        onzoom(Math.max(10, Math.min(400, zoom * factor)))
      } else {
        pan = { x: pan.x - event.deltaX, y: pan.y - event.deltaY }
      }
    }
    el.addEventListener('wheel', wheel, { passive: false })
    return () => el.removeEventListener('wheel', wheel)
  })

  function fit() {
    if (vw <= 0 || vh <= 0 || cards.length === 0) return
    const minX = Math.min(...cards.map((c) => c.x)) - 20
    const minY = Math.min(...cards.map((c) => c.y)) - 20
    const w = extent.w - minX
    const h = extent.h - minY
    const s = Math.max(0.1, Math.min(1.5, vw / w, vh / h))
    onzoom(Math.round(s * 100))
    pan = { x: (vw - w * s) / 2 - minX * s, y: (vh - h * s) / 2 - minY * s }
  }

  // Fit on first show, on layout change and on request.
  let fittedFor = ''
  $effect(() => {
    const key = `${activeName}|${fitToken}|${tables.length}`
    if (vw > 0 && key !== fittedFor) {
      untrack(() => {
        fittedFor = key
        if (layout && fitToken === 0 && cards.length > 0) {
          onzoom(Math.round(layout.zoom))
          pan = { x: 0, y: 0 }
        } else fit()
      })
    }
  })
</script>

<div class="model-view">
  {#if !tree || tree.status.availability !== 'local'}
    <p class="empty-hint">{tree?.status.availability === 'remote' ? 'Remote model — not available offline.' : 'No semantic model loaded.'}</p>
  {:else}
    <div
      class="viewport"
      class:panning={drag !== null}
      bind:this={viewport}
      bind:clientWidth={vw}
      bind:clientHeight={vh}
      onpointerdown={pointerdown}
      onpointermove={pointermove}
      onpointerup={pointerup}
      role="application"
      aria-label="Model diagram"
      aria-busy={busy}
    >
      <div class="world" style:transform={`translate(${pan.x}px, ${pan.y}px) scale(${scale})`} style:width={`${extent.w}px`} style:height={`${extent.h}px`}>
        <svg class="lines" width={extent.w} height={extent.h} aria-hidden="false">
          {#each lines as l (l.r.id)}
            {@const e = ends(l.r)}
            {@const sel = selected === l.r.id}
            <g class="rel" class:inactive={!l.r.active} class:selected={sel}>
              <path class="rel-line" d={l.path} />
              <path
                class="rel-hit"
                d={l.path}
                role="button"
                tabindex="0"
                aria-label={lineTitle(l.r)}
                onclick={() => onselect(l.r.id)}
                onkeydown={(ev) => (ev.key === 'Enter' || ev.key === ' ') && onselect(l.r.id)}
              >
                <title>{lineTitle(l.r)}</title>
              </path>
              <text class="end" x={l.from.x + (l.fromLeft ? -12 : 8)} y={l.from.y - 5}>{e.from}</text>
              <text class="end" x={l.to.x + (l.toLeft ? -12 : 8)} y={l.to.y - 5}>{e.to}</text>
              <g transform={`translate(${l.mid.x} ${l.mid.y})`} class="arrows">
                <rect x="-9" y="-12" width="18" height="24" rx="3" />
                {#if l.r.crossFilter === 'both'}
                  <path d="M -4 -3 L 0 -8 L 4 -3 M -4 3 L 0 8 L 4 3" />
                {:else}
                  <path d={l.from.y > l.to.y ? 'M -4 -1 L 0 4 L 4 -1' : 'M -4 1 L 0 -4 L 4 1'} transform={l.from.y > l.to.y ? 'translate(0 2)' : 'translate(0 -2)'} />
                {/if}
              </g>
            </g>
          {/each}
        </svg>
        {#each cards as c (c.table.id)}
          <div
            class="card"
            class:selected={selected === c.table.id}
            class:hidden-table={c.table.hidden}
            class:moving={moved[c.table.name] !== undefined}
            data-table={c.table.name}
            style:left={`${c.x}px`}
            style:top={`${c.y}px`}
            style:width={`${c.w}px`}
            style:height={`${c.h}px`}
          >
            <button
              class="card-header"
              class:draggable={editable}
              onclick={() => cardClick(c)}
              onpointerdown={(e) => cardPointerdown(e, c)}
              onpointermove={cardPointermove}
              onpointerup={() => void cardPointerup()}
              onpointercancel={() => void cardPointerup()}
              oncontextmenu={(e) => cardMenu(e, c)}
              title={`${nameTooltip(c.table.name, null, c.table.description)}${editable ? '\nDrag to move · right-click for layout options' : ''}`}
            >
              <Icon name={c.table.kind === 'calculatedTable' ? 'calcTable' : c.table.kind === 'remote' ? 'remote' : 'table'} size={16} />
              <span class="name">{c.table.name}</span>
              {#if c.table.hidden}<Icon name="hidden" size={14} title="Hidden" />{:else}<Icon name="eye" size={14} />{/if}
            </button>
            {#if !c.collapsed}
              <ul class="fields">
                {#each c.rows as row (row.id)}
                  <li>
                    <button
                      class:selected={selected === row.id}
                      class:hidden-row={row.hidden}
                      class:drop-target={!row.measure && dropTarget === columnKey(c.table.name, row.name)}
                      data-table={row.measure ? undefined : c.table.name}
                      data-column={row.measure ? undefined : row.name}
                      onclick={() => rowClick(row.id)}
                      onpointerdown={(e) => rowPointerdown(e, c, row)}
                      onpointermove={rowPointermove}
                      onpointerup={rowPointerup}
                      onpointercancel={() => ((linkDrag = null), (link = null), (dropTarget = null))}
                      title={row.measure || !canEdit ? row.name : `${row.name}\nDrag onto a column of another table to create a relationship`}
                    >
                      <span class="ficon">{#if row.key}<Icon name="key" size={12} />{:else if row.icon}<Icon name={row.icon} size={14} />{/if}</span>
                      <span class="name">{row.name}</span>
                      {#if row.hidden}<Icon name="hidden" size={12} />{/if}
                    </button>
                  </li>
                {/each}
              </ul>
            {/if}
            <button class="collapse" onclick={() => (collapsed[c.table.id] = !c.collapsed)}>
              {c.collapsed ? 'Expand' : 'Collapse'}
              <Icon name={c.collapsed ? 'chevronDown' : 'chevronUp'} size={10} />
            </button>
          </div>
        {/each}
        {#if link}
          <svg class="link" width={extent.w} height={extent.h} aria-hidden="true">
            <line x1={link.x1} y1={link.y1} x2={link.x2} y2={link.y2} />
          </svg>
        {/if}
      </div>
      {#if !showsAll}
        <div class="layout-tools">
          <select aria-label="Add a table to this layout" disabled={!editable || missing.length === 0} title={editTitle || (missing.length === 0 ? 'Every table is in this layout' : 'Add a table to this layout')} onchange={addTable}>
            <option value="">Add a table…</option>
            {#each missing as t (t.id)}<option value={t.name}>{t.name}</option>{/each}
          </select>
        </div>
        {#if cards.length === 0}
          <p class="layout-hint">This layout is empty. Add tables with “Add a table…”, then right-click one to add its related tables.</p>
        {/if}
      {/if}
    </div>
    <nav class="layout-tabs" aria-label="Layouts">
      <div class="strip" role="tablist" bind:this={tabStrip}>
        {#each tabs as name (name)}
          {@const saved = layouts.find((l) => l.name === name)}
          {#if renaming === name}
            <span class="rename">
              <input
                aria-label={`Rename layout ${name}`}
                aria-invalid={renameError !== null}
                aria-describedby={renameError ? 'layout-rename-error' : undefined}
                bind:value={renameDraft}
                {@attach (el: HTMLInputElement) => {
                  el.focus()
                  el.select()
                }}
                onblur={() => void commitRename(name, false)}
                onkeydown={(e) => {
                  if (e.key === 'Enter') {
                    e.preventDefault()
                    void commitRename(name, true)
                  } else if (e.key === 'Escape') {
                    e.preventDefault()
                    renaming = null
                    void focusTab(name)
                  }
                }}
              />
              {#if renameError}<span id="layout-rename-error" class="rename-error" role="alert">{renameError}</span>{/if}
            </span>
          {:else}
            <button
              role="tab"
              data-layout={name}
              class:active={activeName === name}
              aria-selected={activeName === name}
              onclick={() => (layoutName = name)}
              ondblclick={() => startRename(name)}
              oncontextmenu={(e) => tabMenu(e, name)}
              onkeydown={(e) => {
                if (e.key === 'F2') {
                  e.preventDefault()
                  startRename(name)
                }
              }}
              title={saved ? `${name}: ${saved.nodes.length} table${saved.nodes.length === 1 ? '' : 's'}${editable && !isDefaultTab(name) ? '\nDouble-click or press F2 to rename · right-click for more' : ''}` : 'Every table, arranged automatically until a card is moved'}
            >{name}</button>
          {/if}
        {/each}
      </div>
      <button class="add" disabled={!editable || busy} title={editTitle || 'New layout'} aria-label="New layout" onclick={() => void newLayout()}><Icon name="add" size={16} /></button>
    </nav>
    {#if menu}
      <Menu items={menu.items} x={menu.x} y={menu.y} label={menu.label} onclose={() => (menu = null)} />
    {/if}
  {/if}
</div>

<style>
  .model-view {
    display: flex;
    flex-direction: column;
    height: 100%;
    background: var(--color-canvas);
  }

  .viewport {
    position: relative;
    flex: 1;
    min-height: 0;
    overflow: hidden;
    background-color: #f3f3f3;
    background-image: radial-gradient(#d6d6d6 1px, transparent 1px);
    background-size: 16px 16px;
    cursor: grab;
    touch-action: none;
  }

  .viewport.panning {
    cursor: grabbing;
  }

  .world {
    position: absolute;
    top: 0;
    left: 0;
    transform-origin: 0 0;
  }

  .lines {
    position: absolute;
    top: 0;
    left: 0;
    overflow: visible;
  }

  .rel-line {
    fill: none;
    stroke: #8a8a8a;
    stroke-width: 1.5;
  }

  .rel.inactive .rel-line {
    stroke-dasharray: 6 4;
  }

  .rel.selected .rel-line {
    stroke: var(--color-brand);
    stroke-width: 2.5;
  }

  .rel-hit {
    fill: none;
    stroke: transparent;
    stroke-width: 12;
    cursor: pointer;
    pointer-events: stroke;
  }

  .rel-hit:focus-visible {
    outline: none;
    stroke: rgb(17 120 101 / 0.25);
  }

  .end {
    fill: var(--color-text);
    font-size: 12px;
    font-weight: 700;
  }

  .arrows rect {
    fill: #fff;
    stroke: #8a8a8a;
  }

  .arrows path {
    fill: none;
    stroke: var(--color-text);
    stroke-width: 1.5;
    stroke-linecap: round;
    stroke-linejoin: round;
  }

  .card {
    position: absolute;
    display: flex;
    flex-direction: column;
    border: 1px solid var(--color-border-strong);
    border-radius: 4px;
    background: var(--color-pane);
    box-shadow: 0 1.6px 3.6px rgb(0 0 0 / 0.13), 0 0.3px 0.9px rgb(0 0 0 / 0.11);
    cursor: default;
  }

  .card.selected {
    border-color: var(--color-brand);
    box-shadow: 0 0 0 1px var(--color-brand), 0 2px 6px rgb(0 0 0 / 0.16);
  }

  .hidden-table {
    opacity: 0.75;
  }

  .card-header {
    display: flex;
    flex: none;
    align-items: center;
    gap: 6px;
    height: 34px;
    padding: 0 10px;
    border: none;
    border-bottom: 1px solid var(--color-border);
    border-radius: 4px 4px 0 0;
    background: transparent;
    color: var(--color-text);
    font-weight: 600;
    text-align: left;
    cursor: pointer;
  }

  .card-header :global(svg:last-child) {
    color: var(--color-text-muted);
  }

  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .fields {
    flex: 1;
    min-height: 0;
    margin: 0;
    padding: 0;
    overflow: auto;
    list-style: none;
  }

  .fields button {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
    height: 22px;
    padding: 0 10px;
    border: none;
    background: transparent;
    font-size: 12px;
    text-align: left;
    cursor: pointer;
  }

  .fields button:hover {
    background: var(--color-hover);
  }

  .fields button.selected {
    background: var(--color-selected);
  }

  .hidden-row {
    color: var(--color-text-subtle);
  }

  .ficon {
    display: inline-flex;
    flex: none;
    width: 14px;
    color: var(--color-text-muted);
  }

  .collapse {
    display: flex;
    flex: none;
    align-items: center;
    gap: 3px;
    height: 22px;
    padding: 0 10px;
    border: none;
    border-top: 1px solid var(--color-border);
    background: transparent;
    color: var(--color-brand);
    font-size: 11px;
    cursor: pointer;
  }

  .layout-tabs {
    display: flex;
    flex: none;
    height: var(--pagetabs-height);
    border-top: 1px solid var(--color-border);
    background: var(--color-pagetabs);
  }

  .layout-tabs button {
    position: relative;
    padding: 0 18px;
    border: none;
    border-right: 1px solid var(--color-border);
    background: transparent;
    font-size: 13px;
    cursor: pointer;
  }

  .layout-tabs button.active {
    background: var(--color-pane);
    font-weight: 600;
  }

  .layout-tabs button.active::after {
    content: '';
    position: absolute;
    right: 0;
    bottom: 0;
    left: 0;
    height: 3px;
    background: var(--color-brand);
  }

  .layout-tabs .strip {
    display: flex;
    min-width: 0;
    overflow-x: auto;
    overflow-y: hidden;
    scrollbar-width: none;
  }

  .layout-tabs button:hover:not(:disabled):not(.active) {
    background: var(--color-hover);
  }

  .layout-tabs .add {
    flex: none;
    width: 40px;
    padding: 0;
    color: var(--color-text);
  }

  .layout-tabs .add:disabled {
    color: var(--color-text-disabled);
    cursor: default;
  }

  .rename {
    position: relative;
    display: inline-flex;
    align-items: center;
  }

  .rename input {
    width: 140px;
    margin: 3px 4px;
    padding: 0 8px;
    border: 1px solid var(--color-brand);
    border-radius: 3px;
    background: var(--color-pane);
    color: var(--color-text);
    font-size: 13px;
    outline: none;
  }

  .rename input[aria-invalid='true'] {
    border-color: var(--color-danger);
  }

  .rename-error {
    position: absolute;
    bottom: calc(100% + 4px);
    left: 4px;
    z-index: 3;
    padding: 4px 8px;
    border: 1px solid var(--color-danger);
    border-radius: 3px;
    background: var(--color-pane);
    color: var(--color-danger);
    font-size: 12px;
    white-space: nowrap;
  }

  .card-header.draggable {
    cursor: move;
  }

  .card.moving {
    z-index: 2;
    box-shadow: 0 6px 16px rgb(0 0 0 / 0.2);
  }

  .fields button.drop-target {
    background: var(--color-selected);
    outline: 2px solid var(--color-brand);
    outline-offset: -2px;
  }

  .link {
    position: absolute;
    top: 0;
    left: 0;
    overflow: visible;
    pointer-events: none;
  }

  .link line {
    stroke: var(--color-brand);
    stroke-width: 2;
    stroke-dasharray: 5 3;
  }

  .layout-tools {
    position: absolute;
    top: 8px;
    left: 8px;
  }

  .layout-tools select {
    height: 26px;
    padding: 0 6px;
    border: 1px solid var(--color-border-strong);
    border-radius: 3px;
    background: var(--color-pane);
    color: var(--color-text);
    font-size: 12px;
  }

  .layout-hint {
    position: absolute;
    top: 50%;
    left: 50%;
    max-width: 420px;
    margin: 0;
    transform: translate(-50%, -50%);
    color: var(--color-text-muted);
    text-align: center;
    pointer-events: none;
  }
</style>
