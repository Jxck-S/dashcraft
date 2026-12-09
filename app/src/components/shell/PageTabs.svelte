<script lang="ts">
  import { tick } from 'svelte'
  import Icon from '../Icon.svelte'
  import type { PageDto } from '../../lib/bindings'
  import { NOT_AVAILABLE } from '../../lib/shell'

  // Page navigator under the report canvas: layout switch (desktop / mobile), previous / next
  // page, one tab per page in report order (hidden pages greyed with the hidden icon, as in
  // Desktop's editing view) and the disabled "New page" button.
  let {
    pages,
    activeId,
    canEdit = false,
    onselect,
    onaddpage,
    onrenamepage,
    ondeletepage,
  }: {
    pages: PageDto[]
    activeId: number | null
    canEdit?: boolean
    onselect: (id: number) => void
    onaddpage?: () => void
    onrenamepage?: (pageName: string, displayName: string) => void
    ondeletepage?: (pageName: string) => void
  } = $props()

  const index = $derived(pages.findIndex((p) => p.id === activeId))
  let strip = $state<HTMLDivElement | null>(null)
  let renaming = $state<string | null>(null)
  let renameDraft = $state('')

  async function refocusTab(pageName: string) {
    await tick()
    strip?.querySelector<HTMLElement>(`[data-page="${CSS.escape(pageName)}"]`)?.focus()
  }

  function focusOnMount(el: HTMLInputElement) {
    el.focus()
    el.select()
  }

  function startRename(p: PageDto) {
    if (!canEdit) return
    renaming = p.name
    renameDraft = p.displayName
  }

  function commitRename(p: PageDto) {
    // Enter commits, then the input's removal may blur it: commit once.
    if (renaming !== p.name) return
    const next = renameDraft.trim()
    renaming = null
    if (next && next !== p.displayName) onrenamepage?.(p.name, next)
  }

  function go(delta: number) {
    const next = pages[index + delta]
    if (next) onselect(next.id)
  }

  $effect(() => {
    void activeId
    strip?.querySelector<HTMLElement>('.page-tab.active')?.scrollIntoView({ block: 'nearest', inline: 'nearest' })
  })
</script>

<nav class="page-tabs" aria-label="Pages">
  <div class="layouts">
    <button class="icon-btn pressed" title="Desktop layout" aria-pressed="true" aria-label="Desktop layout"><Icon name="desktop" size={16} /></button>
    <button class="icon-btn" disabled title={`Mobile layout — ${NOT_AVAILABLE}`} aria-label="Mobile layout"><Icon name="mobileLayout" size={16} /></button>
  </div>
  <div class="nav">
    <button class="icon-btn" disabled={index <= 0} onclick={() => go(-1)} title="Previous page (Ctrl+Page Up)" aria-label="Previous page"><Icon name="chevronLeft" size={14} /></button>
    <button class="icon-btn" disabled={index < 0 || index >= pages.length - 1} onclick={() => go(1)} title="Next page (Ctrl+Page Down)" aria-label="Next page"><Icon name="chevron" size={14} /></button>
  </div>
  <div class="strip" bind:this={strip} role="tablist">
    {#each pages as p (p.id)}
      {#if renaming === p.name}
        <input
          class="page-rename"
          aria-label={`Rename page ${p.displayName}`}
          bind:value={renameDraft}
          {@attach focusOnMount}
          onblur={() => commitRename(p)}
          onkeydown={(e) => {
            if (e.key === 'Enter') {
              e.preventDefault()
              commitRename(p)
              void refocusTab(p.name)
            } else if (e.key === 'Escape') {
              e.preventDefault()
              renaming = null
              void refocusTab(p.name)
            }
          }}
        />
      {:else}
        <div class="tab-item" class:active={p.id === activeId}>
          <button
            role="tab"
            data-page={p.name}
            class="page-tab"
            class:active={p.id === activeId}
            class:hidden-page={p.hidden}
            aria-selected={p.id === activeId}
            onclick={() => onselect(p.id)}
            ondblclick={() => startRename(p)}
            onkeydown={(e) => {
              if (e.key === 'F2' && canEdit) {
                e.preventDefault()
                startRename(p)
              }
            }}
            aria-keyshortcuts={canEdit ? 'F2' : undefined}
            title={`${p.displayName}${p.hidden ? ' (hidden in reading view)' : ''}\n${Math.round(p.width)} × ${Math.round(p.height)} · ${p.visuals.length} visual${p.visuals.length === 1 ? '' : 's'}${canEdit ? '\nDouble-click or press F2 to rename' : ''}`}
          >
            {#if p.hidden}<Icon name="hidden" size={14} />{/if}
            <span>{p.displayName}</span>
          </button>
          {#if canEdit && p.id === activeId && pages.length > 1}
            <button
              class="close-tab"
              title="Delete page"
              aria-label={`Delete page ${p.displayName}`}
              onclick={() => ondeletepage?.(p.name)}
            >
              <Icon name="close" size={11} />
            </button>
          {/if}
        </div>
      {/if}
    {/each}
    <button
      class="new-page"
      disabled={!canEdit}
      title={canEdit ? 'New page' : `New page — ${NOT_AVAILABLE}`}
      aria-label="New page"
      onclick={() => onaddpage?.()}
    ><Icon name="add" size={16} /></button>
  </div>
</nav>

<style>
  .page-tabs {
    display: flex;
    flex: none;
    align-items: stretch;
    height: var(--pagetabs-height);
    border-top: 1px solid var(--color-border);
    background: var(--color-pagetabs);
  }

  .layouts,
  .nav {
    display: flex;
    align-items: center;
    gap: 2px;
    padding: 0 6px;
    border-right: 1px solid var(--color-border);
  }

  .icon-btn {
    display: grid;
    place-items: center;
    width: 26px;
    height: 26px;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--color-text);
    cursor: pointer;
  }

  .icon-btn:hover:not(:disabled) {
    background: var(--color-hover);
  }

  .icon-btn.pressed {
    box-shadow: inset 0 -2px 0 var(--color-brand);
  }

  .icon-btn:disabled {
    color: var(--color-text-disabled);
    cursor: default;
  }

  .strip {
    display: flex;
    flex: 1;
    min-width: 0;
    overflow-x: auto;
    overflow-y: hidden;
    scrollbar-width: none;
  }

  .tab-item {
    position: relative;
    display: inline-flex;
    flex: none;
    align-items: center;
    border-right: 1px solid var(--color-border);
  }

  .tab-item.active {
    background: var(--color-pane);
  }

  .tab-item.active::after {
    content: '';
    position: absolute;
    right: 0;
    bottom: 0;
    left: 0;
    height: 3px;
    background: var(--color-brand);
  }

  .page-tab {
    display: inline-flex;
    flex: none;
    align-items: center;
    gap: 6px;
    max-width: 240px;
    height: 100%;
    padding: 0 14px;
    border: none;
    background: transparent;
    color: var(--color-text);
    font-size: 13px;
    white-space: nowrap;
    cursor: pointer;
  }

  .page-tab span {
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .page-tab:hover {
    background: var(--color-hover);
  }

  .page-tab.active {
    font-weight: 600;
  }

  .hidden-page {
    color: var(--color-text-muted);
    font-style: italic;
  }

  .close-tab {
    display: inline-grid;
    place-items: center;
    width: 18px;
    height: 18px;
    margin-right: 6px;
    padding: 0;
    border: none;
    border-radius: 3px;
    background: transparent;
    color: var(--color-text-muted);
    cursor: pointer;
  }

  .close-tab:hover {
    background: var(--color-hover);
    color: var(--color-danger);
  }

  .page-rename {
    width: 120px;
    margin: 3px 4px;
    padding: 0 8px;
    border: 1px solid var(--color-brand);
    border-radius: 3px;
    background: var(--color-pane);
    color: var(--color-text);
    font-size: 13px;
    outline: none;
  }

  .new-page {
    display: grid;
    flex: none;
    place-items: center;
    width: 40px;
    border: none;
    background: transparent;
    color: var(--color-text);
    cursor: pointer;
  }

  .new-page:hover:not(:disabled) {
    background: var(--color-hover);
  }

  .new-page:disabled {
    color: var(--color-text-disabled);
    cursor: default;
  }
</style>
