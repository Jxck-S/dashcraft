<script lang="ts">
  import { untrack } from 'svelte'
  import Icon from './Icon.svelte'
  import Modal from './Modal.svelte'
  import type { TableDto } from '../lib/bindings'
  import { ops, type PerspectiveEditOut, type PerspectiveOut } from '../lib/ops'
  import { plural } from '../lib/format'
  import { keepRadio, sameSelection } from '../lib/focus'
  import { isMember, memberCount, membersOf, membershipOf, membershipParams, perspectiveNameError, setMember, setTable, tableState, type MemberKind } from '../lib/perspectives'

  // Modeling → Perspectives (M11.6): a DashCraft addition, as Power BI Desktop has no perspective
  // editor (Tabular Editor has one). Perspectives on the left (New, Delete), the selected one's
  // name and description, and the model's tables with a checkbox each (all its objects, also
  // those added later) and, expanded, checkboxes for its columns, measures and hierarchies. Every
  // change applies at once through `model.perspective.*` as one undo step. A perspective only
  // narrows the field list (View as a perspective, personalize visuals): it is not security.
  let {
    docId,
    perspectives,
    tables,
    onclose,
    onchanged,
  }: {
    docId: string
    perspectives: PerspectiveOut[]
    tables: TableDto[]
    onclose: () => void
    /** A perspective edit applied (one undo step): show `message` and reload the views. */
    onchanged: (result: PerspectiveEditOut, message: string) => void
  } = $props()

  const KINDS: readonly { kind: MemberKind; label: string }[] = [
    { kind: 'columns', label: 'Columns' },
    { kind: 'measures', label: 'Measures' },
    { kind: 'hierarchies', label: 'Hierarchies' },
  ]

  const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase()

  let selected = $state<string | null>(untrack(() => perspectives[0]?.name ?? null))
  /** The perspective as the last edit returned it (the `perspectives` prop catches up after the views reload). */
  let latest = $state<PerspectiveOut | null>(null)
  /** The names the dialog knows, the `perspectives` prop plus a just created one. */
  let created = $state<string[]>([])
  let removed = $state<string[]>([])
  let nameText = $state(untrack(() => perspectives[0]?.name ?? ''))
  let descriptionText = $state(untrack(() => perspectives[0]?.description ?? ''))
  let expanded = $state<string[]>([])
  let confirmDelete = $state(false)
  let busy = $state(false)
  let error = $state<string | null>(null)
  let done = $state('')
  let newButton = $state<HTMLButtonElement | null>(null)

  const list = $derived.by(() => {
    const names = perspectives.map((p) => p.name).filter((n) => !removed.some((r) => same(r, n)))
    for (const n of created) if (!names.some((x) => same(x, n)) && !removed.some((r) => same(r, n))) names.push(n)
    return names
  })
  const perspective = $derived.by(() => {
    if (selected === null) return null
    if (latest && same(latest.name, selected)) return latest
    return perspectives.find((p) => same(p.name, selected ?? '')) ?? null
  })
  const membership = $derived(membershipOf(perspective))
  const others = $derived(list.map((name) => ({ name })))
  const nameProblem = $derived(perspective ? perspectiveNameError(nameText, others, perspective.name) : null)

  /** Sets the checkbox's mixed state (some of the table's objects are in the perspective). */
  function mixed(node: HTMLInputElement, on: boolean) {
    node.indeterminate = on
    return {
      update(value: boolean) {
        node.indeterminate = value
      },
    }
  }

  /** A perspective radio changed: while an edit applies, the perspective it started on stays selected. */
  function pick(input: HTMLInputElement, name: string) {
    if (busy) keepRadio(input, perspective?.name ?? selected)
    else select(name)
  }

  function select(name: string | null) {
    selected = name
    latest = null
    confirmDelete = false
    const p = perspectives.find((x) => same(x.name, name ?? ''))
    nameText = p?.name ?? name ?? ''
    descriptionText = p?.description ?? ''
    error = null
  }

  /** Runs one `model.perspective.*` edit; on success the dialog shows the perspective it returns. */
  async function edit(run: () => ReturnType<typeof ops.modelPerspectiveUpdate>, message: (out: PerspectiveEditOut) => string): Promise<PerspectiveEditOut | null> {
    if (busy) return null
    busy = true
    error = null
    done = ''
    const start = selected
    const result = await run()
    busy = false
    if (!result.ok) {
      error = result.error
      return null
    }
    const out = result.value
    // Follows the returned perspective (a new or renamed one) only when the selection is the one the edit started on.
    if (out.perspective && sameSelection(start, selected)) {
      latest = out.perspective
      selected = out.perspective.name
    }
    done = out.changed ? message(out) : 'Nothing changed'
    if (out.changed) onchanged(out, done)
    return out
  }

  async function create() {
    const out = await edit(() => ops.modelPerspectiveCreate({ docId }), (o) => `New perspective '${o.perspective?.name ?? ''}'`)
    if (out?.perspective) {
      const name = out.perspective.name
      created = [...created, name]
      removed = removed.filter((r) => !same(r, name))
      if (sameSelection(selected, name)) {
        nameText = name
        descriptionText = ''
        queueMicrotask(() => document.getElementById('perspective-name')?.focus())
      }
    }
  }

  async function rename() {
    if (!perspective || nameText.trim() === perspective.name) return
    if (nameProblem) {
      error = nameProblem
      return
    }
    const from = perspective.name
    const out = await edit(() => ops.modelPerspectiveUpdate({ docId, perspective: from, name: nameText.trim() }), (o) => `Renamed perspective '${from}' to '${o.perspective?.name ?? ''}'`)
    if (out?.perspective) {
      const to = out.perspective.name
      if (sameSelection(selected, to)) nameText = to
      created = [...created.filter((n) => !same(n, from)), to]
      removed = [...removed.filter((n) => !same(n, to)), from]
    }
  }

  async function describe() {
    if (!perspective || descriptionText.trim() === (perspective.description ?? '')) return
    const name = perspective.name
    await edit(() => ops.modelPerspectiveUpdate({ docId, perspective: name, description: descriptionText.trim() || null }), () => `Edited the description of perspective '${name}'`)
  }

  async function remove() {
    if (!perspective) return
    const name = perspective.name
    const out = await edit(() => ops.modelPerspectiveDelete({ docId, perspective: name }), () => `Deleted perspective '${name}'`)
    if (!out) return
    removed = [...removed, name]
    created = created.filter((n) => !same(n, name))
    select(list.find((n) => !same(n, name)) ?? null)
    queueMicrotask(() => newButton?.focus())
  }

  async function applyMembership(box: HTMLInputElement, wasMixed: boolean, next: ReturnType<typeof membershipOf>, message: string) {
    if (!perspective) return
    const before = !box.checked
    const out = await edit(() => ops.modelPerspectiveUpdate(membershipParams(docId, perspective.name, next)), () => message)
    // A refused change (an edit in flight, an engine error) leaves the box showing the stored membership.
    if (!out) {
      box.checked = before
      box.indeterminate = wasMixed
    }
  }

  function toggleTable(box: HTMLInputElement, table: TableDto, on: boolean, wasMixed: boolean) {
    if (!perspective) return
    const name = perspective.name
    void applyMembership(box, wasMixed, setTable(membership, table.name, on), on ? `Perspective '${name}' shows all of '${table.name}'` : `Perspective '${name}' leaves out '${table.name}'`)
  }

  function toggleMember(box: HTMLInputElement, table: TableDto, kind: MemberKind, member: string, on: boolean) {
    if (!perspective) return
    const name = perspective.name
    const object = `'${table.name}'[${member}]`
    void applyMembership(box, false, setMember(membership, table, kind, member, on), on ? `Perspective '${name}' shows ${object}` : `Perspective '${name}' leaves out ${object}`)
  }

  function toggleExpanded(table: string) {
    expanded = expanded.includes(table) ? expanded.filter((t) => t !== table) : [...expanded, table]
  }

  function enter(event: KeyboardEvent, run: () => void) {
    if (event.key === 'Enter') {
      event.preventDefault()
      run()
    }
  }
</script>

<Modal title="Perspectives" width={820} {onclose}>
  <p class="muted intro">
    A perspective is a named subset of the model's tables, columns, measures and hierarchies, for a simpler field list (View as a perspective shows only its objects in
    the Data pane). It is not security: every query still sees the whole model. Power BI Desktop has no perspective editor; DashCraft adds one. Each change can be undone.
  </p>
  <div class="columns" aria-busy={busy}>
    <section class="pane" aria-labelledby="perspectives-heading">
      <h3 id="perspectives-heading">Perspectives</h3>
      {#if list.length === 0}
        <p class="muted small empty">The model has no perspectives. Create one with New.</p>
      {:else}
        <div class="list" role="radiogroup" aria-labelledby="perspectives-heading">
          {#each list as name (name)}
            {@const p = latest && same(latest.name, name) ? latest : perspectives.find((x) => same(x.name, name))}
            <label class="item" class:selected={perspective?.name === name}>
              <input type="radio" name="perspective" value={name} checked={perspective?.name === name} onchange={(e) => pick(e.currentTarget, name)} />
              <span class="name">{name}</span>
              {#if p}<span class="muted small">{plural(memberCount(p, tables), 'object')}</span>{/if}
            </label>
          {/each}
        </div>
      {/if}
      <div class="actions">
        <button bind:this={newButton} onclick={() => void create()} title="Create a perspective (Perspective)"><Icon name="add" size={14} /> New</button>
        <button onclick={() => (confirmDelete = true)} disabled={!perspective} title={perspective ? `Delete perspective '${perspective.name}'` : 'Select a perspective first'}>Delete</button>
      </div>
      {#if confirmDelete && perspective}
        <div class="confirm" role="group" aria-label="Confirm delete">
          <p class="small">Delete perspective '{perspective.name}'? You can undo it.</p>
          <button class="danger" onclick={() => void remove()}>Delete perspective</button>
          <button onclick={() => (confirmDelete = false)}>Keep it</button>
        </div>
      {/if}
    </section>

    <section class="pane detail" aria-label="Perspective details">
      {#if !perspective}
        <p class="muted small empty">Select or create a perspective.</p>
      {:else}
        <div class="fields">
          <label for="perspective-name">Name</label>
          <input
            id="perspective-name"
            type="text"
            bind:value={nameText}
            onkeydown={(e) => enter(e, () => void rename())}
            onchange={() => void rename()}
            aria-invalid={nameProblem !== null}
            aria-describedby={nameProblem ? 'perspective-name-error' : undefined}
            spellcheck="false"
            autocomplete="off"
          />
          {#if nameProblem}<p id="perspective-name-error" class="error small">{nameProblem}</p>{/if}
          <label for="perspective-description">Description</label>
          <input id="perspective-description" type="text" bind:value={descriptionText} onkeydown={(e) => enter(e, () => void describe())} onchange={() => void describe()} />
        </div>
        <h3 id="perspective-objects-heading">Objects</h3>
        <p class="muted small">Check a table for all its objects, also those added later; expand it to pick columns, measures and hierarchies.</p>
        <ul class="tree" aria-labelledby="perspective-objects-heading">
          {#each tables as t, i (t.id)}
            {@const state = tableState(membership, t.name)}
            {@const open = expanded.includes(t.name)}
            <li>
              <div class="table-row">
                <button
                  class="twisty"
                  aria-expanded={open}
                  aria-controls={open ? `perspective-table-${i}` : undefined}
                  aria-label={`${open ? 'Collapse' : 'Expand'} ${t.name}`}
                  onclick={() => toggleExpanded(t.name)}
                >
                  <Icon name={open ? 'chevronDown' : 'chevron'} size={12} />
                </button>
                <label class="check">
                  <input type="checkbox" checked={state === 'all'} use:mixed={state === 'some'} onchange={(e) => toggleTable(e.currentTarget, t, e.currentTarget.checked, state === 'some')} />
                  <span class="name">{t.name}</span>
                </label>
                <span class="muted small">{state === 'all' ? 'All objects' : state === 'some' ? 'Some objects' : ''}</span>
              </div>
              {#if open}
                <div id={`perspective-table-${i}`} class="members" role="group" aria-label={`Objects of ${t.name}`}>
                  {#each KINDS as k (k.kind)}
                    {@const names = membersOf(t, k.kind)}
                    {#if names.length > 0}
                      <fieldset>
                        <legend class="small">{k.label}</legend>
                        {#each names as member (member)}
                          <label class="check">
                            <input type="checkbox" checked={isMember(membership, t.name, k.kind, member)} onchange={(e) => toggleMember(e.currentTarget, t, k.kind, member, e.currentTarget.checked)} />
                            <span>{member}</span>
                          </label>
                        {/each}
                      </fieldset>
                    {/if}
                  {/each}
                </div>
              {/if}
            </li>
          {/each}
        </ul>
      {/if}
    </section>
  </div>
  {#if error}
    <p class="error" role="alert">{error}</p>
  {/if}
  <p class="status small" role="status">{done}</p>
  {#snippet footer()}
    <span class="spacer"></span>
    <button class="primary" onclick={onclose}>Close</button>
  {/snippet}
</Modal>

<style>
  .intro {
    margin: 0 0 10px;
    font-size: 12px;
  }

  .columns {
    display: grid;
    grid-template-columns: 220px 1fr;
    gap: 12px;
    min-height: 360px;
  }

  .pane {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  h3 {
    margin: 0;
    font-size: 13px;
    font-weight: 600;
  }

  .list {
    flex: 1;
    max-height: 340px;
    padding: 2px 0;
    overflow: auto;
    border: 1px solid var(--color-border);
    border-radius: 2px;
  }

  .item {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 8px;
    font-size: 13px;
    cursor: pointer;
  }

  .item:hover {
    background: var(--color-hover);
  }

  .item.selected {
    background: var(--color-selected);
  }

  .item .name {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .actions {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .confirm {
    padding: 6px 8px;
    border: 1px solid var(--color-border);
    border-radius: 2px;
  }

  .confirm p {
    margin: 0 0 6px;
  }

  .fields {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-bottom: 6px;
  }

  label {
    color: var(--color-text-muted);
    font-size: 12px;
  }

  /* A 24 px row keeps each check box clear of its neighbours (WCAG 2.5.8). */
  label.check {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    min-height: 24px;
    color: var(--color-text);
    font-size: 13px;
    cursor: pointer;
  }

  input[type='text'] {
    padding: 4px 6px;
    border: 1px solid var(--color-border-strong);
    border-bottom-color: var(--color-border-accessible);
    border-radius: 2px;
    background: var(--color-pane);
    color: var(--color-text);
    font: inherit;
    font-size: 13px;
  }

  input:focus-visible,
  button:focus-visible {
    outline: 2px solid var(--color-brand);
  }

  input[aria-invalid='true'] {
    border-color: var(--color-danger);
  }

  .tree {
    max-height: 300px;
    margin: 0;
    padding: 2px 0;
    overflow: auto;
    border: 1px solid var(--color-border);
    border-radius: 2px;
    list-style: none;
  }

  .table-row {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 3px 8px 3px 4px;
  }

  .table-row .name {
    font-weight: 600;
  }

  .twisty {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border: none;
    background: none;
    color: var(--color-text);
  }

  .members {
    display: flex;
    flex-direction: column;
    gap: 4px;
    padding: 0 8px 6px 34px;
  }

  fieldset {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 0;
    padding: 0;
    border: none;
  }

  legend {
    padding: 0;
    color: var(--color-text-muted);
    font-weight: 600;
  }

  .small {
    font-size: 12px;
  }

  .muted {
    color: var(--color-text-muted);
  }

  .empty {
    margin: 4px 0;
  }

  .error {
    margin: 8px 0 0;
    color: var(--color-danger);
  }

  .status {
    min-height: 16px;
    margin: 8px 0 0;
    color: var(--color-text-muted);
  }

  .spacer {
    flex: 1;
  }
</style>
