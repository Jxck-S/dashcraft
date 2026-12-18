<script module lang="ts">
  import type { GridColumn } from '../../lib/backend'

  /** What the Table view shows, for the status bar. */
  export interface TableInfo {
    totalRows: number
    filtered: boolean
    column: GridColumn | null
    distinct: number | null
  }
</script>

<script lang="ts">
  import { untrack } from 'svelte'
  import Icon from '../Icon.svelte'
  import ColumnStatsPanel from './ColumnStatsPanel.svelte'
  import DataGrid, { type GridInfo } from './DataGrid.svelte'
  import PeopleDialog from './PeopleDialog.svelte'
  import * as backend from '../../lib/backend'
  import type { Cell, Sort, TableDto, TableStatus } from '../../lib/backend'
  import { csvFallback, quoteIdent, statusHint, statusMessage } from '../../lib/data'
  import { nameTooltip, type SelectedId } from '../../lib/model'
  import * as modeling from '../../lib/modeling'
  import type { EditOperation } from '../../lib/ops'
  import { headerMenu, sortByChoices, toTsv, unhideAllEdits, withGroupEntry, type HeaderAction, type HeaderMenuContext, type MenuColumn } from '../../lib/tableview'
  import type { MenuItem } from '../../lib/shell'

  // Table view: the selected table's rows in a virtualized grid (paged, sorted and filtered by
  // the backend), column statistics, the column header menu (Desktop's commands: sort, filters,
  // copy, new measure / column, refresh, rename, delete, hide, sort by column; plus the "Parse
  // people field" transform), and the schema. The table is chosen in the Data pane; Refresh
  // table, Load CSV and Rows / Schema are on the Table tools ribbon tab.
  let {
    tables,
    table,
    statuses,
    version,
    refreshing,
    selected,
    mode,
    canEdit,
    canRefresh,
    onselect,
    onloadcsv,
    ondatachanged,
    onerror,
    oninfo,
    onmessage,
    onedit,
    onrename,
    ondelete,
    onnewcolumn,
    onnewmeasure,
    onrefresh,
    parsePeople = $bindable(null),
    groupItem = () => null,
  }: {
    tables: TableDto[]
    table: TableDto | null
    statuses: TableStatus[]
    /** Bumped whenever table data changes. */
    version: number
    refreshing: boolean
    selected: SelectedId
    mode: 'grid' | 'schema'
    /** The document has a local model that can be edited. */
    canEdit: boolean
    canRefresh: boolean
    onselect: (id: number) => void
    onloadcsv: (table: string, reason: string | null) => void
    /** A derived column was added or removed (statuses and grid need reloading). */
    ondatachanged: () => void
    onerror: (message: string) => void
    oninfo: (info: TableInfo) => void
    /** A status bar message (Copy). */
    onmessage: (message: string) => void
    /** Applies `edits` as one undo step; resolves an error message or `null`. */
    onedit: (edits: EditOperation[], label: string) => Promise<string | null>
    /** Renames a column (`model.object.rename`); resolves an error message or `null`. */
    onrename: (columnId: number, name: string, newName: string) => Promise<string | null>
    /** Delete: asks first, listing what refers to the column. */
    ondelete: (columnId: number, name: string) => void
    onnewcolumn: (table: TableDto) => void
    onnewmeasure: (table: TableDto) => void
    onrefresh: (table: string) => void
    /** Set by the parent (Column tools → Parse people field…) to open the dialog. */
    parsePeople?: string | null
    /** The column menu's New group / Edit groups item for a model column (`null`: none). */
    groupItem?: (column: string) => MenuItem | null
  } = $props()

  let sort = $state<Sort | null>(null)
  let filterInput = $state('')
  let appliedFilter = $state('')
  let helpOpen = $state(false)
  let info = $state.raw<GridInfo>({ columns: [], totalRows: 0, filter: '', loading: false, error: null })
  let selectedColumn = $state<string | null>(null)
  let distinct = $state<number | null>(null)
  let menu = $state<{ column: GridColumn; x: number; y: number } | null>(null)
  let menuHeight = $state(0)
  let sortByOpen = $state(false)
  let renaming = $state<{ id: number; name: string; value: string; x: number; y: number; width: number; error: string | null; busy: boolean } | null>(null)
  let peopleColumn = $state<string | null>(null)

  $effect(() => {
    const requested = parsePeople
    if (requested) {
      untrack(() => {
        peopleColumn = requested
        parsePeople = null
      })
    }
  })

  $effect(() => {
    const column = info.columns.find((c) => c.name === selectedColumn) ?? null
    const next: TableInfo = { totalRows: info.totalRows, filtered: info.filter !== '', column, distinct: column ? distinct : null }
    untrack(() => oninfo(next))
  })

  const status = $derived(table ? (statuses.find((s) => s.name === table.name) ?? null) : null)
  const lastStatus = $derived(status?.lastRefresh?.status ?? null)
  const statsColumn = $derived(info.columns.find((c) => c.name === selectedColumn) ?? null)

  const tableName = $derived(table?.name ?? '')

  // A different table starts unsorted and unfiltered.
  $effect(() => {
    void tableName
    untrack(() => {
      sort = null
      filterInput = ''
      appliedFilter = ''
      selectedColumn = null
      distinct = null
      menu = null
      renaming = null
    })
  })

  // Selecting a column anywhere (Data pane, diagnostics) shows its statistics.
  $effect(() => {
    const id = selected
    untrack(() => {
      const column = table?.columns.find((c) => c.id === id)
      if (column) selectedColumn = column.name
    })
  })

  function cycleSort(column: string) {
    if (sort?.column !== column) sort = { column, ascending: true }
    else if (sort.ascending) sort = { column, ascending: false }
    else sort = null
  }

  function selectColumn(c: GridColumn) {
    selectedColumn = c.name
    if (c.id != null) onselect(c.id)
  }

  function applyFilter() {
    appliedFilter = filterInput.trim()
  }

  function clearFilter() {
    filterInput = ''
    appliedFilter = ''
  }

  function filterKey(event: KeyboardEvent) {
    if (event.key === 'Enter') applyFilter()
    else if (event.key === 'Escape') clearFilter()
  }

  function insertColumn(name: string) {
    const ident = quoteIdent(name)
    filterInput = filterInput.trim() ? `${filterInput.trimEnd()} AND ${ident} ` : `${ident} `
  }

  /** The menu's column with the model's visibility (the grid's columns lag an edit until they reload). */
  function menuColumn(c: GridColumn): MenuColumn {
    const model = c.id != null ? table?.columns.find((x) => x.id === c.id) : undefined
    return { name: c.name, id: c.id, kind: c.kind, dataType: c.dataType, hidden: model?.hidden ?? c.hidden }
  }

  const menuContext = $derived.by((): HeaderMenuContext | null => {
    if (!table) return null
    return {
      table,
      sort,
      filter: appliedFilter,
      loaded: status?.loaded ?? info.totalRows > 0,
      canEdit,
      canRefresh,
      refreshing,
      newColumnBlocker: modeling.newColumnBlocker(table, canEdit),
      newMeasureBlocker: modeling.newMeasureBlocker(modeling.newMeasureTable(tables, table), canEdit),
    }
  })

  function openMenu(column: GridColumn, x: number, y: number) {
    sortByOpen = false
    menu = { column, x, y }
  }

  async function edit(edits: EditOperation[], label: string) {
    if (edits.length === 0) return
    const error = await onedit(edits, label)
    if (error) onerror(error)
  }

  function runMenu(action: HeaderAction, c: GridColumn) {
    const t = table
    if (!t) return
    switch (action) {
      case 'sortAsc':
        sort = { column: c.name, ascending: true }
        break
      case 'sortDesc':
        sort = { column: c.name, ascending: false }
        break
      case 'clearSort':
        sort = null
        break
      case 'clearFilter':
      case 'clearAllFilters':
        clearFilter()
        break
      case 'copy':
        void copyRows(c)
        break
      case 'copyTable':
        void copyRows(null)
        break
      case 'newMeasure':
        onnewmeasure(t)
        break
      case 'newColumn':
        onnewcolumn(t)
        break
      case 'refresh':
        onrefresh(t.name)
        break
      case 'rename':
        startRename(c)
        break
      case 'delete':
        if (c.id != null) ondelete(c.id, c.name)
        break
      case 'hide': {
        const hidden = menuColumn(c).hidden
        if (c.id != null) void edit([modeling.columnPatch(c.id, 'isHidden', String(!hidden))], hidden ? `Unhide column '${c.name}'` : `Hide column '${c.name}' in report view`)
        break
      }
      case 'unhideAll':
        void edit(unhideAllEdits(t), `Unhide all columns of '${t.name}'`)
        break
      case 'sortBy':
        // A submenu: the menu stays open.
        sortByOpen = !sortByOpen
        return
      case 'stats':
        selectColumn(c)
        break
      case 'filterOn':
        insertColumn(c.name)
        break
      case 'parsePeople':
        peopleColumn = c.name
        break
      case 'removeDerived':
        void removeDerived(c.name)
        break
      case 'group':
        groupItem(c.name)?.onclick?.()
        break
    }
    menu = null
  }

  function setSortBy(c: GridColumn, value: string) {
    menu = null
    if (c.id != null) void edit([modeling.columnPatch(c.id, 'sortByColumn', value)], `Change the sort by column of column '${c.name}'`)
  }

  // Copy / Copy table: the rows shown (sorted and filtered), at most COPY_LIMIT of them.
  const COPY_LIMIT = 100_000
  const COPY_PAGE = 5_000
  const cellText = (cell: Cell | undefined) => (!cell || cell.isBlank ? '' : cell.text)

  async function copyRows(only: GridColumn | null) {
    if (!table) return
    const name = table.name
    const [order, where] = [sort, appliedFilter || null]
    const rows: string[][] = []
    let headers: string[] = []
    let index = -1
    let total = 0
    for (let offset = 0; offset < COPY_LIMIT; offset += COPY_PAGE) {
      const page = await backend.tablePage(name, offset, Math.min(COPY_PAGE, COPY_LIMIT - offset), order, where)
      if (!page.ok) {
        onerror(page.error)
        return
      }
      const p = page.value
      total = p.totalRows
      if (offset === 0) {
        headers = only ? [only.name] : p.columns.map((x) => x.name)
        index = only ? p.columns.findIndex((x) => x.name === only.name) : -1
        if (only && index < 0) {
          onerror(`Column '${only.name}' is not in the table any more`)
          return
        }
      }
      for (const r of p.rows) rows.push(only ? [cellText(r[index])] : r.map(cellText))
      if (p.rows.length === 0 || offset + p.rows.length >= total) break
    }
    try {
      await navigator.clipboard.writeText(toTsv(headers, rows))
    } catch (e) {
      onerror(`Could not copy to the clipboard: ${e instanceof Error ? e.message : String(e)}`)
      return
    }
    const what = only ? `'${only.name}'` : `'${name}'`
    const n = (x: number) => x.toLocaleString('en-US')
    onmessage(rows.length < total ? `Copied ${what}: the first ${n(rows.length)} of ${n(total)} rows` : `Copied ${what}: ${n(rows.length)} ${rows.length === 1 ? 'row' : 'rows'}`)
  }

  // Rename: an input over the column header (Enter or leaving it commits, Esc cancels).
  function startRename(c: GridColumn) {
    const blocker = menuContext ? headerMenu(menuColumn(c), menuContext).find((e) => !e.separator && e.action === 'rename') : undefined
    if (c.id == null || !blocker || blocker.separator || !blocker.enabled) {
      if (blocker && !blocker.separator && blocker.title) onerror(blocker.title)
      return
    }
    const header = document.querySelector(`.table-view .th[data-column="${CSS.escape(c.name)}"]`)
    const r = header?.getBoundingClientRect()
    renaming = { id: c.id, name: c.name, value: c.name, x: r?.left ?? 40, y: r?.top ?? 80, width: Math.max(160, r?.width ?? 0), error: null, busy: false }
  }

  async function commitRename() {
    const r = renaming
    if (!r || r.busy) return
    const next = r.value.trim()
    if (next === '' || next === r.name) {
      renaming = null
      return
    }
    renaming = { ...r, busy: true }
    const error = await onrename(r.id, r.name, next)
    if (renaming?.id !== r.id) return
    if (error) renaming = { ...r, value: next, error, busy: false }
    else {
      if (selectedColumn === r.name) selectedColumn = next
      if (sort?.column === r.name) sort = { ...sort, column: next }
      renaming = null
    }
  }

  function renameKey(event: KeyboardEvent) {
    if (event.key === 'Enter') {
      event.preventDefault()
      void commitRename()
    } else if (event.key === 'Escape') {
      event.preventDefault()
      event.stopPropagation()
      renaming = null
    }
  }

  function focusSelect(node: HTMLInputElement) {
    node.focus()
    node.select()
  }

  async function removeDerived(column: string) {
    if (!table) return
    const result = await backend.removeDerivedColumn(table.name, column)
    if (!result.ok) {
      onerror(result.error)
      return
    }
    if (selectedColumn === column) selectedColumn = null
    if (sort?.column === column) sort = null
    ondatachanged()
  }

  function closeMenu(event: MouseEvent | KeyboardEvent) {
    if (!menu) return
    if (event instanceof KeyboardEvent ? event.key === 'Escape' : !(event.target as Element | null)?.closest('.column-menu')) menu = null
  }

  const KIND: Record<string, string> = {
    data: 'Data',
    calculated: 'Calculated (DAX)',
    calculatedTableColumn: 'Calculated table',
    rowNumber: 'Row number',
  }
</script>

<svelte:window onmousedown={closeMenu} onkeydown={closeMenu} />

<div class="table-view">
  {#if !table}
    <p class="empty-hint">{tables.length === 0 ? 'No tables to show.' : 'Select a table in the Data pane.'}</p>
  {:else}
    {#if table.kind === 'remote'}
      <p class="banner warn"><Icon name="remote" size={14} /> <span>Remote table: its data lives in the Power BI service and is not available offline.</span></p>
    {:else if lastStatus && lastStatus.state !== 'ok'}
      <div class="banner" class:error={lastStatus.state === 'error'} class:warn={lastStatus.state === 'skipped'} role="status">
        <Icon name={lastStatus.state === 'error' ? 'error' : 'warning'} size={14} />
        <span class="banner-text">
          <strong>{lastStatus.state === 'error' ? 'Refresh failed' : 'Not refreshed'}:</strong>
          {statusMessage(lastStatus)}
          {#if statusHint(lastStatus)}<span class="hint">{statusHint(lastStatus)}</span>{/if}
          {#if status?.loaded}<span class="hint">Showing the data loaded earlier.</span>{/if}
        </span>
        {#if csvFallback(lastStatus) && table}
          {@const name = table.name}
          <button class="tool" onclick={() => onloadcsv(name, statusMessage(lastStatus))} disabled={refreshing}><Icon name="csv" size={14} /> Load CSV manually…</button>
        {/if}
      </div>
    {:else if status && !status.loaded}
      <p class="banner">
        <Icon name="info" size={14} />
        <span>No data loaded yet. Use <strong>Refresh</strong> to run the table's queries{status.canLoadCsv ? ', or load a CSV' : ''}.</span>
      </p>
    {/if}

    {#if mode === 'grid'}
      <div class="filter-bar" title="DashCraft: filter the rows with a SQL WHERE expression">
        <Icon name="filter" size={14} />
        <input
          class="filter mono"
          class:invalid={info.error != null && appliedFilter !== ''}
          type="text"
          spellcheck="false"
          autocomplete="off"
          placeholder={'SQL filter, e.g. "Region" = \'West\''}
          bind:value={filterInput}
          onkeydown={filterKey}
          aria-label="SQL filter (WHERE expression)"
          aria-describedby="filter-help"
        />
        <button class="tool" onclick={applyFilter} disabled={filterInput.trim() === appliedFilter} title="Apply the filter (Enter)">Apply</button>
        {#if appliedFilter || filterInput}
          <button class="icon-btn" onclick={clearFilter} title="Clear the filter (Esc)" aria-label="Clear the filter"><Icon name="close" size={12} /></button>
        {/if}
        <button class="icon-btn" class:active={helpOpen} onclick={() => (helpOpen = !helpOpen)} title="Filter syntax" aria-label="Filter syntax" aria-expanded={helpOpen}>
          <Icon name="info" size={14} />
        </button>
        <span class="count muted" aria-live="polite">
          {#if info.loading}<span class="spinner" aria-hidden="true"></span>{/if}
          {info.totalRows.toLocaleString()} {appliedFilter ? 'matching rows' : 'rows'}
        </span>
      </div>
      <p id="filter-help" class="help" class:open={helpOpen}>
        {#if helpOpen}
          A SQL <code>WHERE</code> expression over this table's columns. Quote column names in double quotes
          (<code>"Product Name"</code>), text in single quotes (<code>'West'</code>). Examples:
          <code>"Amount" &gt; 100</code> · <code>"Product Name" LIKE 'A%'</code> · <code>"Owner" IS NULL</code> ·
          <code>lower("Status") = 'done' AND "Year" IN (2025, 2026)</code>. Insert a column:
          {#each info.columns as c (c.name)}
            <button class="col-chip" onclick={() => insertColumn(c.name)}>{c.name}</button>
          {/each}
        {/if}
      </p>
      {#if info.error}
        <p class="filter-error" role="alert"><Icon name="error" size={14} /> {info.error}</p>
      {/if}
      <div class="grid-area">
        <div class="grid-wrap">
          <DataGrid
            table={table.name}
            {sort}
            filter={appliedFilter}
            {version}
            {selectedColumn}
            onsort={cycleSort}
            onselectcolumn={selectColumn}
            oncolumnmenu={openMenu}
            onrenamecolumn={startRename}
            oninfo={(i) => (info = i)}
          />
        </div>
        {#if statsColumn}
          <ColumnStatsPanel
            table={table.name}
            column={statsColumn}
            filter={appliedFilter}
            {version}
            onclose={() => (selectedColumn = null)}
            onparsepeople={(c) => (peopleColumn = c)}
            onstats={(st) => (distinct = st?.distinct ?? null)}
          />
        {/if}
      </div>
    {:else}
      <div class="grid-scroll">
        <table class="schema">
          <thead>
            <tr>
              <th scope="col">Column</th>
              <th scope="col">Data type</th>
              <th scope="col">Kind</th>
              <th scope="col">Source column</th>
              <th scope="col">Format</th>
              <th scope="col">Summarize by</th>
              <th scope="col">Hidden</th>
            </tr>
          </thead>
          <tbody>
            {#each table.columns as c (c.id)}
              <tr class:selected={selected === c.id} class:hidden-row={c.hidden}>
                <td>
                  <button class="link" onclick={() => onselect(c.id)} title={nameTooltip(c.name, c.sourceColumn, c.description)}>
                    {c.name}
                  </button>
                </td>
                <td class="mono">{c.dataType}</td>
                <td>{KIND[c.kind] ?? c.kind}</td>
                <td class="mono" class:differs={c.sourceColumn != null && c.sourceColumn !== c.name}>{c.sourceColumn ?? ''}</td>
                <td class="mono">{c.formatString ?? ''}</td>
                <td class="mono">{c.summarizeBy ?? ''}</td>
                <td>{c.hidden ? 'Yes' : ''}</td>
              </tr>
            {/each}
            {#each status?.derivedColumns ?? [] as name (name)}
              <tr class="derived-row">
                <td><strong>{name}</strong></td>
                <td class="mono">string</td>
                <td>Derived (session only)</td>
                <td colspan="4" class="muted">Parse people field</td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    {/if}
  {/if}
</div>

{#if menu && table && menuContext}
  {@const c = menu.column}
  {@const entries = withGroupEntry(headerMenu(menuColumn(c), menuContext), c.kind === 'derived' ? null : groupItem(c.name))}
  <div
    class="column-menu"
    role="menu"
    aria-label={`Column ${c.name}`}
    bind:offsetHeight={menuHeight}
    style:left={`${Math.max(4, Math.min(menu.x, window.innerWidth - 250))}px`}
    style:top={`${Math.max(4, Math.min(menu.y, window.innerHeight - menuHeight - 4))}px`}
  >
    <div class="menu-title" title={c.name}>{c.name}</div>
    {#each entries as e, i (i)}
      {#if e.separator}
        <hr />
      {:else}
        <button
          role="menuitem"
          data-action={e.action}
          disabled={!e.enabled}
          title={e.title}
          aria-haspopup={e.submenu ? 'menu' : undefined}
          aria-expanded={e.submenu ? sortByOpen : undefined}
          onclick={() => runMenu(e.action, c)}
        >
          <Icon name={e.icon} size={14} />
          <span class="item-label">{e.label}</span>
          {#if e.checked}<Icon name="check" size={12} />{/if}
          {#if e.submenu}<Icon name={sortByOpen ? 'chevronUp' : 'chevronDown'} size={10} />{/if}
        </button>
        {#if e.action === 'sortBy' && sortByOpen && c.id != null}
          <div class="submenu" role="menu" aria-label="Sort by column">
            {#each sortByChoices(table, { id: c.id }) as o (o.value)}
              <button role="menuitemradio" aria-checked={o.checked} data-sort-by={o.value} onclick={() => setSortBy(c, o.value)}>
                <span class="check">{#if o.checked}<Icon name="check" size={12} />{/if}</span>
                <span class="item-label">{o.label}</span>
              </button>
            {/each}
          </div>
        {/if}
      {/if}
    {/each}
  </div>
{/if}

{#if renaming}
  {@const r = renaming}
  <div class="rename-box" style:left={`${r.x}px`} style:top={`${r.y}px`} style:width={`${r.width}px`}>
    <input
      class="rename-input"
      type="text"
      spellcheck="false"
      autocomplete="off"
      aria-label={`Rename column ${r.name}`}
      aria-invalid={r.error != null}
      readonly={r.busy}
      value={r.value}
      oninput={(e) => renaming && (renaming = { ...renaming, value: e.currentTarget.value, error: null })}
      onkeydown={renameKey}
      onblur={() => void commitRename()}
      use:focusSelect
    />
    {#if r.error}<p class="rename-error" role="alert">{r.error}</p>{/if}
  </div>
{/if}

{#if peopleColumn && table}
  <PeopleDialog
    table={table.name}
    column={peopleColumn}
    onclose={() => (peopleColumn = null)}
    onadded={(_, column) => {
      peopleColumn = null
      selectedColumn = column
      ondatachanged()
    }}
  />
{/if}

<style>
  .table-view {
    display: flex;
    flex-direction: column;
    height: 100%;
    background: var(--color-pane);
  }

  .tool {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 5px;
    height: 26px;
    padding: 0 9px;
    border: 1px solid var(--color-border-strong);
    border-radius: 2px;
    background: var(--color-pane);
    font-size: 12px;
    cursor: pointer;
  }

  .tool:hover:not(:disabled) {
    background: var(--color-hover);
  }

  .tool:disabled {
    color: var(--color-text-subtle);
    cursor: default;
  }

  .banner {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 0;
    padding: 6px 12px;
    border-bottom: 1px solid var(--color-border);
    background: var(--color-info-bg);
    font-size: 12px;
  }

  .banner.error {
    background: var(--color-danger-bg);
  }

  .banner.warn {
    background: var(--color-warning-bg);
  }

  .banner-text {
    flex: 1;
    min-width: 0;
    overflow-wrap: anywhere;
  }

  .hint {
    display: block;
    color: var(--color-text-muted);
  }

  .filter-bar {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 6px 12px;
    border-bottom: 1px solid var(--color-border);
    color: var(--color-text-muted);
  }

  .filter {
    flex: 1;
    min-width: 0;
    height: 26px;
    padding: 0 8px;
    border: 1px solid var(--color-border-strong);
    border-radius: 2px;
    color: var(--color-text);
    font-size: 12px;
  }

  .filter:focus {
    border-color: var(--color-brand);
    outline: none;
  }

  .filter.invalid {
    border-color: var(--color-danger);
  }

  .icon-btn {
    display: grid;
    flex: none;
    place-items: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border: none;
    border-radius: 2px;
    background: transparent;
    color: var(--color-text-muted);
    cursor: pointer;
  }

  .icon-btn:hover,
  .icon-btn.active {
    background: var(--color-hover);
  }

  .count {
    flex: none;
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-width: 110px;
    justify-content: flex-end;
    font-size: 12px;
  }

  .spinner {
    width: 12px;
    height: 12px;
    border: 2px solid var(--color-border);
    border-top-color: var(--color-brand);
    border-radius: 50%;
    animation: spin 0.8s linear infinite;
  }

  @keyframes spin {
    to {
      transform: rotate(360deg);
    }
  }

  .help {
    display: none;
    margin: 0;
    padding: 6px 12px 8px 32px;
    border-bottom: 1px solid var(--color-border);
    background: var(--color-code-bg);
    font-size: 12px;
    line-height: 1.7;
  }

  .help.open {
    display: block;
  }

  .col-chip {
    margin: 0 2px;
    padding: 0 6px;
    border: 1px solid var(--color-border-strong);
    border-radius: 9px;
    background: var(--color-pane);
    font-size: 11px;
    cursor: pointer;
  }

  .filter-error {
    display: flex;
    align-items: flex-start;
    gap: 6px;
    margin: 0;
    padding: 4px 12px;
    border-bottom: 1px solid var(--color-border);
    background: var(--color-danger-bg);
    color: var(--color-danger);
    font-size: 12px;
    overflow-wrap: anywhere;
  }

  .grid-area {
    display: flex;
    flex: 1;
    min-height: 0;
  }

  .grid-wrap {
    flex: 1;
    min-width: 0;
    min-height: 0;
  }

  .grid-scroll {
    flex: 1;
    min-height: 0;
    overflow: auto;
  }

  .schema {
    border-collapse: collapse;
    font-size: 12px;
    white-space: nowrap;
  }

  .schema th,
  .schema td {
    padding: 4px 10px;
    border-right: 1px solid var(--color-border);
    border-bottom: 1px solid var(--color-border);
    text-align: left;
  }

  .schema th {
    position: sticky;
    top: 0;
    background: var(--color-chrome);
    font-weight: 600;
  }

  .schema tbody tr:hover {
    background: var(--color-hover);
  }

  tr.selected {
    background: var(--color-selected);
  }

  .hidden-row {
    color: var(--color-text-subtle);
  }

  .derived-row {
    background: var(--color-info-bg);
  }

  .mono {
    font-family: var(--font-mono);
  }

  .differs {
    color: var(--color-brand);
  }

  .link {
    padding: 0;
    border: none;
    background: transparent;
    color: inherit;
    font-weight: 600;
    cursor: pointer;
  }

  .link:hover {
    text-decoration: underline;
  }

  .column-menu {
    position: fixed;
    z-index: 170;
    display: flex;
    flex-direction: column;
    min-width: 230px;
    max-height: calc(100vh - 8px);
    overflow-y: auto;
    padding: 4px 0;
    border: 1px solid var(--color-border-strong);
    border-radius: 3px;
    background: var(--color-pane);
    box-shadow: 0 8px 24px rgb(0 0 0 / 0.16);
    font-size: 12px;
  }

  .menu-title {
    padding: 4px 12px 6px;
    overflow: hidden;
    color: var(--color-text-muted);
    font-weight: 600;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .column-menu button {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 5px 12px;
    border: none;
    background: transparent;
    text-align: left;
    cursor: pointer;
  }

  .column-menu button:hover:not(:disabled) {
    background: var(--color-hover);
  }

  .column-menu button:disabled {
    color: var(--color-text-subtle);
    cursor: default;
  }

  .column-menu .item-label {
    flex: 1;
  }

  .submenu {
    display: flex;
    flex-direction: column;
    max-height: 220px;
    margin: 0 0 2px 22px;
    overflow-y: auto;
    border-left: 1px solid var(--color-border);
  }

  .submenu .check {
    display: inline-grid;
    width: 12px;
    place-items: center;
  }

  .rename-box {
    position: fixed;
    z-index: 170;
    display: flex;
    flex-direction: column;
  }

  .rename-input {
    height: 28px;
    padding: 0 6px;
    border: 1px solid var(--color-brand);
    border-radius: 2px;
    background: var(--color-pane);
    color: var(--color-text);
    font-size: 12px;
    font-weight: 600;
  }

  .rename-error {
    margin: 2px 0 0;
    padding: 4px 6px;
    border: 1px solid var(--color-danger);
    border-radius: 2px;
    background: var(--color-danger-bg);
    color: var(--color-danger);
    font-size: 12px;
  }

  .column-menu hr {
    width: 100%;
    margin: 4px 0;
    border: none;
    border-top: 1px solid var(--color-border);
  }

  @media (prefers-reduced-motion: reduce) {
    .spinner {
      animation-duration: 2.4s;
    }
  }
</style>
