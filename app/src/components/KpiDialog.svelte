<script lang="ts">
  import Modal from './Modal.svelte'
  import { hasTarget, kpiDraft, kpiParams, type KpiDraft } from '../lib/kpi'
  import type { KpiGetOut, KpiSetParams } from '../lib/ops.gen'

  // Measure tools → KPI (and the Properties pane): a measure's KPI as in Visual Studio's KPI
  // dialog (Power BI Desktop has none): the target (another measure, a value or a DAX
  // expression), the status (two thresholds and a direction, or a DAX expression) with its
  // graphic, an optional trend. OK replaces the KPI and Remove KPI deletes it, each as one undo
  // step (`model.measure.kpi.set`).
  let {
    name,
    current,
    measures,
    apply,
    onclose,
  }: {
    /** The measure's name. */
    name: string
    /** `model.measure.kpi.get`: the KPI (if any) and the known status graphics. */
    current: KpiGetOut
    /** The other measures (the target choices). */
    measures: string[]
    /** Applies `model.measure.kpi.set`'s fields as one undo step; resolves an error message, or `null`. */
    apply: (params: Omit<KpiSetParams, 'docId' | 'measureId'>) => Promise<string | null>
    onclose: () => void
  } = $props()

  // svelte-ignore state_referenced_locally
  let draft = $state<KpiDraft>(kpiDraft(current.kpi, measures))
  let busy = $state(false)
  let error = $state<string | null>(null)

  const percent = $derived(hasTarget(draft))
  const graphics = $derived(current.statusGraphics.includes(draft.statusGraphic) ? current.statusGraphics : [...current.statusGraphics, draft.statusGraphic])
  const measureChoices = $derived(draft.targetMeasure && !measures.includes(draft.targetMeasure) ? [draft.targetMeasure, ...measures] : measures)

  async function run(params: Omit<KpiSetParams, 'docId' | 'measureId'>) {
    if (busy) return
    busy = true
    error = null
    const failed = await apply(params)
    busy = false
    if (failed) error = failed
    else onclose()
  }

  function submit() {
    const result = kpiParams(draft, current.kpi)
    if (!result.ok) error = result.error
    else void run(result.params)
  }
</script>

<Modal title={`KPI of ${name}`} width={560} {onclose}>
  <form
    id="kpi-form"
    aria-busy={busy}
    onsubmit={(event) => {
      event.preventDefault()
      submit()
    }}
  >
    <p class="intro">
      A KPI compares <strong>{name}</strong> with a target and scores it with a status: clients such as Excel show the status as a graphic. Power BI Desktop has no KPI editor; this follows
      Visual Studio's.
    </p>
    <fieldset>
      <legend>Target</legend>
      <div class="row">
        <label class="choice"><input type="radio" name="kpi-target" value="measure" bind:group={draft.targetKind} disabled={measureChoices.length === 0} /> Measure</label>
        <select id="kpi-target-measure" aria-label="Target measure" bind:value={draft.targetMeasure} disabled={draft.targetKind !== 'measure'}>
          <option value="">(none)</option>
          {#each measureChoices as m (m)}<option value={m}>{m}</option>{/each}
        </select>
      </div>
      <div class="row">
        <label class="choice"><input type="radio" name="kpi-target" value="value" bind:group={draft.targetKind} /> Absolute value</label>
        <input id="kpi-target-value" aria-label="Target value" inputmode="decimal" bind:value={draft.targetValue} disabled={draft.targetKind !== 'value'} />
      </div>
      <div class="row">
        <label class="choice"><input type="radio" name="kpi-target" value="expression" bind:group={draft.targetKind} /> Expression</label>
        <input id="kpi-target-expression" class="mono" aria-label="Target expression" bind:value={draft.targetExpression} disabled={draft.targetKind !== 'expression'} spellcheck="false" />
      </div>
    </fieldset>
    <fieldset>
      <legend>Status</legend>
      <div class="row">
        <label class="choice"><input type="radio" name="kpi-status" value="thresholds" bind:group={draft.statusKind} /> Thresholds</label>
        <select id="kpi-direction" aria-label="Status direction" bind:value={draft.direction} disabled={draft.statusKind !== 'thresholds'}>
          <option value="higherIsBetter">Higher is better</option>
          <option value="lowerIsBetter">Lower is better</option>
        </select>
      </div>
      <div class="row indent">
        <label for="kpi-low">Low{percent ? ' (% of target)' : ''}</label>
        <input id="kpi-low" class="number" inputmode="decimal" bind:value={draft.low} disabled={draft.statusKind !== 'thresholds'} />
        <label for="kpi-high">High{percent ? ' (% of target)' : ''}</label>
        <input id="kpi-high" class="number" inputmode="decimal" bind:value={draft.high} disabled={draft.statusKind !== 'thresholds'} />
      </div>
      <div class="row">
        <label class="choice"><input type="radio" name="kpi-status" value="expression" bind:group={draft.statusKind} /> Expression</label>
        <input
          id="kpi-status-expression"
          class="mono"
          aria-label="Status expression (DAX returning -1, 0 or 1)"
          placeholder="DAX returning -1, 0 or 1"
          bind:value={draft.statusExpression}
          disabled={draft.statusKind !== 'expression'}
          spellcheck="false"
        />
      </div>
      <div class="row">
        <label for="kpi-graphic">Status graphic</label>
        <select id="kpi-graphic" bind:value={draft.statusGraphic}>
          {#each graphics as g (g)}<option value={g}>{g}</option>{/each}
        </select>
      </div>
    </fieldset>
    <fieldset>
      <legend>Trend</legend>
      <label class="choice"><input id="kpi-trend" type="checkbox" bind:checked={draft.trend} /> Show a trend</label>
      {#if draft.trend}
        <div class="row">
          <label for="kpi-trend-expression">Expression</label>
          <input id="kpi-trend-expression" class="mono" placeholder="DAX returning -1, 0 or 1" bind:value={draft.trendExpression} spellcheck="false" />
        </div>
        <div class="row">
          <label for="kpi-trend-graphic">Trend graphic</label>
          <input id="kpi-trend-graphic" bind:value={draft.trendGraphic} />
        </div>
      {/if}
    </fieldset>
    <div class="row">
      <label for="kpi-description">Description</label>
      <input id="kpi-description" bind:value={draft.description} />
    </div>
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  </form>
  {#snippet footer()}
    {#if current.kpi}
      <button type="button" class="remove" disabled={busy} onclick={() => void run({ remove: true })}>Remove KPI</button>
    {/if}
    <span class="spacer"></span>
    <button type="submit" form="kpi-form" class="primary" disabled={busy}>OK</button>
    <button type="button" onclick={onclose}>Cancel</button>
  {/snippet}
</Modal>

<style>
  form {
    display: flex;
    flex-direction: column;
    gap: 10px;
    font-size: 13px;
  }

  p {
    margin: 0;
  }

  fieldset {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0;
    padding: 8px 10px 10px;
    border: 1px solid var(--color-border);
    border-radius: 4px;
  }

  legend {
    padding: 0 4px;
    font-weight: 600;
  }

  .row {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .indent {
    padding-left: 22px;
  }

  .choice {
    display: flex;
    align-items: center;
    gap: 6px;
    min-width: 130px;
  }

  label {
    font-size: 12px;
  }

  input:not([type]),
  select {
    flex: 1;
    min-width: 0;
    height: 26px;
    padding: 0 6px;
    border: 1px solid var(--color-border-strong);
    border-bottom-color: var(--color-border-accessible);
    border-radius: 2px;
    background: var(--color-pane);
    color: var(--color-text);
    font: inherit;
  }

  input.number {
    flex: 0 0 70px;
  }

  input.mono {
    font-family: var(--font-mono, monospace);
  }

  input:disabled,
  select:disabled {
    color: var(--color-text-disabled);
  }

  select:focus,
  input:focus-visible {
    outline: 2px solid var(--color-brand);
  }

  .error {
    color: var(--color-danger);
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
