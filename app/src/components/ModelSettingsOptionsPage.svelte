<script lang="ts">
  import { onMount } from 'svelte'
  import Icon from './Icon.svelte'
  import { compatibilityNote, cultureOptions, discourageBlocker, modelSettingsBlocker, settingsMessage } from '../lib/modelSettings'
  import { ops } from '../lib/ops'
  import type { ModelSettingsOut, ModelSettingsUpdateParams } from '../lib/ops'

  // Options → CURRENT FILE → Regional settings (the model's culture and the locale for import) and
  // Model (discourage implicit measures and the compatibility level, which Power BI Desktop shows in
  // the model's Properties pane): `model.settings.get` / `model.settings.update`. Each change is one
  // undo step and applies at once, as the rest of the dialog does.
  let {
    docId,
    editable,
    section,
    onchanged,
  }: {
    docId: string | null
    editable: boolean
    section: 'regional' | 'model'
    /** A setting changed the document: reload its views. */
    onchanged: (message: string) => Promise<void>
  } = $props()

  let settings = $state<ModelSettingsOut | null>(null)
  let busy = $state(false)
  let error = $state<string | null>(null)
  let message = $state<string | null>(null)
  let level = $state<number | null>(null)
  const blocker = $derived(modelSettingsBlocker(docId != null, editable))
  const disabled = $derived(busy || blocker != null || settings == null)

  onMount(() => {
    void (async () => {
      if (!docId) return
      const got = await ops.modelSettingsGet({ docId })
      if (got.ok) settings = got.value
      else error = got.error
    })()
  })

  async function update(change: Omit<ModelSettingsUpdateParams, 'docId' | 'identifiers'>, what: string) {
    if (!docId) return
    busy = true
    error = null
    message = null
    const out = await ops.modelSettingsUpdate({ docId, identifiers: [], ...change })
    busy = false
    if (!out.ok) {
      error = out.error
      // Reread to put the controls back.
      const got = await ops.modelSettingsGet({ docId })
      if (got.ok) settings = got.value
      return
    }
    settings = out.value.settings
    level = null
    message = settingsMessage(out.value.changed, what)
    if (out.value.changed) await onchanged(message)
  }
</script>

<div class="settings-page" aria-busy={busy}>
  <h2>{section === 'regional' ? 'Regional settings' : 'Model'}</h2>
  {#if blocker}
    <p class="muted">{blocker}</p>
  {/if}
  {#if error}
    <p class="error" role="alert"><Icon name="error" size={14} /> {error}</p>
  {/if}
  {#if section === 'regional'}
    <label class="field">
      <strong>Model culture</strong>
      <span class="muted">Formats numbers and dates in DAX and visuals and sets the model's sort and comparison rules.</span>
      <select
        value={settings?.culture ?? ''}
        {disabled}
        onchange={(e) => void update({ culture: (e.currentTarget as HTMLSelectElement).value }, 'Model culture')}
      >
        {#if !settings?.culture}<option value="" disabled>(none)</option>{/if}
        {#each cultureOptions(settings?.supportedCultures ?? [], settings?.culture) as tag (tag)}
          <option value={tag}>{tag}</option>
        {/each}
      </select>
    </label>
    <label class="field">
      <strong>Locale for import</strong>
      <span class="muted">The culture Power Query uses to read text into numbers and dates (the model's source query culture).</span>
      <select
        value={settings?.sourceQueryCulture ?? ''}
        {disabled}
        onchange={(e) => void update({ sourceQueryCulture: (e.currentTarget as HTMLSelectElement).value }, 'Locale for import')}
      >
        {#if !settings?.sourceQueryCulture}<option value="" disabled>(none)</option>{/if}
        {#each cultureOptions(settings?.supportedCultures ?? [], settings?.sourceQueryCulture) as tag (tag)}
          <option value={tag}>{tag}</option>
        {/each}
      </select>
    </label>
  {:else}
    {@const keepOn = settings ? discourageBlocker(settings) : null}
    <label class="switch" title={keepOn ?? undefined}>
      <input
        type="checkbox"
        checked={settings?.discourageImplicitMeasures ?? false}
        disabled={disabled || keepOn != null}
        onchange={(e) => void update({ discourageImplicitMeasures: (e.currentTarget as HTMLInputElement).checked }, 'Discourage implicit measures')}
      />
      <span>
        <strong>Discourage implicit measures</strong>
        <span class="muted">Visuals take measures, not summarized columns, in their value wells. {keepOn ?? ''}</span>
      </span>
    </label>
    <div class="field">
      <strong>Compatibility level</strong>
      <span>{settings?.compatibilityLevel ?? '(none)'}</span>
      {#if settings}
        <span class="muted small">{compatibilityNote(settings)}</span>
        {#if settings.raisableCompatibilityLevels.length > 0}
          <span class="row">
            <select aria-label="New compatibility level" {disabled} value={level ?? ''} onchange={(e) => (level = Number((e.currentTarget as HTMLSelectElement).value) || null)}>
              <option value="" disabled>Raise to…</option>
              {#each settings.raisableCompatibilityLevels as l (l)}
                <option value={l}>{l}</option>
              {/each}
            </select>
            <button disabled={disabled || level == null} onclick={() => level != null && void update({ compatibilityLevel: level }, 'Compatibility level')}>Raise</button>
          </span>
        {/if}
      {/if}
    </div>
  {/if}
  {#if message}
    <p class="muted small" role="status">{message}</p>
  {/if}
</div>

<style>
  .settings-page {
    max-width: 760px;
  }

  h2 {
    margin: 0 0 10px;
    font-size: 20px;
    font-weight: 400;
  }

  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin: 14px 0 4px;
  }

  .field select {
    max-width: 240px;
  }

  .row {
    display: flex;
    gap: 8px;
    align-items: center;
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
