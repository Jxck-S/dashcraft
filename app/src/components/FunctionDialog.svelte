<script lang="ts">
  import { untrack } from 'svelte'
  import Modal from './Modal.svelte'
  import { ops, type DependentOut, type FunctionEditOut, type FunctionOut } from '../lib/ops'
  import { callersSummary, createParams, definitionError, draftOf, functionNameError, signature, updateParams } from '../lib/functions'

  // Model explorer → Functions → New function / Edit function (M11.9): a user-defined DAX function,
  // `(params) => body`, that measures, calculated columns and queries call by name (Power BI
  // Desktop creates them in the DAX query view and the TMDL view). Name, description and
  // definition; Save applies one undoable `model.function.create` or `model.function.update`, and
  // Delete (after a confirmation listing what calls the function) one `model.function.delete`.
  // Editing reads the function and its callers with a dry-run delete, which changes nothing.
  let {
    docId,
    name = null,
    names,
    onclose,
    onchanged,
  }: {
    docId: string
    /** The function to edit; `null` creates one. */
    name?: string | null
    /** The model's function names (for the uniqueness check). */
    names: string[]
    onclose: () => void
    /** A function edit applied (one undo step): show `message` and reload the views. */
    onchanged: (result: FunctionEditOut, message: string) => void
  } = $props()

  const editing = untrack(() => name)
  let fn = $state.raw<FunctionOut | null>(null)
  let callers = $state.raw<DependentOut[]>([])
  let draft = $state(draftOf(null))
  let loading = $state(untrack(() => name !== null))
  let busy = $state(false)
  let error = $state<string | null>(null)
  let confirmDelete = $state(false)
  let touched = $state(false)

  $effect(() => {
    if (editing === null) return
    let stale = false
    void ops.modelFunctionDelete({ docId: untrack(() => docId), function: editing, dryRun: true }).then((result) => {
      if (stale) return
      loading = false
      if (!result.ok) {
        error = result.error
        return
      }
      fn = result.value.function ?? null
      callers = result.value.dependents ?? []
      draft = draftOf(fn)
    })
    return () => {
      stale = true
    }
  })

  const others = $derived(names.map((n) => ({ name: n })))
  const nameProblem = $derived(touched || draft.name !== '' ? functionNameError(draft.name, others, fn?.name ?? null) : null)
  const definitionProblem = $derived(definitionError(draft.expression))
  const renaming = $derived(fn !== null && draft.name.trim().toLowerCase() !== fn.name.toLowerCase())
  const callersText = $derived(callersSummary(callers))

  function finish(out: FunctionEditOut, message: string) {
    const warning = out.warnings?.[0]
    onchanged(out, warning ? `${message}. ${warning}` : message)
    onclose()
  }

  async function save() {
    touched = true
    if (busy || loading) return
    const problem = functionNameError(draft.name, others, fn?.name ?? null) ?? definitionProblem
    if (problem) {
      error = problem
      return
    }
    error = null
    if (!fn) {
      busy = true
      const result = await ops.modelFunctionCreate(createParams(docId, draft))
      busy = false
      if (!result.ok) error = result.error
      else finish(result.value, `New function ${signature(result.value.function ?? { name: draft.name.trim(), parameters: [] })}`)
      return
    }
    const params = updateParams(docId, fn, draft)
    if (!params) {
      onclose()
      return
    }
    const from = fn.name
    busy = true
    const result = await ops.modelFunctionUpdate(params)
    busy = false
    if (!result.ok) {
      error = result.error
      return
    }
    const to = result.value.function?.name ?? from
    const broken = callersSummary(result.value.dependents)
    finish(result.value, to !== from ? `Renamed function '${from}' to '${to}'${broken ? ` (${broken} by its old name)` : ''}` : `Changed function '${to}'`)
  }

  async function remove() {
    if (!fn || busy) return
    const target = fn.name
    busy = true
    const result = await ops.modelFunctionDelete({ docId, function: target })
    busy = false
    if (!result.ok) {
      error = result.error
      return
    }
    const broken = callersSummary(result.value.dependents)
    finish(result.value, `Deleted function '${target}'${broken ? ` (${broken})` : ''}`)
  }

  function keydown(event: KeyboardEvent) {
    if (event.key === 'Enter' && (event.ctrlKey || event.metaKey)) {
      event.preventDefault()
      void save()
    }
  }
</script>

<Modal title={editing === null ? 'New function' : `Edit function '${editing}'`} width={640} {onclose}>
  <p class="muted intro">
    A user-defined function is a DAX definition with parameters, <code>(amount) =&gt; amount * 0.9</code>, that measures, calculated columns and queries call by name,
    e.g. <code>Sales.Net ( [Total Sales] )</code>. Each change can be undone.
  </p>
  {#if loading}
    <p class="muted" role="status">Loading…</p>
  {:else}
    <!-- svelte-ignore a11y_no_static_element_interactions -->
    <div class="fields" aria-busy={busy} onkeydown={keydown}>
      <label for="function-name">Name</label>
      <input
        id="function-name"
        type="text"
        bind:value={draft.name}
        onblur={() => (touched = true)}
        aria-invalid={nameProblem !== null}
        aria-describedby={nameProblem ? 'function-name-error' : undefined}
        disabled={busy}
        spellcheck="false"
        autocomplete="off"
        placeholder="Sales.Net"
      />
      {#if nameProblem}<p id="function-name-error" class="error small">{nameProblem}</p>{/if}
      <label for="function-description">Description</label>
      <input id="function-description" type="text" bind:value={draft.description} disabled={busy} />
      <label for="function-definition">Definition (DAX)</label>
      <textarea
        id="function-definition"
        rows="8"
        bind:value={draft.expression}
        aria-invalid={definitionProblem !== null}
        aria-describedby="function-definition-help"
        disabled={busy}
        spellcheck="false"
      ></textarea>
      <p id="function-definition-help" class="muted small">
        {definitionProblem ?? 'Parameters in parentheses, then => and the body. Typed parameters: (amount : SCALAR NUMERIC VAL) => …; Ctrl+Enter saves.'}
      </p>
      {#if fn && callersText}
        <p class="muted small">{callersText}.{renaming ? ' Renaming does not change the DAX that calls it: those calls fail until they use the new name.' : ''}</p>
      {/if}
    </div>
    {#if confirmDelete && fn}
      <div class="confirm" role="group" aria-label="Confirm delete">
        <p class="small">Delete function '{fn.name}'?{callersText ? ` ${callersText}; those calls fail until they are changed.` : ''} You can undo it.</p>
        <button class="danger" onclick={() => void remove()} disabled={busy}>Delete function</button>
        <button onclick={() => (confirmDelete = false)} disabled={busy}>Keep it</button>
      </div>
    {/if}
  {/if}
  {#if error}
    <p class="error" role="alert">{error}</p>
  {/if}
  {#snippet footer()}
    {#if fn}
      <button onclick={() => (confirmDelete = true)} disabled={busy || confirmDelete} title={`Delete function '${fn?.name ?? ''}'`}>Delete…</button>
    {/if}
    <span class="spacer"></span>
    <button onclick={onclose} disabled={busy}>Cancel</button>
    <button class="primary" onclick={() => void save()} disabled={busy || loading || (editing !== null && !fn)}>{fn ? 'Save' : 'Create'}</button>
  {/snippet}
</Modal>

<style>
  .intro {
    margin: 0 0 10px;
    font-size: 12px;
  }

  .fields {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  .fields label {
    margin-top: 6px;
    font-weight: 600;
  }

  textarea {
    min-height: 120px;
    font-family: var(--font-mono, monospace);
    font-size: 12px;
    resize: vertical;
  }

  .confirm {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 8px;
    margin-top: 10px;
    padding: 8px;
    border: 1px solid var(--color-border);
    border-radius: 3px;
  }

  .confirm p {
    flex-basis: 100%;
    margin: 0;
  }

  .muted {
    color: var(--color-text-muted);
  }

  .small {
    margin: 0;
    font-size: 12px;
  }

  .error {
    color: var(--color-danger);
  }

  .spacer {
    flex: 1;
  }
</style>
