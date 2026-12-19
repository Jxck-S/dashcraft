<script lang="ts">
  import { changedValue } from '../lib/editing'

  // One editable Properties pane field: text (description, display folder, format string), a list
  // (sort by column, summarize by, data category) or a check box (key). A single-line field
  // commits on Enter or when it loses focus; a multi-line one on Ctrl+Enter or focus loss; a list
  // or check box when it changes. Esc reverts. Empty text clears the property. A list or check
  // box the registry refuses goes back to the property's value and shows the reason. A field with a
  // disabledReason is read-only and says why.
  let {
    id,
    label,
    value,
    multiline = false,
    mono = false,
    placeholder = '',
    options = null,
    checkbox = false,
    disabledReason = null,
    oncommit,
  }: {
    id: string
    label: string
    /** A check box's value is `'true'` or `'false'`; a list's is an option's `value`. */
    value: string | null
    multiline?: boolean
    mono?: boolean
    placeholder?: string
    /** A list of choices (`''` is the "none" choice) instead of a text field. */
    options?: { value: string; label: string }[] | null
    checkbox?: boolean
    disabledReason?: string | null
    /** Applies the new value; resolves an error message, or `null` once it is applied. */
    oncommit: (value: string) => Promise<string | null>
  } = $props()

  // The draft follows the property until the user types; a new value resets it.
  let draft = $derived(value ?? '')
  let error = $derived.by((): string | null => {
    void value
    return null
  })
  let saving = $state(false)

  async function commit() {
    const next = changedValue(value, draft)
    if (next === undefined || saving) return
    saving = true
    error = await oncommit(next)
    saving = false
    if (error && (options || checkbox)) draft = value ?? ''
  }

  function keydown(event: KeyboardEvent) {
    if (event.key === 'Escape' && (draft !== (value ?? '') || error)) {
      event.preventDefault()
      event.stopPropagation()
      draft = value ?? ''
      error = null
    } else if (event.key === 'Enter' && (!multiline || event.ctrlKey || event.metaKey)) {
      event.preventDefault()
      void commit()
    }
  }
</script>

<div class="field">
  {#if !checkbox}<label for={id}>{label}</label>{/if}
  {#if checkbox}
    <label class="check" for={id}>
      <input
        {id}
        type="checkbox"
        disabled={!!disabledReason}
        checked={draft === 'true'}
        aria-busy={saving}
        aria-invalid={!!error}
        aria-describedby={error ? `${id}-error` : disabledReason ? `${id}-reason` : undefined}
        onchange={(e) => {
          draft = e.currentTarget.checked ? 'true' : 'false'
          void commit()
        }}
        onkeydown={keydown}
      />
      {label}
    </label>
  {:else if options}
    <select
      {id}
      bind:value={draft}
      disabled={!!disabledReason}
      aria-busy={saving}
      aria-invalid={!!error}
      aria-describedby={error ? `${id}-error` : disabledReason ? `${id}-reason` : undefined}
      title={`${label}: applies when you choose`}
      onchange={() => void commit()}
      onkeydown={keydown}
    >
      {#each options as o (o.value)}
        <option value={o.value}>{o.label}</option>
      {/each}
    </select>
  {:else if multiline}
    <textarea
      {id}
      class:mono
      rows="3"
      bind:value={draft}
      {placeholder}
      readonly={saving}
      aria-invalid={!!error}
      aria-describedby={error ? `${id}-error` : undefined}
      title={`${label}: Ctrl+Enter or leave the field to apply, Esc to revert`}
      onkeydown={keydown}
      onblur={() => void commit()}
    ></textarea>
  {:else}
    <input
      {id}
      class:mono
      type="text"
      bind:value={draft}
      {placeholder}
      readonly={saving || !!disabledReason}
      spellcheck="false"
      aria-invalid={!!error}
      aria-describedby={error ? `${id}-error` : disabledReason ? `${id}-reason` : undefined}
      title={`${label}: Enter or leave the field to apply, Esc to revert`}
      onkeydown={keydown}
      onblur={() => void commit()}
    />
  {/if}
  {#if error}<p class="error" id={`${id}-error`} role="alert">{error}</p>{/if}
  {#if disabledReason}<p class="reason" id={`${id}-reason`}>{disabledReason}</p>{/if}
</div>

<style>
  .field {
    display: flex;
    flex-direction: column;
    gap: 3px;
  }

  label {
    color: var(--color-text-muted);
    font-size: 12px;
  }

  input,
  select,
  textarea {
    width: 100%;
    box-sizing: border-box;
    padding: 4px 6px;
    border: 1px solid var(--color-border-strong);
    border-bottom-color: var(--color-border-accessible);
    border-radius: 2px;
    background: var(--color-pane);
    color: var(--color-text);
    font: inherit;
    resize: vertical;
  }

  input:focus,
  select:focus,
  textarea:focus {
    border-color: var(--color-brand);
    outline: 2px solid var(--color-brand);
  }

  .check {
    display: flex;
    align-items: center;
    gap: 6px;
    color: var(--color-text);
    font-size: 13px;
  }

  .check input {
    width: auto;
    margin: 0;
  }

  [aria-invalid='true'] {
    border-color: var(--color-danger);
  }

  .mono {
    font-family: var(--font-mono);
    font-size: 12px;
  }

  .error {
    margin: 0;
    color: var(--color-danger);
    font-size: 12px;
  }

  .reason {
    margin: 0;
    color: var(--color-text-muted);
    font-size: 12px;
  }
</style>
