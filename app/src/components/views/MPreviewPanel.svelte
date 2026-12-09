<script lang="ts">
  import { untrack } from 'svelte'
  import { hasBackend, ops, type MPreviewOut } from '../../lib/ops'
  import {
    buildCellErrorLookup,
    cellErrorAt,
    formatPreviewCell,
    previewStatusText,
    shouldAutoPreview,
  } from '../../lib/powerQuery'
  import CodeView from '../CodeView.svelte'

  let {
    code,
    docId = null,
  }: {
    code: string
    docId?: string | null
  } = $props()

  let selectedStep = $state<number | null>(null)
  let showSource = $state(false)
  let loading = $state(false)
  let preview = $state.raw<MPreviewOut | null>(null)
  let previewError = $state<string | null>(null)

  async function runPreview(queryText: string, currentDocId: string | null, stepIndex: number | null) {
    if (!hasBackend || !shouldAutoPreview('m', queryText)) {
      preview = null
      previewError = null
      loading = false
      return
    }
    loading = true
    previewError = null
    const res = await ops.mPreview(
      {
        docId: currentDocId,
        text: queryText,
        stepIndex,
        maxRows: 100,
      },
      { latest: 'm-preview' },
    )
    loading = false
    if (res.ok) {
      preview = res.value
      previewError = null
    } else if (res.kind !== 'cancelled') {
      previewError = res.error
    }
  }

  $effect(() => {
    const queryText = code
    const currentDocId = docId
    selectedStep = null
    untrack(() => {
      void runPreview(queryText, currentDocId, null)
    })
  })

  function selectStep(index: number) {
    selectedStep = index
    void runPreview(code, docId, index)
  }

  let errorLookup = $derived(buildCellErrorLookup(preview?.cellErrors))
  let steps = $derived(preview?.steps ?? [])
  let activeStepIndex = $derived(preview?.stepIndex ?? selectedStep ?? (steps.length > 0 ? steps.length - 1 : 0))
</script>

<div class="m-workbench">
  <div class="toolbar">
    <div class="formula-bar" title={preview?.formula ?? ''}>
      <span class="fx">fx</span>
      <code class="formula-text">{preview ? preview.formula : 'Select a query step to inspect its formula'}</code>
    </div>
    <div class="toolbar-actions">
      <button
        type="button"
        class="view-toggle"
        class:active={showSource}
        onclick={() => (showSource = !showSource)}
      >
        {showSource ? 'Preview' : 'M Script'}
      </button>
    </div>
  </div>

  {#if showSource || !hasBackend}
    <div class="source-wrap">
      {#if !hasBackend}
        <p class="backend-note">Start the app with a live backend to evaluate step previews.</p>
      {/if}
      <CodeView text={code} language="m" />
    </div>
  {:else}
    <div class="workspace">
      <div class="preview-pane">
        {#if loading && !preview}
          <p class="status-msg" role="status">Evaluating M step…</p>
        {:else if previewError}
          <div class="error-banner" role="alert">
            <strong>Step evaluation failed</strong>
            <p>{previewError}</p>
          </div>
        {:else if preview}
          <div class="status-strip" role="status">
            <span>{previewStatusText(preview)}</span>
            {#if loading}
              <span class="muted">Updating…</span>
            {/if}
          </div>

          {#if preview.resultKind === 'table'}
            {@const cols = preview.columns ?? []}
            {@const tableRows = preview.rows ?? []}
            <!-- svelte-ignore a11y_no_noninteractive_tabindex -->
            <div class="grid-scroll" role="region" aria-label="Step data preview" tabindex="0">
              <table class="preview-table" aria-label={`Data of step ${steps.find((s) => s.index === activeStepIndex)?.name ?? 'result'}`}>
                <thead>
                  <tr>
                    <th class="row-num" scope="col" aria-label="Row number">#</th>
                    {#each cols as col}
                      <th scope="col">
                        <div class="col-head">
                          <span class="col-name">{col.name}</span>
                          <span class="col-type">{col.mType}</span>
                        </div>
                      </th>
                    {/each}
                  </tr>
                </thead>
                <tbody>
                  {#each tableRows as row, rIdx}
                    <tr>
                      <td class="row-num">{rIdx + 1}</td>
                      {#each cols as col, cIdx}
                        {@const cellErr = cellErrorAt(errorLookup, rIdx, col.name)}
                        {#if cellErr}
                          <td class="cell-error" title={`${cellErr.reason}: ${cellErr.message}`}>
                            <span class="error-pill" aria-hidden="true">Error</span>
                            <span class="visually-hidden">Error. {cellErr.reason}: {cellErr.message}</span>
                          </td>
                        {:else}
                          {@const val = row[cIdx]}
                          <td class:is-null={val === null || val === undefined}>
                            {formatPreviewCell(val)}
                          </td>
                        {/if}
                      {/each}
                    </tr>
                  {/each}
                </tbody>
              </table>
              {#if tableRows.length === 0}
                <p class="empty-rows">This table has {cols.length} column(s) and 0 rows.</p>
              {/if}
            </div>
          {:else if preview.resultKind === 'record'}
            <dl class="record-view">
              {#each preview.fields ?? [] as f}
                <div class="record-row">
                  <dt>{f.name}</dt>
                  <dd>{f.value}</dd>
                </div>
              {/each}
            </dl>
          {:else if preview.resultKind === 'list'}
            <ol class="list-view">
              {#each preview.items ?? [] as item}
                <li><code>{item}</code></li>
              {/each}
            </ol>
          {:else if preview.resultKind === 'scalar'}
            <div class="scalar-card">
              <span class="muted">Scalar result</span>
              <code class="scalar-val">{formatPreviewCell(preview.scalar)}</code>
            </div>
          {:else}
            <div class="scalar-card">
              <span class="muted">{preview.resultKind}</span>
              <code class="scalar-val">{preview.summary ?? ''}</code>
            </div>
          {/if}
        {/if}
      </div>

      <aside class="steps-rail" aria-label="Applied steps">
        <div class="steps-head">
          <h4>Applied Steps</h4>
          <span class="step-count">{steps.length}</span>
        </div>
        {#if steps.length === 0}
          <p class="steps-empty">No steps parsed yet.</p>
        {:else}
          <ul class="steps-list">
            {#each steps as step}
              <li>
                <button
                  type="button"
                  class="step-btn"
                  class:active={step.index === activeStepIndex}
                  aria-current={step.index === activeStepIndex ? 'step' : undefined}
                  onclick={() => selectStep(step.index)}
                >
                  <span class="step-idx">{step.index + 1}</span>
                  <span class="step-name">{step.name}</span>
                </button>
              </li>
            {/each}
          </ul>
        {/if}
      </aside>
    </div>
  {/if}
</div>

<style>
  .m-workbench {
    display: flex;
    flex-direction: column;
    height: 100%;
    min-height: 240px;
    flex: 1;
    border: 1px solid var(--color-border);
    background: var(--color-pane);
  }
  .toolbar {
    display: flex;
    align-items: center;
    gap: 8px;
    padding: 6px 10px;
    border-bottom: 1px solid var(--color-border);
    background: var(--color-chrome);
  }
  .formula-bar {
    flex: 1;
    min-width: 0;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 3px 8px;
    border: 1px solid var(--color-border-strong);
    background: var(--color-pane);
  }
  .fx {
    font-family: var(--font-mono);
    font-size: 11px;
    font-style: italic;
    color: var(--color-text-muted);
    user-select: none;
  }
  .formula-text {
    font-family: var(--font-mono);
    font-size: 11.5px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .view-toggle {
    border: 1px solid var(--color-border-strong);
    background: var(--color-pane);
    padding: 3px 9px;
    font-size: 12px;
    cursor: pointer;
  }
  .view-toggle:hover {
    background: var(--color-hover);
  }
  .view-toggle.active {
    background: var(--color-brand-soft);
    border-color: var(--color-brand);
    color: var(--color-brand);
  }
  .source-wrap {
    flex: 1;
    min-height: 0;
    overflow: auto;
    padding: 8px;
  }
  .backend-note {
    margin: 0 0 8px;
    font-size: 12px;
    color: var(--color-text-muted);
  }
  .workspace {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 210px;
    min-height: 0;
    flex: 1;
  }
  .preview-pane {
    display: flex;
    flex-direction: column;
    min-width: 0;
    min-height: 0;
  }
  .status-strip {
    display: flex;
    justify-content: space-between;
    padding: 4px 10px;
    font-size: 11.5px;
    color: var(--color-text-muted);
    border-bottom: 1px solid var(--color-border);
    background: var(--color-pane-strip);
  }
  .grid-scroll {
    flex: 1;
    overflow: auto;
  }
  .preview-table {
    width: 100%;
    border-collapse: collapse;
    font-size: 12px;
    font-variant-numeric: tabular-nums;
  }
  .preview-table th,
  .preview-table td {
    padding: 4px 8px;
    border-right: 1px solid var(--color-border);
    border-bottom: 1px solid var(--color-border);
    text-align: left;
    max-width: 260px;
    white-space: nowrap;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .preview-table thead th {
    position: sticky;
    top: 0;
    z-index: 1;
    background: var(--color-chrome);
    font-weight: 600;
  }
  .row-num {
    width: 36px;
    text-align: right;
    color: var(--color-text-subtle);
    background: var(--color-pane-strip);
  }
  .col-head {
    display: flex;
    align-items: baseline;
    justify-content: space-between;
    gap: 8px;
  }
  .col-type {
    font-weight: 400;
    font-size: 10.5px;
    color: var(--color-text-subtle);
  }
  .is-null {
    color: var(--color-text-subtle);
  }
  .cell-error {
    background: var(--color-danger-bg);
  }
  .error-pill {
    display: inline-block;
    padding: 0 5px;
    font-size: 11px;
    color: var(--color-danger);
    border: 1px solid var(--color-danger);
  }
  .visually-hidden {
    position: absolute;
    width: 1px;
    height: 1px;
    overflow: hidden;
    clip-path: inset(50%);
    white-space: nowrap;
  }
  .status-msg,
  .empty-rows,
  .steps-empty {
    margin: 14px;
    font-size: 12px;
    color: var(--color-text-muted);
  }
  .error-banner {
    margin: 12px;
    padding: 10px 12px;
    border: 1px solid var(--color-danger);
    background: var(--color-danger-bg);
    color: var(--color-danger);
    font-size: 12.5px;
  }
  .error-banner p {
    margin: 4px 0 0;
    color: var(--color-text);
    white-space: pre-wrap;
  }
  .record-view {
    margin: 0;
    padding: 8px 12px;
    overflow: auto;
  }
  .record-row {
    display: grid;
    grid-template-columns: 160px 1fr;
    gap: 8px;
    padding: 4px 0;
    border-bottom: 1px solid var(--color-border);
    font-size: 12px;
  }
  .record-row dt {
    font-weight: 600;
  }
  .record-row dd {
    margin: 0;
    font-family: var(--font-mono);
  }
  .list-view {
    margin: 8px 12px;
    padding-left: 20px;
    overflow: auto;
    font-size: 12px;
  }
  .scalar-card {
    margin: 14px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .scalar-val {
    font-family: var(--font-mono);
    font-size: 14px;
  }
  .steps-rail {
    display: flex;
    flex-direction: column;
    min-height: 0;
    border-left: 1px solid var(--color-border);
    background: var(--color-chrome);
  }
  .steps-head {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: 6px 10px;
    border-bottom: 1px solid var(--color-border);
  }
  .steps-head h4 {
    margin: 0;
    font-size: 11.5px;
    text-transform: uppercase;
    letter-spacing: 0.04em;
    color: var(--color-text-muted);
  }
  .step-count {
    font-size: 11px;
    color: var(--color-text-subtle);
  }
  .steps-list {
    list-style: none;
    margin: 0;
    padding: 4px;
    overflow-y: auto;
    flex: 1;
  }
  .step-btn {
    width: 100%;
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 5px 8px;
    border: 1px solid transparent;
    background: none;
    text-align: left;
    font-size: 12px;
    cursor: pointer;
  }
  .step-btn:hover {
    background: var(--color-hover);
  }
  .step-btn.active {
    background: var(--color-brand-soft);
    border-color: var(--color-brand);
    font-weight: 600;
  }
  .step-idx {
    font-size: 10.5px;
    color: var(--color-text-subtle);
    min-width: 14px;
  }
  .step-name {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
</style>
