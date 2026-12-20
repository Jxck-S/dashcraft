<script lang="ts">
  import Icon, { type IconName } from '../Icon.svelte'
  import FunctionDialog from '../FunctionDialog.svelte'
  import { ops, type FunctionEditOut, type ModelExplorerOut } from '../../lib/ops'

  // The Data pane's Model tab in the Model view (Power BI Desktop's Model explorer): the semantic
  // model's calculation groups, cultures, expressions, functions, measures, perspectives,
  // relationships, roles and tables (`model.explorer`), each a collapsible section with its count.
  // Selecting an object shows it in the Properties pane; selecting a calculation item also puts its
  // expression in the formula bar (M11.1). The Functions section creates, edits and deletes
  // user-defined functions (M11.9: New function, Edit function, also on double-click). Reloaded
  // when the model changes.
  let {
    docId,
    version,
    selected,
    onselect,
    selectedItem = null,
    onselectitem,
    onfunctionschanged,
  }: {
    docId: string
    /** Bumped when the model changes (edit, undo, redo): the tree is reloaded. */
    version: number
    selected: number | null
    onselect: (id: number) => void
    /** The selected calculation item (items have no object id): its group's table and its name. */
    selectedItem?: { tableId: number; name: string } | null
    /** Selects a calculation item (formula bar and Properties pane); items are read-only without. */
    onselectitem?: (tableId: number, name: string) => void
    /** A function edit applied (one undo step); without it, functions are read-only. */
    onfunctionschanged?: (result: FunctionEditOut, message: string) => void
  } = $props()

  /** The New/Edit function dialog: `null` closed, `''` a new function, else the function's name. */
  let functionDialog = $state<string | null>(null)

  let explorer = $state.raw<ModelExplorerOut | null>(null)
  const functionNames = $derived((explorer?.sections ?? []).find((s) => s.kind === 'functions')?.items.map((i) => i.name) ?? [])
  let error = $state<string | null>(null)
  let search = $state('')
  let open = $state<Record<string, boolean>>({ tables: true })
  let openItems = $state<Record<string, boolean>>({})

  $effect(() => {
    const id = docId
    void version
    let stale = false
    void ops.modelExplorer({ docId: id }, { latest: 'model-explorer' }).then((result) => {
      if (stale) return
      if (result.ok) {
        explorer = result.value
        error = null
      } else if (result.kind !== 'cancelled') error = result.error
    })
    return () => {
      stale = true
    }
  })

  const ICONS: Record<string, IconName> = {
    calculationGroups: 'calcGroup',
    calculationGroup: 'calcGroup',
    calculationItem: 'calcColumn',
    cultures: 'language',
    culture: 'language',
    expressions: 'query',
    expression: 'query',
    parameter: 'parameter',
    functions: 'code',
    function: 'code',
    measures: 'measure',
    measure: 'measure',
    perspectives: 'eye',
    perspective: 'eye',
    relationships: 'relationship',
    relationship: 'relationship',
    roles: 'manageRoles',
    role: 'manageRoles',
    tablePermission: 'filter',
    tables: 'table',
    table: 'table',
    column: 'column',
    hierarchy: 'hierarchy',
  }

  const query = $derived(search.trim().toLowerCase())
  const sections = $derived(
    (explorer?.sections ?? []).map((s) => {
      if (!query) return { ...s, shown: s.items }
      const shown = s.items.flatMap((i) => {
        if (i.name.toLowerCase().includes(query)) return [i]
        const children = (i.children ?? []).filter((c) => c.name.toLowerCase().includes(query))
        return children.length > 0 ? [{ ...i, children }] : []
      })
      return { ...s, shown }
    }),
  )

  function itemKey(section: string, name: string): string {
    return `${section}/${name}`
  }
</script>

<div class="explorer">
  <label class="search">
    <Icon name="search" size={14} />
    <input type="search" placeholder="Search" aria-label="Search the model" bind:value={search} />
  </label>
  {#if error}
    <p class="message error" role="alert">{error}</p>
  {:else if !explorer}
    <p class="message">Loading…</p>
  {:else}
    {@const modelId = explorer.id}
    <button class="model-name" class:selected={selected === modelId} title="Semantic model: show its properties" onclick={() => onselect(modelId)}>
      <Icon name="model" size={16} /><span class="name">{explorer.name || 'Semantic model'}</span>
    </button>
    <ul class="tree" role="tree" aria-label="Model explorer">
      {#each sections as s (s.kind)}
        {@const expanded = query ? s.shown.length > 0 : (open[s.kind] ?? false)}
        {@const editsFunctions = s.kind === 'functions' && onfunctionschanged != null}
        <li role="treeitem" aria-expanded={expanded} aria-selected="false">
          <div class="row">
            <button class="section" onclick={() => (open = { ...open, [s.kind]: !expanded })} disabled={s.items.length === 0}>
              <Icon name={expanded ? 'chevronDown' : 'chevron'} size={10} />
              <Icon name={ICONS[s.kind] ?? 'data'} size={16} />
              <span class="name">{s.label}</span>
              <span class="count">{s.items.length}</span>
            </button>
            {#if editsFunctions}
              <button class="action" onclick={() => (functionDialog = '')} title="New function: a user-defined DAX function" aria-label="New function">
                <Icon name="add" size={14} />
              </button>
            {/if}
          </div>
          {#if expanded}
            <ul role="group">
              {#each s.shown as item, i (`${item.kind}/${item.id ?? item.name}/${i}`)}
                {@const key = itemKey(s.kind, item.name)}
                {@const children = item.children ?? []}
                {@const itemOpen = query ? children.length > 0 : (openItems[key] ?? false)}
                <li role="treeitem" aria-expanded={children.length > 0 ? itemOpen : undefined} aria-selected={item.id != null && selected === item.id}>
                  <div class="row" class:selected={item.id != null && selected === item.id}>
                    {#if children.length > 0}
                      <button class="twisty" onclick={() => (openItems = { ...openItems, [key]: !itemOpen })} aria-label={itemOpen ? `Collapse ${item.name}` : `Expand ${item.name}`}>
                        <Icon name={itemOpen ? 'chevronDown' : 'chevron'} size={10} />
                      </button>
                    {:else}
                      <span class="twisty"></span>
                    {/if}
                    <button
                      class="item"
                      class:hidden-item={item.hidden}
                      disabled={item.id == null}
                      onclick={() => item.id != null && onselect(item.id)}
                      ondblclick={() => editsFunctions && item.kind === 'function' && (functionDialog = item.name)}
                      title={item.detail ? `${item.name}\n${item.detail}` : item.name}
                    >
                      <Icon name={ICONS[item.kind] ?? 'data'} size={14} />
                      <span class="name">{item.name}</span>
                      {#if item.detail}<span class="detail">{item.detail}</span>{/if}
                      {#if item.hidden}<Icon name="hidden" size={12} title="Hidden" />{/if}
                    </button>
                    {#if editsFunctions && item.kind === 'function'}
                      <button class="action" onclick={() => (functionDialog = item.name)} title={`Edit function '${item.name}' (or delete it)`} aria-label={`Edit function ${item.name}`}>
                        <Icon name="more" size={14} />
                      </button>
                    {/if}
                  </div>
                  {#if itemOpen}
                    <ul role="group">
                      {#each children as c, j (`${c.kind}/${c.id ?? c.name}/${j}`)}
                        {@const calcItem = c.kind === 'calculationItem' && item.id != null && onselectitem ? item.id : null}
                        {@const isSelected = c.id != null ? selected === c.id : calcItem != null && selectedItem?.tableId === calcItem && selectedItem.name === c.name}
                        <li role="treeitem" aria-selected={isSelected}>
                          <button
                            class="item child"
                            class:selected={isSelected}
                            class:hidden-item={c.hidden}
                            disabled={c.id == null && calcItem == null}
                            onclick={() => (c.id != null ? onselect(c.id) : calcItem != null && onselectitem?.(calcItem, c.name))}
                            title={calcItem != null ? `${c.name}: edit its expression in the formula bar, its properties in the Properties pane` : c.name}
                          >
                            <Icon name={ICONS[c.kind] ?? 'data'} size={14} />
                            <span class="name">{c.name}</span>
                            {#if c.hidden}<Icon name="hidden" size={12} title="Hidden" />{/if}
                          </button>
                        </li>
                      {/each}
                    </ul>
                  {/if}
                </li>
              {/each}
            </ul>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</div>

{#if functionDialog !== null && onfunctionschanged}
  {@const changed = onfunctionschanged}
  <FunctionDialog {docId} name={functionDialog === '' ? null : functionDialog} names={functionNames} onclose={() => (functionDialog = null)} onchanged={(result, message) => changed(result, message)} />
{/if}

<style>
  .explorer {
    display: flex;
    flex-direction: column;
    min-height: 0;
    font-size: 12px;
  }

  .search {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 6px 8px;
    padding: 0 8px;
    border: 1px solid var(--color-border-strong);
    border-radius: 3px;
    background: var(--color-pane);
    color: var(--color-text-muted);
  }

  .search input {
    flex: 1;
    min-width: 0;
    height: 26px;
    border: none;
    background: transparent;
    color: var(--color-text);
    outline: none;
  }

  .message {
    margin: 8px 12px;
    color: var(--color-text-muted);
  }

  .message.error {
    color: var(--color-danger);
  }

  .model-name {
    width: 100%;
    height: 26px;
    padding: 0 10px;
    font-weight: 600;
  }

  .model-name:hover {
    background: var(--color-hover);
  }

  .model-name.selected {
    background: var(--color-selected);
  }

  .tree,
  .tree ul {
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .tree ul {
    padding-left: 14px;
  }

  button {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 0;
    border: none;
    background: transparent;
    color: var(--color-text);
    font-size: 12px;
    text-align: left;
    cursor: pointer;
  }

  button:disabled {
    cursor: default;
  }

  .section {
    flex: 1;
    width: 100%;
    height: 26px;
    padding: 0 8px;
  }

  .action {
    display: grid;
    flex: none;
    place-items: center;
    width: 24px;
    height: 24px;
    padding: 0;
    color: var(--color-text-muted);
  }

  .action:hover,
  .action:focus-visible {
    background: var(--color-hover);
    color: var(--color-text);
  }

  .section:disabled {
    color: var(--color-text-muted);
  }

  .section:hover:not(:disabled),
  .item:hover:not(:disabled) {
    background: var(--color-hover);
  }

  .row {
    display: flex;
    align-items: center;
  }

  .row.selected,
  .item.child.selected {
    background: var(--color-selected);
  }

  .twisty {
    display: grid;
    flex: none;
    place-items: center;
    width: 16px;
    height: 24px;
    padding: 0;
  }

  .item {
    flex: 1;
    height: 24px;
    padding: 0 6px;
  }

  .item:disabled {
    color: var(--color-text);
  }

  .item.child {
    width: 100%;
    padding-left: 22px;
  }

  .name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .count,
  .detail {
    flex: none;
    max-width: 50%;
    overflow: hidden;
    color: var(--color-text-muted);
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .hidden-item {
    color: var(--color-text-subtle);
  }
</style>
