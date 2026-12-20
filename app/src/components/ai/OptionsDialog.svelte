<script lang="ts">
  import { untrack } from 'svelte'
  import Icon from '../Icon.svelte'
  import Modal from '../Modal.svelte'
  import AiOptionsPage from './AiOptionsPage.svelte'
  import AutoRecoveryOptionsPage from '../AutoRecoveryOptionsPage.svelte'
  import DataLoadOptionsPage from '../DataLoadOptionsPage.svelte'
  import ModelSettingsOptionsPage from '../ModelSettingsOptionsPage.svelte'
  import { NOT_AVAILABLE } from '../../lib/shell'
  import type { AiStatusOut } from '../../lib/ops'

  // File → Options and settings → Options, as in Power BI Desktop: a dialog with the pages in a
  // left column (GLOBAL, CURRENT FILE). DashCraft has Auto recovery (Global), AI and the current file's
  // Data Load (Auto date/time), Regional settings (model culture, locale for import) and Model (discourage
  // implicit measures, compatibility level; Desktop shows these in the model's Properties pane) pages;
  // Desktop's other pages are listed disabled. Settings apply as soon as they are changed, so the
  // dialog has a single Close button.
  type Page = 'ai' | 'autoRecovery' | 'dataLoad' | 'regional' | 'model'
  let {
    status,
    demo,
    page: initial = 'ai',
    onstatus,
    onclose,
    docId = null,
    editable = false,
    onfilechanged = async () => {},
  }: {
    status: AiStatusOut | null
    demo: boolean
    page?: Page
    onstatus: (s: AiStatusOut) => void
    onclose: () => void
    /** The current file (CURRENT FILE pages), 
ull without one. */
    docId?: string | null
    editable?: boolean
    /** A CURRENT FILE option changed the document. */
    onfilechanged?: (message: string) => Promise<void>
  } = $props()

  let page = $state<Page>(untrack(() => initial))

  const GLOBAL = ['Data Load', 'Power Query Editor', 'DirectQuery', 'Security', 'Privacy', 'Regional settings', 'Diagnostics', 'Preview features']
  const CURRENT = ['Privacy', 'Auto recovery', 'Report settings']
</script>

<Modal title="Options" width={940} {onclose}>
  <div class="options">
    <nav class="pages" aria-label="Options pages">
      <h3>Global</h3>
      {#each GLOBAL as name (name)}
        <button class="page-item" disabled title={NOT_AVAILABLE}>{name}</button>
      {/each}
      <button
        class="page-item"
        class:active={page === 'autoRecovery'}
        aria-current={page === 'autoRecovery' ? 'page' : undefined}
        title="Keep unsaved edits for recovery after a crash"
        onclick={() => (page = 'autoRecovery')}>Auto recovery</button
      >
      <button
        class="page-item"
        class:active={page === 'ai'}
        aria-current={page === 'ai' ? 'page' : undefined}
        title="AI features (DashCraft): providers, keys, consents"
        onclick={() => (page = 'ai')}
      >
        <Icon name="ai" size={14} />
        AI
      </button>
      <h3>Current file</h3>
      <button
        class="page-item"
        class:active={page === 'dataLoad'}
        aria-current={page === 'dataLoad' ? 'page' : undefined}
        title="The current file's Data Load options: Auto date/time"
        onclick={() => (page = 'dataLoad')}>Data Load</button
      >
      <button
        class="page-item"
        class:active={page === 'regional'}
        aria-current={page === 'regional' ? 'page' : undefined}
        title="The current file's regional settings: model culture and locale for import"
        onclick={() => (page = 'regional')}>Regional settings</button
      >
      <button
        class="page-item"
        class:active={page === 'model'}
        aria-current={page === 'model' ? 'page' : undefined}
        title="The model's settings: discourage implicit measures and compatibility level"
        onclick={() => (page = 'model')}>Model</button
      >
      {#each CURRENT as name (name)}
        <button class="page-item" disabled title={NOT_AVAILABLE}>{name}</button>
      {/each}
    </nav>
    <div class="page">
      {#if page === 'ai'}
        <AiOptionsPage {status} {demo} {onstatus} />
      {:else if page === 'dataLoad'}
        {#key docId}
          <DataLoadOptionsPage {docId} {editable} onchanged={onfilechanged} />
        {/key}
      {:else if page === 'regional' || page === 'model'}
        {#key `${docId}:${page}`}
          <ModelSettingsOptionsPage {docId} {editable} section={page} onchanged={onfilechanged} />
        {/key}
      {:else}
        <AutoRecoveryOptionsPage />
      {/if}
    </div>
  </div>
  {#snippet footer()}
    <button class="primary" onclick={onclose}>Close</button>
  {/snippet}
</Modal>

<style>
  .options {
    display: flex;
    height: min(620px, calc(100vh - 220px));
    margin: 0 -16px -12px;
    border-top: 1px solid var(--color-border);
  }

  .pages {
    display: flex;
    flex: none;
    flex-direction: column;
    width: 190px;
    padding: 8px 0;
    overflow: auto;
    border-right: 1px solid var(--color-border);
    background: var(--color-chrome);
  }

  h3 {
    margin: 10px 14px 4px;
    color: var(--color-text-muted);
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.06em;
    text-transform: uppercase;
  }

  .page-item {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 14px 4px 22px;
    border: none;
    background: transparent;
    text-align: left;
    cursor: pointer;
  }

  .page-item:disabled {
    color: var(--color-text-disabled);
    cursor: default;
  }

  .page-item.active {
    background: var(--color-pane);
    box-shadow: inset 3px 0 0 var(--color-brand);
    font-weight: 600;
  }

  .page {
    flex: 1;
    min-width: 0;
    padding: 12px 20px 20px;
    overflow: auto;
  }
</style>
