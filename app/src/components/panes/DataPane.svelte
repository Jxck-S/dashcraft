<script module lang="ts">
  import type { HierarchyDto, LevelDto, TableDto } from '../../lib/bindings'
  import type { TreeField } from '../../lib/model'

  /** What a Data pane context menu is about. */
  export type DataTarget =
    | { kind: 'table'; table: TableDto }
    | { kind: 'field'; table: TableDto; field: TreeField }
    | { kind: 'level'; table: TableDto; hierarchy: HierarchyDto; level: LevelDto }

  /** Key of a field for `used`: lower-cased `table`, NUL, `field`. */
  export function fieldKey(table: string, field: string): string {
    return `${table.toLowerCase()}\u0000${field.toLowerCase()}`
  }
</script>

<script lang="ts">
  import { untrack } from 'svelte'
  import Icon, { type IconName } from '../Icon.svelte'
  import Menu from '../shell/Menu.svelte'
  import type { ModelTreeDto, TableStatus } from '../../lib/backend'
  import { variationTooltip } from '../../lib/autoDate'
  import { compactCount, dataTypeLabel, tableState, tableTooltip } from '../../lib/data'
  import { nameTooltip, rangeIds, toggleId, treeTables, visibleFieldIds, type SelectedId, type TreeNode } from '../../lib/model'
  import type { MenuItem } from '../../lib/shell'
  import { captionOf, captionTooltip, type Translations } from '../../lib/translations'
  import type { TranslationKindOut } from '../../lib/ops'

  // Data pane (Desktop's field list): search, tables with their measures, columns and
  // hierarchies sorted by name in their display folders (`A\B` nests), hierarchies expanding to
  // their levels, Desktop field icons (Σ numeric, calculator measure, fx calculated column,
  // calendar date, globe geography, hierarchy), hidden objects greyed (shown with "View hidden"),
  // the fields of the selected visual checked, table data chips, context menus (refresh, CSV,
  // quick queries, hierarchies), Ctrl/Shift+click multi-selection of fields and inline rename. A date
  // column with an auto date/time variation expands to its Date Hierarchy (Year, Quarter, Month, Day).
  // Viewing as a culture (M11.7), objects show their translated captions (the name in the tooltip)
  // in their translated display folders; renames, menus and field wells keep the names.
  let {
    tree,
    selected,
    onselect,
    multi = [],
    onselectmany,
    renaming = null,
    onrename,
    statuses = [],
    used = null,
    values = null,
    current = null,
    contextItems,
    initialShowHidden = false,
    translations = null,
  }: {
    tree: ModelTreeDto | null
    selected: SelectedId
    onselect: (id: number) => void
    /** The fields of a multi-selection (Ctrl/Shift+click); empty without one. */
    multi?: number[]
    /** Ctrl+click adds or removes a field, Shift+click selects the fields between; without it a click selects one. */
    onselectmany?: (ids: number[]) => void
    /** The hierarchy or level renamed in place. */
    renaming?: number | null
    /** The new name (Enter or leaving the field), or `null` (Esc). */
    onrename?: (name: string | null) => void
    statuses?: TableStatus[]
    /** Fields of the selected visual (Report view): shown with a checked box. `null`: no boxes. */
    used?: Set<string> | null
    /** Measure ID → evaluated value, for tooltips. */
    values?: Map<number, string> | null
    /** Table shown in Table view (highlighted). */
    current?: string | null
    contextItems?: (target: DataTarget) => MenuItem[]
    /** Start with hidden objects shown (Model view), as Desktop does. */
    initialShowHidden?: boolean
    /** The translations of the culture View as shows: captions instead of names. */
    translations?: Translations | null
  } = $props()

  const statusByName = $derived(new Map(statuses.map((s) => [s.name, s])))

  let filter = $state('')
  let showHidden = $state(untrack(() => initialShowHidden))
  let expanded = $state<Record<number, boolean>>({})
  let openFolders = $state<Record<string, boolean>>({})
  let openHierarchies = $state<Record<number, boolean>>({})
  /** Date columns showing their auto date/time hierarchy. */
  let openVariations = $state<Record<number, boolean>>({})
  let menu = $state<{ items: MenuItem[]; x: number; y: number } | null>(null)
  /** Where a Shift+click range starts: the field clicked last. */
  let anchor: number | null = null

  const rows = $derived(tree ? treeTables(tree, filter, showHidden, translations) : [])
  const searching = $derived(filter.trim() !== '')
  const startExpanded = $derived((tree?.tables.length ?? 0) <= 4)
  const hiddenCount = $derived(
    tree
      ? tree.tables.reduce(
          (n, t) => n + (t.hidden ? 1 : 0) + t.columns.filter((c) => c.hidden && c.kind !== 'rowNumber').length + t.measures.filter((m) => m.hidden).length + t.hierarchies.filter((h) => h.hidden).length,
          0,
        )
      : 0,
  )
  const multiSet = $derived(new Set(multi))
  const fieldIds = $derived(new Set(rows.flatMap((r) => r.fields.map((f) => f.item.id))))

  function isOpen(table: TableDto): boolean {
    return searching || (expanded[table.id] ?? startExpanded)
  }

  function toggle(table: TableDto) {
    expanded[table.id] = !isOpen(table)
  }

  function setAll(open: boolean) {
    if (!tree) return
    expanded = Object.fromEntries(tree.tables.map((t) => [t.id, open]))
    if (!open) {
      openFolders = {}
      openHierarchies = {}
      openVariations = {}
    }
  }

  const folderKey = (table: TableDto, path: string) => `${table.id}\u0000${path.toLowerCase()}`

  function isFolderOpen(table: TableDto, path: string): boolean {
    return searching || (openFolders[folderKey(table, path)] ?? false)
  }

  function toggleFolder(table: TableDto, path: string) {
    openFolders[folderKey(table, path)] = !isFolderOpen(table, path)
  }

  /** A hierarchy shows its levels when expanded, or while one of them is selected or renamed. */
  function isHierarchyOpen(h: HierarchyDto): boolean {
    return openHierarchies[h.id] ?? h.levels.some((l) => l.id === selected || l.id === renaming)
  }

  function toggleHierarchy(h: HierarchyDto) {
    openHierarchies[h.id] = !isHierarchyOpen(h)
  }

  function isSelected(id: number): boolean {
    return selected === id || multiSet.has(id)
  }

  /** The fields shown, top to bottom (Shift+click ranges). */
  function visibleOrder(): number[] {
    return rows.flatMap((r) => (isOpen(r.table) ? visibleFieldIds(r.nodes, (path) => isFolderOpen(r.table, path)) : []))
  }

  function clickField(event: MouseEvent, id: number) {
    if (onselectmany && (event.ctrlKey || event.metaKey)) {
      const base = multi.length > 0 ? multi : selected != null && fieldIds.has(selected) ? [selected] : []
      anchor = id
      onselectmany(toggleId(base, id))
      return
    }
    if (onselectmany && event.shiftKey && anchor != null) {
      onselectmany(rangeIds(visibleOrder(), anchor, id))
      return
    }
    anchor = id
    onselect(id)
  }

  /** The rename field takes the focus with its text selected. */
  function focusRename(input: HTMLInputElement) {
    input.focus()
    input.select()
  }

  function renameKeydown(event: KeyboardEvent) {
    if (event.key === 'Enter') {
      event.preventDefault()
      onrename?.((event.currentTarget as HTMLInputElement).value)
    } else if (event.key === 'Escape') {
      event.preventDefault()
      event.stopPropagation()
      onrename?.(null)
    }
  }

  /** The caption the culture View as shows gives an object, else its name. */
  function shown(kind: TranslationKindOut, table: string | null, name: string, hierarchy: string | null = null): string {
    return captionOf(translations, kind, table, name, hierarchy) ?? name
  }

  /** "Name: …" when the object shows a caption. */
  function realName(kind: TranslationKindOut, table: string | null, name: string, hierarchy: string | null = null): string | null {
    return captionTooltip(name, captionOf(translations, kind, table, name, hierarchy))
  }

  const indent = (depth: number) => `${24 + depth * 16}px`
  const branchIndent = (depth: number) => `${2 + depth * 16}px`

  function tableIcon(table: TableDto): IconName {
    if (table.kind === 'calculatedTable') return 'calcTable'
    if (table.kind === 'remote') return 'remote'
    return 'table'
  }

  const GEO = new Set(['address', 'city', 'continent', 'country', 'county', 'latitude', 'longitude', 'place', 'postalcode', 'stateorprovince'])
  const NUMERIC = new Set(['int64', 'double', 'decimal'])

  function fieldIcon(f: TreeField): IconName | null {
    if (f.kind === 'measure') return 'measure'
    if (f.kind === 'hierarchy') return 'hierarchy'
    const c = f.item
    if (c.kind === 'calculated') return 'calcColumn'
    if (c.dataCategory && GEO.has(c.dataCategory.toLowerCase())) return 'geo'
    if (c.dataType === 'dateTime') return 'date'
    if (NUMERIC.has(c.dataType) && c.summarizeBy?.toLowerCase() !== 'none') return 'numeric'
    return null
  }

  function fieldTooltip(table: TableDto, f: TreeField): string {
    const name = realName(f.kind, table.name, f.item.name)
    switch (f.kind) {
      case 'measure': {
        const value = values?.get(f.item.id)
        return nameTooltip(
          f.item.name,
          null,
          name,
          'Measure (DAX)',
          value !== undefined ? `Value: ${value || '(Blank)'}` : null,
          f.item.formatString ? `Format: ${f.item.formatString}` : null,
          f.item.description,
        )
      }
      case 'hierarchy':
        return nameTooltip(f.item.name, null, name, `Hierarchy: ${f.item.levels.map((l) => shown('level', table.name, l.name, f.item.name)).join(' › ')}`, f.item.displayFolder ? `Display folder: ${f.item.displayFolder}` : null, f.item.description)
      case 'column':
        return nameTooltip(
          f.item.name,
          f.item.sourceColumn,
          name,
          `${f.item.kind === 'calculated' ? 'Calculated column (DAX)' : 'Column'} · ${dataTypeLabel(f.item.dataType)}`,
          f.item.description,
        )
    }
  }

  function openMenu(event: MouseEvent, target: DataTarget) {
    if (!contextItems) return
    event.preventDefault()
    const items = contextItems(target)
    if (items.length > 0) menu = { items, x: event.clientX, y: event.clientY }
  }

  function moreMenu(event: MouseEvent) {
    const r = (event.currentTarget as HTMLElement).getBoundingClientRect()
    menu = {
      x: r.left,
      y: r.bottom + 2,
      items: [
        { label: 'View hidden', checked: showHidden, title: `${hiddenCount} hidden object(s)`, onclick: () => (showHidden = !showHidden) },
        { separator: true, label: '' },
        { label: 'Expand all', icon: 'chevronDown', onclick: () => setAll(true) },
        { label: 'Collapse all', icon: 'chevron', onclick: () => setAll(false) },
      ],
    }
  }
</script>

<div class="data-pane">
  <div class="search-row">
    <label class="search">
      <Icon name="search" size={14} />
      <input type="search" placeholder="Search" bind:value={filter} aria-label="Search tables and fields" />
    </label>
    <button class="more" onclick={moreMenu} title="More options (View hidden, expand / collapse)" aria-label="More options"><Icon name="more" size={16} /></button>
  </div>

  <div class="tree-scroll">
    {#if !tree}
      <p class="empty-hint">Open a file to see its tables, columns and measures.</p>
    {:else if tree.status.availability === 'remote'}
      <p class="notice" title={tree.status.description ?? ''}>
        <Icon name="remote" />
        <span><strong>Remote model</strong> — not available offline. The report is bound to a semantic model in the Power BI service.</span>
      </p>
    {:else if tree.status.availability === 'missing'}
      <p class="empty-hint">No semantic model in this file.</p>
    {:else if rows.length === 0}
      <p class="empty-hint">{searching ? `No fields match “${filter}”.` : 'The model has no tables.'}</p>
    {/if}

    {#if tree && rows.length > 0}
      <ul class="tree" role="tree" aria-label={tree.name ?? 'Model'}>
        {#each rows as { table, fields, nodes } (table.id)}
          {@const open = isOpen(table)}
          {@const status = statusByName.get(table.name)}
          <li role="treeitem" aria-expanded={open} aria-selected={selected === table.id}>
            <div
              class="row table-row"
              class:selected={selected === table.id}
              class:current={current === table.name}
              class:hidden-item={table.hidden}
              role="presentation"
              oncontextmenu={(e) => openMenu(e, { kind: 'table', table })}
            >
              <button class="twisty" class:open onclick={() => toggle(table)} aria-label={open ? 'Collapse' : 'Expand'}>
                <Icon name="chevron" size={12} />
              </button>
              <button class="label" title={nameTooltip(table.name, null, realName('table', null, table.name), table.kind === 'calculatedTable' ? 'Calculated table (DAX)' : table.kind === 'remote' ? 'Remote table (not available offline)' : 'Table', table.description)} onclick={() => onselect(table.id)} ondblclick={() => toggle(table)}>
                <Icon name={tableIcon(table)} size={16} />
                <span class="name">{shown('table', null, table.name)}</span>
                {#if table.hidden}<Icon name="hidden" size={12} title="Hidden" />{/if}
              </button>
              {#if status}
                {@const dataState = tableState(status)}
                <span class="status {dataState}" title={tableTooltip(status)}>
                  {#if dataState === 'error'}<Icon name="error" size={11} />{:else if dataState === 'partial' || dataState === 'skipped'}<Icon name="warning" size={11} />{/if}
                  {dataState === 'notLoaded' ? '—' : compactCount(status.rows)}
                </span>
              {/if}
            </div>
            {#if open}
              <ul role="group">
                {@render nodeList(table, nodes, 0)}
                {#if fields.length === 0}
                  <li class="empty-leaf muted">No fields</li>
                {/if}
              </ul>
            {/if}
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</div>

{#snippet nodeList(table: TableDto, list: TreeNode[], depth: number)}
  {#each list as node (node.kind === 'folder' ? `folder:${node.path}` : `field:${node.field.item.id}`)}
    {#if node.kind === 'folder'}
      {@const folderOpen = isFolderOpen(table, node.path)}
      <li role="treeitem" aria-expanded={folderOpen} aria-selected="false">
        <div class="row folder-row" role="presentation" style:padding-left={branchIndent(depth)}>
          <button class="twisty" class:open={folderOpen} onclick={() => toggleFolder(table, node.path)} aria-label={`${folderOpen ? 'Collapse' : 'Expand'} folder ${node.name}`}>
            <Icon name="chevron" size={12} />
          </button>
          <button class="label" title={`Display folder: ${node.path}`} onclick={() => toggleFolder(table, node.path)}>
            <span class="ficon"><Icon name="folder" size={16} /></span>
            <span class="name">{node.name}</span>
          </button>
        </div>
        {#if folderOpen}
          <ul role="group">
            {@render nodeList(table, node.nodes, depth + 1)}
          </ul>
        {/if}
      </li>
    {:else}
      {@render fieldRow(table, node.field, depth)}
    {/if}
  {/each}
{/snippet}

{#snippet renameField(name: string)}
  <input class="rename" value={name} aria-label={`Rename ${name}`} spellcheck="false" use:focusRename onkeydown={renameKeydown} onblur={(e) => onrename?.(e.currentTarget.value)} />
{/snippet}

{#snippet fieldRow(table: TableDto, f: TreeField, depth: number)}
  {@const icon = fieldIcon(f)}
  {@const isUsed = used?.has(fieldKey(table.name, f.item.name)) ?? false}
  {#if f.kind === 'hierarchy'}
    {@const h = f.item}
    {@const levelsOpen = isHierarchyOpen(h)}
    <li role="treeitem" aria-expanded={levelsOpen} aria-selected={isSelected(h.id)}>
      <div class="row" class:selected={isSelected(h.id)} class:hidden-item={h.hidden} role="presentation" style:padding-left={branchIndent(depth)} oncontextmenu={(e) => openMenu(e, { kind: 'field', table, field: f })}>
        <button class="twisty" class:open={levelsOpen} onclick={() => toggleHierarchy(h)} aria-label={`${levelsOpen ? 'Collapse' : 'Expand'} hierarchy ${h.name}`}>
          <Icon name="chevron" size={12} />
        </button>
        {#if renaming === h.id && onrename}
          <span class="label">
            <span class="ficon"><Icon name="hierarchy" size={16} /></span>
            {@render renameField(h.name)}
          </span>
        {:else}
          <button class="label" title={fieldTooltip(table, f)} onclick={(e) => clickField(e, h.id)} ondblclick={() => toggleHierarchy(h)}>
            {#if used}
              <span class="box" class:checked={isUsed} aria-hidden="true">{#if isUsed}<Icon name="check" size={10} />{/if}</span>
            {/if}
            <span class="ficon"><Icon name="hierarchy" size={16} /></span>
            <span class="name">{shown('hierarchy', table.name, h.name)}</span>
            {#if h.hidden}<Icon name="hidden" size={12} title="Hidden" />{/if}
          </button>
        {/if}
      </div>
      {#if levelsOpen}
        <ul role="group">
          {#each h.levels as level (level.id)}
            <li role="treeitem" aria-selected={selected === level.id}>
              {#if renaming === level.id && onrename}
                <div class="row label leaf level" role="presentation" style:padding-left={indent(depth + 1)}>
                  <span class="ficon"></span>
                  {@render renameField(level.name)}
                </div>
              {:else}
                <button
                  class="row label leaf level"
                  class:selected={selected === level.id}
                  class:hidden-item={h.hidden}
                  style:padding-left={indent(depth + 1)}
                  title={nameTooltip(level.name, null, realName('level', table.name, level.name, h.name), `Level of ${shown('hierarchy', table.name, h.name)}`, `Column: ${level.column}`)}
                  onclick={() => onselect(level.id)}
                  oncontextmenu={(e) => openMenu(e, { kind: 'level', table, hierarchy: h, level })}
                >
                  <span class="ficon"></span>
                  <span class="name">{shown('level', table.name, level.name, h.name)}</span>
                </button>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </li>
  {:else if f.kind === 'column' && f.item.variation}
    {@const c = f.item}
    {@const v = f.item.variation}
    {@const columnOpen = openVariations[c.id] ?? false}
    {@const levelsOpen = isHierarchyOpen(v.hierarchy)}
    <li role="treeitem" aria-expanded={columnOpen} aria-selected={isSelected(c.id)}>
      <div class="row" class:selected={isSelected(c.id)} class:hidden-item={c.hidden} role="presentation" style:padding-left={branchIndent(depth)} oncontextmenu={(e) => openMenu(e, { kind: 'field', table, field: f })}>
        <button class="twisty" class:open={columnOpen} onclick={() => (openVariations[c.id] = !columnOpen)} aria-label={`${columnOpen ? 'Collapse' : 'Expand'} date hierarchy of ${c.name}`}>
          <Icon name="chevron" size={12} />
        </button>
        <button class="label" title={fieldTooltip(table, f)} onclick={(e) => clickField(e, c.id)} ondblclick={() => (openVariations[c.id] = !columnOpen)}>
          {#if used}
            <span class="box" class:checked={isUsed} aria-hidden="true">{#if isUsed}<Icon name="check" size={10} />{/if}</span>
          {/if}
          <span class="ficon">{#if icon}<Icon name={icon} size={16} />{/if}</span>
          <span class="name">{shown('column', table.name, c.name)}</span>
          {#if c.hidden}<Icon name="hidden" size={12} title="Hidden" />{/if}
        </button>
      </div>
      {#if columnOpen}
        <ul role="group" class="variation">
          <li role="treeitem" aria-expanded={levelsOpen} aria-selected={selected === v.hierarchy.id}>
            <div class="row" class:selected={selected === v.hierarchy.id} role="presentation" style:padding-left={branchIndent(depth + 1)}>
              <button class="twisty" class:open={levelsOpen} onclick={() => toggleHierarchy(v.hierarchy)} aria-label={`${levelsOpen ? 'Collapse' : 'Expand'} hierarchy ${v.hierarchy.name}`}>
                <Icon name="chevron" size={12} />
              </button>
              <button class="label" title={variationTooltip(c)} onclick={() => onselect(v.hierarchy.id)} ondblclick={() => toggleHierarchy(v.hierarchy)}>
                <span class="ficon"><Icon name="hierarchy" size={16} /></span>
                <span class="name">{v.hierarchy.name}</span>
              </button>
            </div>
            {#if levelsOpen}
              <ul role="group">
                {#each v.hierarchy.levels as level (level.id)}
                  <li role="treeitem" aria-selected={selected === level.id}>
                    <button
                      class="row label leaf level"
                      class:selected={selected === level.id}
                      style:padding-left={indent(depth + 2)}
                      title={nameTooltip(level.name, null, `Level of the ${v.hierarchy.name} of ${c.name} (auto date/time)`)}
                      onclick={() => onselect(level.id)}
                    >
                      <span class="ficon"></span>
                      <span class="name">{level.name}</span>
                    </button>
                  </li>
                {/each}
              </ul>
            {/if}
          </li>
        </ul>
      {/if}
    </li>  {:else}
    <li role="treeitem" aria-selected={isSelected(f.item.id)}>
      <button
        class="row label leaf"
        class:selected={isSelected(f.item.id)}
        class:hidden-item={f.item.hidden}
        style:padding-left={indent(depth)}
        title={fieldTooltip(table, f)}
        onclick={(e) => clickField(e, f.item.id)}
        oncontextmenu={(e) => openMenu(e, { kind: 'field', table, field: f })}
      >
        {#if used}
          <span class="box" class:checked={isUsed} aria-hidden="true">{#if isUsed}<Icon name="check" size={10} />{/if}</span>
        {/if}
        <span class="ficon">{#if icon}<Icon name={icon} size={16} />{/if}</span>
        <span class="name">{shown(f.kind, table.name, f.item.name)}</span>
        {#if f.item.hidden}<Icon name="hidden" size={12} title="Hidden" />{/if}
      </button>
    </li>
  {/if}
{/snippet}

{#if menu}
  <Menu items={menu.items} x={menu.x} y={menu.y} onclose={() => (menu = null)} />
{/if}

<style>
  .data-pane {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 0;
  }

  .search-row {
    display: flex;
    align-items: center;
    gap: 4px;
    padding: 0 8px 6px 12px;
  }

  .search {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 6px;
    height: 28px;
    padding: 0 8px;
    border: 1px solid var(--color-border-strong);
    border-radius: 4px;
    color: var(--color-text-muted);
    background: var(--color-pane);
  }

  .search input {
    flex: 1;
    min-width: 0;
    border: none;
    outline: none;
    background: transparent;
    color: var(--color-text);
  }

  .search:focus-within {
    border-color: var(--color-brand);
  }

  .more {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--color-text-muted);
    cursor: pointer;
  }

  .more:hover {
    background: var(--color-hover);
  }

  .tree-scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 0 0 12px;
  }

  .notice {
    display: flex;
    gap: 8px;
    margin: 12px;
    padding: 8px 10px;
    border: 1px solid var(--color-warning-border);
    border-radius: 4px;
    background: var(--color-warning-bar);
    font-size: 12px;
  }

  .tree,
  .tree ul {
    list-style: none;
    margin: 0;
    padding: 0;
  }

  /* Shift+click selects fields, not text. */
  .tree {
    user-select: none;
  }

  .rename {
    flex: 1;
    min-width: 0;
    height: 22px;
    margin-right: 8px;
    padding: 0 4px;
    border: 1px solid var(--color-brand);
    border-radius: 2px;
    background: var(--color-pane);
    color: var(--color-text);
    font: inherit;
    font-size: 13px;
    user-select: text;
  }

  .row {
    display: flex;
    align-items: center;
    width: 100%;
    min-height: 26px;
    border: none;
    background: transparent;
    text-align: left;
    cursor: default;
  }

  .row:hover {
    background: var(--color-hover);
  }

  .row.selected {
    background: var(--color-selected);
  }

  .row.current {
    box-shadow: inset 3px 0 0 var(--color-brand);
  }

  .twisty {
    display: grid;
    place-items: center;
    width: 22px;
    height: 26px;
    padding: 0;
    border: none;
    background: transparent;
    color: var(--color-text-muted);
    cursor: pointer;
  }

  .twisty :global(svg) {
    transition: transform 120ms ease;
  }

  .twisty.open :global(svg) {
    transform: rotate(90deg);
  }

  .label {
    display: flex;
    align-items: center;
    gap: 6px;
    flex: 1;
    min-width: 0;
    height: 26px;
    padding: 0 8px 0 0;
    border: none;
    background: transparent;
    font-size: 13px;
    text-align: left;
    cursor: pointer;
  }

  .name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .table-row .label {
    font-weight: 600;
  }

  .leaf {
    padding-left: 24px;
  }

  .box {
    display: grid;
    flex: none;
    place-items: center;
    width: 14px;
    height: 14px;
    border: 1px solid var(--color-text-muted);
    border-radius: 2px;
    background: var(--color-pane);
    color: #fff;
  }

  .box.checked {
    border-color: var(--color-brand);
    background: var(--color-brand);
  }

  .ficon {
    display: inline-flex;
    flex: none;
    width: 16px;
    color: var(--color-text-muted);
  }

  .empty-leaf {
    padding: 2px 0 4px 46px;
    font-size: 12px;
    font-style: italic;
  }

  .hidden-item {
    color: var(--color-text-subtle);
  }

  .status {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 2px;
    margin-right: 8px;
    padding: 0 6px;
    border: 1px solid var(--color-border);
    border-radius: 9px;
    background: var(--color-chrome);
    color: var(--color-text-muted);
    font-size: 10px;
    font-variant-numeric: tabular-nums;
    font-weight: 400;
    line-height: 15px;
    cursor: default;
  }

  .status.ok {
    border-color: #9fd4c7;
    background: var(--color-brand-soft);
    color: var(--color-brand);
  }

  .status.error {
    border-color: var(--color-danger);
    background: var(--color-danger-bg);
    color: var(--color-danger);
  }

  .status.partial,
  .status.skipped {
    border-color: var(--color-warning-border);
    background: var(--color-warning-bar);
    color: var(--color-text);
  }
</style>
