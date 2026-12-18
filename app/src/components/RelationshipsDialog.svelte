<script lang="ts">
  import { untrack } from 'svelte'
  import DependentsList from './DependentsList.svelte'
  import Icon from './Icon.svelte'
  import Modal from './Modal.svelte'
  import type { RelationshipDto, TableDto } from '../lib/bindings'
  import { CARDINALITY, CROSS_FILTER, daxColumnRef } from '../lib/model'
  import {
    CARDINALITY_OPTIONS,
    CROSS_FILTER_OPTIONS,
    createChange,
    deleteChange,
    draftOf,
    draftProblem,
    joinableColumns,
    changeKey,
    newDraft,
    pairKey,
    submitChange,
    relationshipLabel,
    updateChange,
    withSuggestion,
    type RelationshipChange,
    type RelationshipDraft,
    type Validation,
  } from '../lib/modeling'
  import { dependentsHeading } from '../lib/deletion'
  import type { DependentOut, EditOperation, RelationshipEditParam } from '../lib/ops.gen'

  // Modeling / Home → Manage relationships: every relationship with its columns, cardinality,
  // cross-filter direction and state; New, Edit and Delete open a second dialog (as in Desktop)
  // that checks the change with `model.relationship.validate` as the fields change and again on
  // OK, shows its errors and warnings, and applies it as one undo step. A new relationship gets
  // the cardinality and cross-filter direction its columns' data suggests. Autodetect creates the
  // relationships `model.relationship.detect` finds, one undo step. Delete lists what uses the
  // relationship first (USERELATIONSHIP, visuals losing their only filter path; M10.1). The list
  // follows the model (undo included).
  // With `initial` (a column dropped on a column in the Model view) only the Create relationship
  // dialog opens, prefilled; closing it closes the whole dialog.
  let {
    relationships,
    tables,
    selected,
    canEdit,
    onselect,
    validate,
    apply,
    ondetect,
    dependents,
    onclose,
    initial = null,
  }: {
    relationships: RelationshipDto[]
    tables: TableDto[]
    selected: number | null
    /** Edits need a local model; without one the list is read-only. */
    canEdit: boolean
    onselect: (id: number) => void
    /** `model.relationship.validate`; resolves its errors and warnings, or an error message. */
    validate: (check: RelationshipEditParam) => Promise<Validation | string>
    /** Applies one change as one undo step; resolves an error message, or `null`. */
    apply: (edit: EditOperation, label: string) => Promise<string | null>
    /** Autodetect: creates the relationships the data suggests (one undo step); resolves the message to show. */
    ondetect: () => Promise<string>
    /** `model.relationship.delete` dry run: what uses the relationship, or an error message. */
    dependents?: (relationshipId: number) => Promise<DependentOut[] | string>
    onclose: () => void
    /** Opens the Create relationship dialog directly, with these ends and options. */
    initial?: RelationshipDraft | null
  } = $props()

  type Mode = 'create' | 'edit' | 'delete'
  interface Editor {
    mode: Mode
    target: RelationshipDto | null
    draft: RelationshipDraft
    validation: Validation | null
    /** The change whose warnings were shown: applying it again goes ahead. */
    confirmed: string | null
    error: string | null
    busy: boolean
    /** The column pair whose suggested cardinality and direction were preselected. */
    suggestedFor: string | null
    /** Delete: what uses the relationship (`null` while it loads), or why it could not be listed. */
    dependents: DependentOut[] | string | null
  }

  // svelte-ignore state_referenced_locally
  let current = $state<number | null>(relationships.some((r) => r.id === selected) ? selected : null)
  // svelte-ignore state_referenced_locally
  const direct = initial != null && canEdit
  // svelte-ignore state_referenced_locally
  let editor = $state<Editor | null>(
    direct && initial ? { mode: 'create', target: null, draft: { ...initial }, validation: null, confirmed: null, error: null, busy: false, suggestedFor: null, dependents: null } : null,
  )
  let newButton = $state<HTMLButtonElement | null>(null)
  let detecting = $state(false)
  let detected = $state('')
  /** The latest check: answers of older ones are dropped. */
  let checks = 0
  const chosen = $derived(relationships.find((r) => r.id === current) ?? null)
  const tableNames = $derived(tables.map((t) => t.name))

  const TITLES: Record<Mode, string> = { create: 'Create relationship', edit: 'Edit relationship', delete: 'Delete relationship' }
  const ENDS = [
    { side: 'from', legend: 'Many side (from)', table: 'From table', column: 'From column' },
    { side: 'to', legend: 'One side (to)', table: 'To table', column: 'To column' },
  ] as const

  function open(mode: Mode) {
    const target = mode === 'create' ? null : chosen
    if (!canEdit || (mode !== 'create' && !target)) return
    editor = { mode, target, draft: target ? draftOf(target) : newDraft(), validation: null, confirmed: null, error: null, busy: false, suggestedFor: null, dependents: null }
    if (mode === 'delete' && target && dependents) {
      const opened = editor
      void dependents(target.id).then((found) => {
        if (editor === opened) editor.dependents = found
      })
    }
  }

  async function autodetect() {
    if (!canEdit || detecting) return
    detecting = true
    detected = ''
    detected = await ondetect()
    detecting = false
  }

  function change(e: Editor): RelationshipChange | null | string {
    if (e.mode === 'delete') return e.target ? deleteChange(e.target) : 'The relationship no longer exists.'
    if (e.mode === 'edit') return e.target ? updateChange(e.target, e.draft) : 'The relationship no longer exists.'
    return draftProblem(e.draft) ?? createChange(e.draft)
  }

  async function submit() {
    const e = editor
    if (!e || e.busy) return
    const next = change(e)
    if (typeof next === 'string') {
      e.error = next
      return
    }
    if (!next) {
      close(false)
      return
    }
    e.busy = true
    e.error = null
    checks++
    const outcome = await submitChange(next, e.confirmed, validate, apply)
    e.busy = false
    e.validation = outcome.validation
    if (outcome.kind === 'failed') e.error = outcome.error
    else if (outcome.kind === 'confirm') e.confirmed = outcome.confirmed
    else if (outcome.kind === 'applied') close(e.mode === 'delete')
  }

  function close(deleted: boolean) {
    editor = null
    if (direct) {
      onclose()
      return
    }
    if (deleted) {
      current = null
      // The Delete button the dialog came from is disabled now: focus New relationship instead.
      setTimeout(() => {
        const active = document.activeElement
        if (!active || active === document.body || (active as HTMLButtonElement).disabled) newButton?.focus()
      }, 0)
    }
  }

  function setTable(side: 'from' | 'to', table: string) {
    if (!editor) return
    if (side === 'from') editor.draft = { ...editor.draft, fromTable: table, fromColumn: '' }
    else editor.draft = { ...editor.draft, toTable: table, toColumn: '' }
  }

  function setColumn(side: 'from' | 'to', column: string) {
    if (!editor) return
    if (side === 'from') editor.draft = { ...editor.draft, fromColumn: column }
    else editor.draft = { ...editor.draft, toColumn: column }
  }

  /** As in Desktop, a single direction also clears "Apply security filter in both directions". */
  function setCrossFilter(crossFilter: string) {
    if (!editor) return
    const both = crossFilter === 'both'
    editor.draft = { ...editor.draft, crossFilter: both ? 'both' : 'single', securityBoth: both && editor.draft.securityBoth }
  }

  // Checks the change as the fields change, so data problems (duplicate or blank keys on a one
  // side) show before OK; a new pair of columns first takes the cardinality and direction their
  // data suggests.
  $effect(() => {
    const e = editor
    if (!e || e.mode === 'delete') return
    const draft = { ...e.draft }
    const next = e.mode === 'edit' ? (e.target ? updateChange(e.target, draft) : null) : draftProblem(draft) ? null : createChange(draft)
    const seq = ++checks
    if (!next) {
      untrack(() => {
        if (e.validation) e.validation = null
      })
      return
    }
    const timer = setTimeout(async () => {
      const answer = await validate(next.check)
      if (seq !== checks || editor !== e || typeof answer === 'string') return
      const pair = pairKey(e.draft)
      if (e.mode === 'create' && e.suggestedFor !== pair) {
        e.suggestedFor = pair
        if (answer.suggested) {
          const suggested = withSuggestion(e.draft, answer.suggested)
          if (suggested.cardinality !== e.draft.cardinality || suggested.crossFilter !== e.draft.crossFilter) {
            e.draft = suggested
            return
          }
        }
      }
      e.validation = answer
    }, 150)
    return () => clearTimeout(timer)
  })

  const applyLabel = $derived.by(() => {
    const e = editor
    if (!e) return 'OK'
    if (e.mode === 'delete') return 'Delete'
    const next = change(e)
    return next && typeof next !== 'string' && e.confirmed === changeKey(next) ? 'Apply anyway' : 'OK'
  })
</script>

{#if !direct}<Modal title="Manage relationships" width={900} {onclose}>
  {#if relationships.length === 0}
    <p class="muted">The model has no relationships.</p>
  {:else}
    <table>
      <thead>
        <tr><th><span class="sr-only">Selected</span></th><th>Active</th><th>From: table (column)</th><th>To: table (column)</th><th>Cardinality</th><th>Cross-filter direction</th></tr>
      </thead>
      <tbody>
        {#each relationships as r (r.id)}
          <tr class:selected={current === r.id} class:inactive={!r.active} ondblclick={() => ((current = r.id), open('edit'))}>
            <td><input type="radio" name="relationship" value={r.id} checked={current === r.id} onchange={() => (current = r.id)} aria-label={relationshipLabel(r)} /></td>
            <td><span class="box" class:checked={r.active} role="img" aria-label={r.active ? 'Active' : 'Inactive'}>{#if r.active}<Icon name="check" size={10} />{/if}</span></td>
            <td><button class="link" onclick={() => onselect(r.id)} title="Show in the Properties pane"><code>{daxColumnRef(r.fromTable, r.fromColumn)}</code></button></td>
            <td><code>{daxColumnRef(r.toTable, r.toColumn)}</code></td>
            <td>{CARDINALITY[r.cardinality].long} ({CARDINALITY[r.cardinality].short})</td>
            <td>{CROSS_FILTER[r.crossFilter]}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
  <p class="detected" role="status">{detecting ? 'Looking for relationships…' : detected}</p>
  {#snippet footer()}
    <button bind:this={newButton} disabled={!canEdit} title={canEdit ? 'Create a relationship' : 'This document cannot be edited: it has no local model.'} onclick={() => open('create')}>New relationship</button>
    <button disabled={!canEdit || !chosen} title={chosen ? 'Edit the selected relationship' : 'Select a relationship first'} onclick={() => open('edit')}>Edit</button>
    <button disabled={!canEdit || !chosen} title={chosen ? 'Delete the selected relationship' : 'Select a relationship first'} onclick={() => open('delete')}>Delete</button>
    <button disabled={!canEdit || detecting} title={canEdit ? 'Create the relationships the loaded data suggests' : 'This document cannot be edited: it has no local model.'} onclick={() => void autodetect()}>Autodetect</button>
    <span class="spacer"></span>
    <button class="primary" onclick={onclose}>Close</button>
  {/snippet}
</Modal>{/if}

{#if editor}
  {@const e = editor}
  <Modal title={TITLES[e.mode]} width={640} onclose={() => close(false)}>
    <form
      id="relationship-editor"
      aria-busy={e.busy}
      onsubmit={(event) => {
        event.preventDefault()
        void submit()
      }}
    >
      {#if e.mode === 'delete' && e.target}
        <p>Delete the relationship <code>{relationshipLabel(e.target)}</code>? Visuals and measures that use it may show different results. You can undo it.</p>
        {#if dependents}
          {#if e.dependents === null}
            <p class="muted">Looking for what uses it…</p>
          {:else if typeof e.dependents === 'string'}
            <p class="muted">{e.dependents}</p>
          {:else}
            <p class="dependents-heading">{dependentsHeading({ kind: 'relationship', dependents: e.dependents })}</p>
            {#if e.dependents.length > 0}<DependentsList dependents={e.dependents} />{/if}
          {/if}
        {/if}
      {:else}
        <div class="ends">
          {#each ENDS as end (end.side)}
            {@const table = end.side === 'from' ? e.draft.fromTable : e.draft.toTable}
            {@const column = end.side === 'from' ? e.draft.fromColumn : e.draft.toColumn}
            <fieldset disabled={e.mode === 'edit'}>
              <legend>{end.legend}</legend>
              <label for={`rel-${end.side}-table`}>{end.table}</label>
              <select id={`rel-${end.side}-table`} value={table} onchange={(ev) => setTable(end.side, ev.currentTarget.value)}>
                <option value="" disabled>Select a table</option>
                {#each tableNames as name (name)}<option value={name}>{name}</option>{/each}
              </select>
              <label for={`rel-${end.side}-column`}>{end.column}</label>
              <select id={`rel-${end.side}-column`} value={column} onchange={(ev) => setColumn(end.side, ev.currentTarget.value)}>
                <option value="" disabled>Select a column</option>
                {#each joinableColumns(tables, table) as name (name)}<option value={name}>{name}</option>{/each}
              </select>
            </fieldset>
          {/each}
        </div>
        {#if e.mode === 'edit'}<p class="muted hint">To join other columns, delete this relationship and create a new one.</p>{/if}
        <div class="options">
          <label for="rel-cardinality">Cardinality</label>
          <select id="rel-cardinality" bind:value={e.draft.cardinality}>
            {#each CARDINALITY_OPTIONS as o (o.value)}<option value={o.value}>{o.label}</option>{/each}
          </select>
          <label for="rel-cross-filter">Cross-filter direction</label>
          <select id="rel-cross-filter" value={e.draft.crossFilter} onchange={(ev) => setCrossFilter(ev.currentTarget.value)}>
            {#each CROSS_FILTER_OPTIONS as o (o.value)}<option value={o.value}>{o.label}</option>{/each}
          </select>
          <span></span>
          <label class="check"><input type="checkbox" bind:checked={e.draft.active} /> Make this relationship active</label>
          <span></span>
          <label class="check" class:off={e.draft.crossFilter !== 'both'} title={e.draft.crossFilter === 'both' ? undefined : 'Needs cross-filter direction Both'}>
            <input id="rel-security" type="checkbox" bind:checked={e.draft.securityBoth} disabled={e.draft.crossFilter !== 'both'} />
            Apply security filter in both directions
          </label>
        </div>
      {/if}
      {#if e.error}<p class="error" role="alert">{e.error}</p>{/if}
      {#if e.validation && e.validation.errors.length > 0}
        <div class="issues errors" role="alert">
          <p><strong>This change cannot be applied:</strong></p>
          <ul>{#each e.validation.errors as message, i (i)}<li>{message}</li>{/each}</ul>
        </div>
      {/if}
      {#if e.validation && e.validation.errors.length === 0 && e.validation.warnings.length > 0}
        <div class="issues warnings" role="status">
          <p><strong>Check before applying:</strong></p>
          <ul>{#each e.validation.warnings as message, i (i)}<li>{message}</li>{/each}</ul>
        </div>
      {/if}
    </form>
    {#snippet footer()}
      <span class="spacer"></span>
      <button type="submit" form="relationship-editor" class="primary" aria-disabled={e.busy}>{applyLabel}</button>
      <button type="button" onclick={() => close(false)}>Cancel</button>
    {/snippet}
  </Modal>
{/if}

<style>
  table {
    width: 100%;
    border-collapse: collapse;
    font-size: 12px;
  }

  th,
  td {
    padding: 6px 8px;
    border-bottom: 1px solid var(--color-border);
    text-align: left;
  }

  th {
    background: var(--color-chrome);
    font-weight: 600;
  }

  tbody tr:hover {
    background: var(--color-hover);
  }

  tr.selected {
    background: var(--color-selected);
  }

  tr.inactive {
    color: var(--color-text-muted);
  }

  .box {
    display: inline-grid;
    place-items: center;
    width: 14px;
    height: 14px;
    border: 1px solid var(--color-text-muted);
    border-radius: 2px;
    color: #fff;
  }

  .box.checked {
    border-color: var(--color-text-muted);
    background: var(--color-text-muted);
  }

  .sr-only {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }

  .spacer {
    flex: 1;
  }

  button {
    height: 28px;
    padding: 0 14px;
    border: 1px solid var(--color-border-strong);
    border-radius: 4px;
    background: var(--color-pane);
    cursor: pointer;
  }

  button:disabled {
    color: var(--color-text-disabled);
    cursor: default;
  }

  button.link {
    height: auto;
    min-height: 24px;
    padding: 0;
    border: none;
    background: transparent;
    color: var(--color-brand);
    text-align: left;
  }

  button.primary {
    border-color: var(--color-brand);
    background: var(--color-brand);
    color: #fff;
  }

  button.primary:disabled {
    opacity: 0.6;
  }

  form {
    display: flex;
    flex-direction: column;
    gap: 10px;
    font-size: 13px;
  }

  .ends {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 12px;
  }

  fieldset {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 0;
    padding: 8px 10px 10px;
    border: 1px solid var(--color-border);
    border-radius: 4px;
  }

  legend {
    padding: 0 4px;
    font-weight: 600;
  }

  .options {
    display: grid;
    grid-template-columns: max-content 1fr;
    align-items: center;
    gap: 6px 12px;
  }

  label {
    color: var(--color-text-muted);
    font-size: 12px;
  }

  label.check {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--color-text);
    font-size: 13px;
  }

  label.check.off {
    color: var(--color-text-muted);
  }

  .detected {
    min-height: 1em;
    margin: 8px 0 0;
    font-size: 12px;
  }

  select {
    height: 28px;
    padding: 0 6px;
    border: 1px solid var(--color-border-strong);
    border-bottom-color: var(--color-border-accessible);
    border-radius: 2px;
    background: var(--color-pane);
    color: var(--color-text);
    font: inherit;
  }

  select:focus,
  input:focus-visible {
    outline: 2px solid var(--color-brand);
  }

  .hint {
    margin: 0;
    font-size: 12px;
  }

  .error {
    margin: 0;
    color: var(--color-danger);
  }

  .issues {
    padding: 6px 10px;
    border-left: 3px solid;
    border-radius: 2px;
  }

  .issues p,
  .issues ul {
    margin: 0;
  }

  .issues ul {
    padding-left: 18px;
  }

  .issues.errors {
    border-color: var(--color-danger);
    color: var(--color-danger);
  }

  .issues.warnings {
    border-color: var(--color-text-muted);
    color: var(--color-text);
  }
</style>
