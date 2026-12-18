<script lang="ts">
  import Icon from './Icon.svelte'
  import Modal from './Modal.svelte'
  import type { TableDto } from '../lib/bindings'
  import { dateColumnOptions, dateTableChange, dateTableDraft, dateTableSummary, isDateTable, markedDateColumn, type DateTableDraft } from '../lib/modeling'
  import type { DateTableValidationOut } from '../lib/ops.gen'

  // Table tools → Calendars → Mark as date table / Date table settings (and the Data pane's table
  // menu): the "Mark as date table" toggle and the date column, validated over the loaded data
  // with `model.table.markAsDate` `dryRun` as soon as it is chosen (as Desktop does before OK).
  // OK applies the marking, a new date column or the unmarking as one undo step.
  let {
    table,
    validate,
    apply,
    onclose,
  }: {
    table: TableDto
    /** `model.table.markAsDate` with `dryRun`: the column's checks, or an error message. */
    validate: (column: string) => Promise<DateTableValidationOut | string>
    /** Applies the change as one undo step (`null` unmarks); resolves an error message, or `null`. */
    apply: (dateColumn: string | null, label: string) => Promise<string | null>
    onclose: () => void
  } = $props()

  // svelte-ignore state_referenced_locally
  let draft = $state<DateTableDraft>(dateTableDraft(table))
  let validation = $state<{ column: string; result: DateTableValidationOut | string } | null>(null)
  let checking = $state(false)
  let busy = $state(false)
  let error = $state<string | null>(null)
  let seq = 0

  const options = $derived(dateColumnOptions(table))
  const current = $derived(markedDateColumn(table))
  const shown = $derived(validation && validation.column === draft.column ? validation.result : null)
  const change = $derived(dateTableChange(table, draft))
  // OK: unmarking, keeping the marking as it is, or a date column that validated.
  const ready = $derived(!busy && (change === null || (typeof change === 'object' && (change.dateColumn === null || (!checking && typeof shown === 'object' && shown !== null && shown.valid)))))

  async function check(column: string) {
    const id = ++seq
    if (!column) {
      validation = null
      checking = false
      return
    }
    checking = true
    const result = await validate(column)
    if (id !== seq) return
    validation = { column, result }
    checking = false
  }

  // Validate the chosen column (again after an undo or refresh changed the table).
  $effect(() => {
    const column = draft.mark ? draft.column : ''
    void table
    void check(column)
  })

  async function submit() {
    if (busy) return
    if (change === null) {
      onclose()
      return
    }
    if (typeof change === 'string') {
      error = change
      return
    }
    if (!ready) return
    busy = true
    error = null
    const failed = await apply(change.dateColumn, change.label)
    busy = false
    if (failed) error = failed
    else onclose()
  }
</script>

<Modal title="Mark as date table" width={520} {onclose}>
  <form
    id="date-table-form"
    aria-busy={busy || checking}
    onsubmit={(event) => {
      event.preventDefault()
      void submit()
    }}
  >
    <p class="intro">
      Choose the column that holds the dates of <strong>{table.name}</strong>. It must be a date or date/time column with one row per day: no blanks, no repeated dates, no missing
      days between its first and last date, and the same time of day on every row.
    </p>
    <label class="switch">
      <input type="checkbox" role="switch" bind:checked={draft.mark} aria-describedby="date-table-state" />
      <span>Mark as date table</span>
      <span id="date-table-state" class="muted">{draft.mark ? 'On' : 'Off'}</span>
    </label>
    {#if draft.mark}
      <div class="field">
        <label for="date-table-column">Choose a date column</label>
        <select id="date-table-column" bind:value={draft.column}>
          <option value="" disabled>Select a column</option>
          {#each options as name (name)}<option value={name}>{name}{name === current ? ' (current)' : ''}</option>{/each}
        </select>
      </div>
      <div class="result" aria-live="polite">
        {#if checking}
          <p class="muted">Validating…</p>
        {:else if typeof shown === 'string'}
          <p class="invalid" role="alert"><Icon name="error" size={14} /> {shown}</p>
        {:else if shown && shown.valid}
          {@const summary = dateTableSummary(shown)}
          <p class="valid"><Icon name="check" size={14} /> {shown.message}</p>
          {#if summary}<p class="muted detail">{summary}</p>{/if}
        {:else if shown}
          <p class="invalid" role="alert"><Icon name="error" size={14} /> {shown.message}</p>
        {/if}
      </div>
    {:else if isDateTable(table)}
      <p class="muted">OK unmarks <strong>{table.name}</strong>: it is no longer the model's date table{current ? ` and ${current} is no longer its key` : ''}.</p>
    {:else}
      <p class="muted">{table.name} is not marked as a date table.</p>
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  </form>
  {#snippet footer()}
    <span class="spacer"></span>
    <button type="submit" form="date-table-form" class="primary" disabled={!ready} title={ready ? undefined : 'Choose a date column that validates first'}>OK</button>
    <button type="button" onclick={onclose}>Cancel</button>
  {/snippet}
</Modal>

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: 12px;
    font-size: 13px;
  }

  p {
    margin: 0;
  }

  .intro {
    color: var(--color-text);
  }

  .switch {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  label {
    font-size: 12px;
  }

  .field label {
    color: var(--color-text-muted);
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

  .result {
    min-height: 20px;
  }

  .result p {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .detail {
    margin-top: 2px;
    padding-left: 20px;
    font-size: 12px;
  }

  .valid {
    color: var(--color-brand);
  }

  .invalid,
  .error {
    color: var(--color-danger);
  }

  .muted {
    color: var(--color-text-muted);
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

  button.primary {
    border-color: var(--color-brand);
    background: var(--color-brand);
    color: #fff;
  }

  button.primary:disabled {
    opacity: 0.6;
  }
</style>
