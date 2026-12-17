<script lang="ts">
  import { onMount } from 'svelte'
  import Icon from './Icon.svelte'
  import { autoDateBlocker, autoDateMessage } from '../lib/autoDate'
  import { ops } from '../lib/ops'

  // Options → CURRENT FILE → Data Load: the file's Time intelligence option "Auto date/time"
  // (`model.autoDateTime.get` / `model.autoDateTime.set`). On, every date column gets Power BI
  // Desktop's hidden local date table with a Year, Quarter, Month, Day hierarchy; off removes them.
  // The change is one undo step and applies at once, as the rest of the dialog does.
  let {
    docId,
    editable,
    onchanged,
  }: {
    docId: string | null
    editable: boolean
    /** The option changed the document: reload its views. */
    onchanged: (message: string) => Promise<void>
  } = $props()

  let enabled = $state<boolean | null>(null)
  let busy = $state(false)
  let error = $state<string | null>(null)
  let message = $state<string | null>(null)
  const blocker = $derived(autoDateBlocker(docId != null, editable))

  onMount(() => {
    void (async () => {
      if (!docId) return
      const got = await ops.modelAutoDateTimeGet({ docId })
      if (got.ok) enabled = got.value.enabled
      else error = got.error
    })()
  })

  async function toggle(box: HTMLInputElement) {
    if (!docId) return
    busy = true
    error = null
    message = null
    const set = await ops.modelAutoDateTimeSet({ docId, enabled: box.checked })
    busy = false
    if (!set.ok) {
      error = set.error
      box.checked = enabled ?? false
      return
    }
    enabled = set.value.enabled
    message = autoDateMessage(set.value)
    if (set.value.changed) await onchanged(message)
  }
</script>

<div class="data-load-page" aria-busy={busy}>
  <h2>Data Load</h2>
  {#if blocker}
    <p class="muted">{blocker}</p>
  {/if}
  {#if error}
    <p class="error" role="alert"><Icon name="error" size={14} /> {error}</p>
  {/if}
  <h3>Time intelligence</h3>
  <label class="switch">
    <input type="checkbox" checked={enabled ?? false} disabled={busy || blocker != null || enabled == null} onchange={(e) => void toggle(e.currentTarget as HTMLInputElement)} />
    <span>
      <strong>Auto date/time</strong>
      <span class="muted">Gives every date column a hidden date table with a Year, Quarter, Month and Day hierarchy, as Power BI Desktop does. Turning it off removes them; visuals that use a date hierarchy then stop working.</span>
    </span>
  </label>
  {#if message}
    <p class="muted small" role="status">{message}</p>
  {/if}
</div>

<style>
  .data-load-page {
    max-width: 760px;
  }

  h2 {
    margin: 0 0 10px;
    font-size: 20px;
    font-weight: 400;
  }

  h3 {
    margin: 18px 0 4px;
    font-size: 14px;
  }

  .switch {
    display: flex;
    gap: 10px;
    align-items: flex-start;
    margin: 8px 0 4px;
  }

  .switch > span {
    display: flex;
    flex-direction: column;
    gap: 2px;
  }

  .switch input {
    margin-top: 3px;
  }

  .muted {
    color: var(--color-text-muted);
  }

  .small {
    font-size: 12px;
  }

  .error {
    display: flex;
    gap: 6px;
    align-items: center;
    color: var(--color-danger);
  }
</style>
