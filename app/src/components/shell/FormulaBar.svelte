<script lang="ts">
  import Icon from '../Icon.svelte'
  import DaxEditor from '../DaxEditor.svelte'
  import { expressionStart, formulaText } from '../../lib/editing'
  import type { DaxService } from '../../lib/daxEditor'

  // Desktop's formula bar, shown under the ribbon when a measure, calculated column or calculated
  // table is selected: `Name = expression`. With `oncommit` it is editable, with DAX IntelliSense
  // (DaxEditor: colours, suggestions, parameter info, descriptions, squiggles, Shift+Alt+F
  // format): Enter or ✓ commits (the name and the expression as one undo step), Shift+Enter
  // starts a new line, Esc or ✕ cancels. Without it (no local model) it is read-only. `pending`:
  // an object not created yet (New column): it takes the focus, commits unchanged text (to show
  // why it is incomplete) and Esc or ✕ calls `oncancel`. `mode`: a measure with a dynamic format
  // string has Desktop's Measure / Format list at the left; Format shows (and commits) its format
  // string expression instead of `Name = expression`.
  let {
    name,
    expression,
    kind,
    explain = null,
    oncommit = null,
    service = null,
    pending = false,
    oncancel = null,
    mode = null,
  }: {
    name: string
    expression: string
    kind: string
    /** "Explain with AI" for a measure (opt-in AI; disabled with a reason until it is on). */
    explain?: { enabled: boolean; title: string; run: () => void } | null
    /** Applies the edited formula; resolves an error message, or `null` once it is applied. */
    oncommit?: ((text: string) => Promise<string | null>) | null
    /** The DAX language services of the editable formula. */
    service?: DaxService | null
    /** The formula of an object that is created on commit. */
    pending?: boolean
    /** Drops the pending object (Esc or ✕). */
    oncancel?: (() => void) | null
    /** The Measure / Format list of a measure with a dynamic format string (`format`: `expression` is the format string expression). */
    mode?: { value: 'measure' | 'format'; onchange: (value: 'measure' | 'format') => void } | null
  } = $props()

  const format = $derived(mode?.value === 'format')
  const label = $derived(format ? 'Format string expression' : `${kind} formula`)

  let expanded = $state(false)
  let saving = $state(false)
  let editor = $state<ReturnType<typeof DaxEditor> | null>(null)
  // A textarea's value has `\n` line breaks only; the editor's ranges are offsets into it.
  const text = $derived((format ? expression : formulaText(name, expression)).replace(/\r\n?/g, '\n'))
  // The draft follows the selected object until the user types; a new object resets it.
  let draft = $derived(text)
  let error = $derived.by((): string | null => {
    void text
    return null
  })
  const lines = $derived((oncommit ? draft : text).split('\n'))
  const changed = $derived(draft !== text)
  const active = $derived(changed || pending)
  const rows = $derived(expanded ? Math.min(Math.max(lines.length, 3), 14) : 1)
  const errorId = `formula-error-${Math.random().toString(36).slice(2)}`

  // A pending object's formula takes the focus once, the caret after `Name = `.
  let focused = false
  $effect(() => {
    if (!pending || !oncommit || focused || !editor) return
    focused = true
    editor.focus('end')
  })

  function cancel() {
    // A commit on its way cannot be taken back here (undo can).
    if (saving) return
    if (pending) {
      oncancel?.()
      return
    }
    draft = text
    error = null
  }

  async function commit() {
    if (!oncommit || saving || !active) return
    saving = true
    const failure = await oncommit(draft)
    saving = false
    if (failure) {
      error = failure
      editor?.focus()
    } else {
      draft = text
      error = null
    }
  }

  function keydown(event: KeyboardEvent) {
    if (event.key === 'Enter' && !event.shiftKey && !event.altKey && !event.ctrlKey && !event.metaKey) {
      event.preventDefault()
      void commit()
    } else if (event.key === 'Enter' && event.shiftKey && !expanded) {
      expanded = true
    } else if (event.key === 'Escape' && (active || error)) {
      event.preventDefault()
      event.stopPropagation()
      cancel()
    }
  }

  function formatted() {
    if (draft.includes('\n')) expanded = true
  }
</script>

<div class="formula-bar" class:expanded class:editable={!!oncommit} title={oncommit ? undefined : `${kind} (read-only)`}>
  {#if mode}
    <select
      class="mode"
      aria-label="Formula bar shows"
      title="Measure: the measure's formula. Format: its dynamic format string expression (DAX returning the format string)"
      value={mode.value}
      disabled={saving}
      onchange={(event) => mode?.onchange(event.currentTarget.value === 'format' ? 'format' : 'measure')}
    >
      <option value="measure">Measure</option>
      <option value="format">Format</option>
    </select>
  {/if}
  <button class="icon-btn" disabled={!oncommit || !active || saving} onclick={cancel} title={oncommit ? 'Cancel (Esc)' : `${kind} (read-only)`} aria-label="Cancel"><Icon name="close" size={16} /></button>
  <button class="icon-btn" disabled={!oncommit || !active || saving} onclick={() => void commit()} title={oncommit ? 'Commit (Enter)' : `${kind} (read-only)`} aria-label="Commit"><Icon name="check" size={16} /></button>
  {#if oncommit}
    <div class="editor-wrap">
      <DaxEditor
        bind:this={editor}
        bind:value={draft}
        {rows}
        {label}
        {service}
        start={format ? () => 0 : expressionStart}
        readonly={saving}
        invalid={!!error}
        describedby={error ? errorId : undefined}
        onkeydown={keydown}
        onformat={formatted}
      />
      <div class="error" id={errorId} aria-live="polite">{error ?? ''}</div>
    </div>
  {:else}
    <div class="formula" role="textbox" aria-readonly="true" aria-multiline="true" aria-label={label} tabindex="0">{#each expanded ? lines : lines.slice(0, 1) as line, i (i)}<span class="line"><span class="no">{i + 1}</span>{line}</span>{/each}</div>
  {/if}
  {#if explain}
    <button class="icon-btn" disabled={!explain.enabled} onclick={explain.run} title={explain.title} aria-label="Explain with AI"><Icon name="ai" size={16} /></button>
  {/if}
  {#if lines.length > 1 || oncommit}
    <button class="icon-btn" onclick={() => (expanded = !expanded)} title={expanded ? 'Collapse the formula bar' : 'Expand the formula bar'} aria-label={expanded ? 'Collapse the formula bar' : 'Expand the formula bar'} aria-expanded={expanded}>
      <Icon name={expanded ? 'chevronUp' : 'chevronDown'} size={14} />
    </button>
  {/if}
</div>

<style>
  .formula-bar {
    display: flex;
    flex: none;
    align-items: flex-start;
    gap: 2px;
    min-height: 32px;
    padding: 3px 6px;
    border-bottom: 1px solid var(--color-border);
    background: var(--color-pane);
  }

  .icon-btn {
    display: grid;
    flex: none;
    place-items: center;
    width: 26px;
    height: 26px;
    border: none;
    border-radius: 4px;
    background: transparent;
    color: var(--color-text);
    cursor: pointer;
  }

  .icon-btn:disabled {
    color: var(--color-text-disabled);
    cursor: default;
  }

  .icon-btn:hover:not(:disabled) {
    background: var(--color-hover);
  }

  .mode {
    flex: none;
    height: 26px;
    margin-right: 4px;
    padding: 0 4px;
    border: 1px solid var(--color-border-strong);
    border-radius: 2px;
    background: var(--color-pane);
    color: var(--color-text);
    font: inherit;
    font-size: 12px;
  }

  .mode:focus-visible {
    outline: 2px solid var(--color-brand);
  }

  .formula {
    flex: 1;
    min-width: 0;
    max-height: 220px;
    margin: 0 0 0 6px;
    padding: 4px 8px;
    overflow: auto;
    border: 1px solid var(--color-border);
    border-radius: 3px;
    background: var(--color-code-bg);
    font-family: var(--font-mono);
    font-size: 12px;
    line-height: 1.5;
  }

  .formula-bar:not(.expanded) .formula {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .line {
    display: block;
    white-space: pre;
  }

  .no {
    display: inline-block;
    width: 2.5ch;
    margin-right: 8px;
    color: var(--color-text-muted);
    text-align: right;
    user-select: none;
    -webkit-user-select: none;
  }

  .editor-wrap {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-width: 0;
    margin-left: 6px;
  }

  .formula-bar:not(.expanded) .editor-wrap :global(textarea) {
    overflow: hidden;
  }

  .error {
    color: var(--color-danger);
    font-size: 12px;
  }

  .error:empty {
    display: none;
  }
</style>
