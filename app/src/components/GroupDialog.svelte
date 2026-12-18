<script lang="ts">
  import Modal from './Modal.svelte'
  import type { GroupGetOut, JsonValue } from '../lib/ops.gen'
  import {
    DATE_UNITS,
    draftOf,
    draftProblem,
    groupParams,
    groupSelected,
    renameGroup,
    setGroupType,
    ungroupSelected,
    ungroupedValues,
    valueKey,
    valueLabel,
    type BinType,
    type GroupDefinitionParams,
    type GroupDraft,
    type GroupType,
  } from '../lib/groups'

  // New group / Edit groups (M10.8), as Power BI Desktop's Groups dialog: a list group (select
  // ungrouped values and choose Group; Ungroup takes members or whole groups out; Include Other
  // group puts the rest in one group) or bins by size or by count of a number or date column. OK
  // creates the group column (`model.group.create`) or redefines it (`model.group.update`) as one
  // undo step.
  let {
    info,
    taken,
    apply,
    onclose,
  }: {
    /** `model.group.get` of the column: the group's definition or the column to group, its values and range. */
    info: GroupGetOut
    /** The table's other column and measure names. */
    taken: string[]
    /** Applies the definition; resolves an error message, or `null` once it is done. */
    apply: (params: GroupDefinitionParams) => Promise<string | null>
    onclose: () => void
  } = $props()

  // svelte-ignore state_referenced_locally
  let draft = $state.raw<GroupDraft>(draftOf(info, taken))
  let ungroupedSel = $state<string[]>([])
  let membersSel = $state<string[]>([])
  let error = $state<string | null>(null)
  let busy = $state(false)

  const editing = $derived(info.isGroup)
  const date = $derived(info.sourceDataType === 'dateTime')
  const byKey = $derived(new Map<string, JsonValue>([...info.values, ...draft.groups.flatMap((g) => g.values)].map((v) => [valueKey(v), v])))
  const ungrouped = $derived(ungroupedValues(info.values, draft.groups))
  const selectedGroups = $derived(membersSel.filter((s) => s.startsWith('g:')).map((s) => Number(s.slice(2))))
  const selectedMembers = $derived(membersSel.filter((s) => s.startsWith('m:')).map((s) => byKey.get(s.slice(2)) ?? null))
  const renamable = $derived(selectedGroups.length === 1 && selectedMembers.length === 0 ? (selectedGroups[0] ?? null) : null)

  function edit(next: GroupDraft) {
    draft = next
    error = null
  }

  function chooseType(type: GroupType) {
    edit(setGroupType(draft, type, info.sourceColumn, taken))
  }

  function group() {
    const values = ungroupedSel.map((k) => byKey.get(k) ?? null)
    const before = draft
    edit(groupSelected(draft, [...values, ...selectedMembers], selectedGroups))
    if (draft !== before) {
      ungroupedSel = []
      membersSel = []
    }
  }

  function ungroup() {
    edit(ungroupSelected(draft, selectedMembers, selectedGroups))
    membersSel = []
  }

  function resetBins() {
    edit({ ...draft, binSize: info.suggestedBinSize != null ? String(Number(info.suggestedBinSize.toPrecision(12))) : '', unit: info.suggestedUnit ?? draft.unit })
  }

  async function submit() {
    if (busy) return
    const problem = draftProblem(draft, info.sourceDataType, taken)
    if (problem) {
      error = problem
      return
    }
    busy = true
    error = null
    const failed = await apply(groupParams(draft, info.sourceDataType, editing ? info.name : null))
    busy = false
    if (failed) error = failed
    else onclose()
  }
</script>

<Modal title="Groups" width={720} {onclose}>
  <div class="content">
    <div class="row">
      <label for="group-name">Name</label>
      <input id="group-name" value={draft.name} oninput={(e) => edit({ ...draft, name: e.currentTarget.value, nameEdited: true })} />
      <span class="field-label">Field</span>
      <span class="field" title={`${info.table}[${info.sourceColumn}]`}>{info.sourceColumn}</span>
    </div>
    <div class="row">
      <label for="group-type">Group type</label>
      <select id="group-type" value={draft.type} onchange={(e) => chooseType(e.currentTarget.value as GroupType)}>
        <option value="list">List</option>
        <option value="bins" disabled={!info.canBin}>Bin</option>
      </select>
      {#if !info.canBin}<span class="muted">Bins need a number or date column.</span>{/if}
    </div>

    {#if draft.type === 'list'}
      {#if !info.loaded}
        <p class="note">The column's data is not loaded: refresh the table to list its values.</p>
      {:else if info.truncated}
        <p class="note">Showing the first {info.values.length.toLocaleString()} values.</p>
      {/if}
      <div class="lists">
        <div class="list">
          <label for="group-ungrouped">Ungrouped values</label>
          <select id="group-ungrouped" multiple size="14" bind:value={ungroupedSel} ondblclick={group}>
            {#each ungrouped as v (valueKey(v))}<option value={valueKey(v)}>{valueLabel(v)}</option>{/each}
          </select>
          <button class="secondary" onclick={group} disabled={ungroupedSel.length === 0 && membersSel.length === 0} title="Put the selected values in a group">Group</button>
        </div>
        <div class="list">
          <label for="group-members">Groups and members</label>
          <select id="group-members" multiple size="14" bind:value={membersSel}>
            {#each draft.groups as g, gi (gi)}
              <option class="group" value={`g:${gi}`}>{g.name}</option>
              {#each g.values as v (valueKey(v))}<option class="member" value={`m:${valueKey(v)}`}>{'\u00a0\u00a0\u00a0\u00a0'}{valueLabel(v)}</option>{/each}
            {/each}
          </select>
          <button class="secondary" onclick={ungroup} disabled={membersSel.length === 0} title="Take the selected members or groups out">Ungroup</button>
        </div>
      </div>
      {#if renamable !== null}
        <div class="row">
          <label for="group-rename">Group name</label>
          <input id="group-rename" value={draft.groups[renamable]?.name ?? ''} oninput={(e) => edit(renameGroup(draft, renamable, e.currentTarget.value))} />
        </div>
      {/if}
      <div class="row">
        <label class="check"><input type="checkbox" checked={draft.includeOther} onchange={(e) => edit({ ...draft, includeOther: e.currentTarget.checked })} /> Include Other group</label>
        {#if draft.includeOther}
          <input aria-label="Other group name" value={draft.otherName} oninput={(e) => edit({ ...draft, otherName: e.currentTarget.value })} />
        {/if}
      </div>
      <p class="muted">
        {draft.includeOther ? 'Values in no group, and new values, go to the Other group.' : 'Values in no group keep their own value.'}
      </p>
    {:else}
      <div class="row">
        <label for="bin-type">Bin type</label>
        <select id="bin-type" value={draft.binType} onchange={(e) => edit({ ...draft, binType: e.currentTarget.value as BinType })}>
          <option value="size">Size of bins</option>
          <option value="count">Number of bins</option>
        </select>
      </div>
      <div class="row">
        <span class="label">Min value</span><span class="value">{info.loaded ? valueLabel(info.min) : '(not loaded)'}</span>
        <span class="label">Max value</span><span class="value">{info.loaded ? valueLabel(info.max) : '(not loaded)'}</span>
      </div>
      {#if draft.binType === 'size'}
        <div class="row">
          <label for="bin-size">Bin size</label>
          <input id="bin-size" inputmode="decimal" value={draft.binSize} oninput={(e) => edit({ ...draft, binSize: e.currentTarget.value })} />
          {#if date}
            <select aria-label="Bin size unit" value={draft.unit} onchange={(e) => edit({ ...draft, unit: e.currentTarget.value as GroupDraft['unit'] })}>
              {#each DATE_UNITS as u (u.value)}<option value={u.value}>{u.label}</option>{/each}
            </select>
          {/if}
          <button class="secondary" onclick={resetBins} disabled={info.suggestedBinSize == null} title="The size that makes about ten bins of the loaded values">Reset to default</button>
        </div>
      {:else}
        <div class="row">
          <label for="bin-count">Bin count</label>
          <input id="bin-count" inputmode="numeric" value={draft.binCount} oninput={(e) => edit({ ...draft, binCount: e.currentTarget.value })} />
        </div>
        <p class="muted">The bin size is computed from the loaded values when you choose OK{info.loaded ? '' : ' (the data is loaded first)'}.</p>
      {/if}
      <p class="muted">Each value goes to the bin that starts at the largest multiple of the bin size not above it; blanks stay blank.</p>
    {/if}
    {#if error}<p class="error" role="alert">{error}</p>{/if}
  </div>
  {#snippet footer()}
    <button class="primary" onclick={() => void submit()} aria-disabled={busy}>{busy ? 'Applying…' : 'OK'}</button>
    <button onclick={onclose}>Cancel</button>
  {/snippet}
</Modal>

<style>
  .content {
    display: flex;
    flex-direction: column;
    gap: 10px;
    font-size: 13px;
  }

  .row {
    display: flex;
    align-items: center;
    gap: 8px;
  }

  .row > label:not(.check),
  .row > .label {
    min-width: 80px;
  }

  .field-label {
    margin-left: 16px;
  }

  .field {
    font-weight: 600;
  }

  .value {
    min-width: 140px;
    font-weight: 600;
  }

  input:not([type='checkbox']),
  select:not([multiple]) {
    height: 26px;
    padding: 0 6px;
    border: 1px solid var(--color-border-strong);
    border-bottom-color: var(--color-border-accessible);
    border-radius: 2px;
    background: var(--color-pane);
    color: var(--color-text);
    font: inherit;
  }

  #group-name {
    width: 260px;
  }

  .lists {
    display: grid;
    grid-template-columns: 1fr 1fr;
    gap: 16px;
  }

  .list {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  .list select {
    width: 100%;
    border: 1px solid var(--color-border-strong);
    background: var(--color-pane);
    color: var(--color-text);
    font: inherit;
  }

  .list button {
    align-self: flex-start;
  }

  option.group {
    font-weight: 600;
  }

  button.secondary {
    height: 26px;
    padding: 0 12px;
    border: 1px solid var(--color-border-strong);
    border-radius: 2px;
    background: var(--color-pane);
    cursor: pointer;
  }

  button.secondary:disabled {
    opacity: 0.5;
    cursor: default;
  }

  input:focus-visible,
  select:focus-visible,
  button:focus-visible {
    outline: 2px solid var(--color-brand);
    outline-offset: -2px;
  }

  .check {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .muted,
  .note {
    margin: 0;
    color: var(--color-text-muted);
  }

  .error {
    margin: 0;
    color: var(--color-danger);
  }
</style>
