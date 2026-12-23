<script module lang="ts">
  import type { ColumnField, MultiField, Option } from '../lib/modeling'
  import type { FormatControl, FormatFields } from '../lib/formatString'
  import type { CalcGroupOut } from '../lib/ops'
  import type { SelectionField, SelectionKind } from '../lib/calcGroups'
  import type { SynonymField } from '../lib/synonyms'

  /** The editable properties of the selected measure, column, hierarchy or table (`model.*.update`). */
  export interface PropertyEdit {
    /** The object's id (`details.id`): the fields belong to this object. */
    id: number
    description: string | null
    /** Shown for a measure, column or hierarchy; `undefined` hides the field (tables). */
    displayFolder?: string | null
    formatString?: string | null
    /** Applies one changed field (`''` clears it); resolves an error message or `null`. */
    commit: (field: 'description' | 'displayFolder' | 'formatString', value: string) => Promise<string | null>
    /** A column's modeling properties (Column tools in Desktop); absent for measures and tables. */
    column?: ColumnPropertyEdit
    /** A measure's home table (M10.4); absent for columns and tables. */
    homeTable?: HomeTableEdit
    /** A measure's or column's Formatting controls (Format, Currency, Decimal places, …). */
    format?: FormatPropertyEdit
    /** A measure's dynamic format string expression (`formatString` is then absent). */
    formatExpression?: { value: string | null; commit: (text: string) => Promise<string | null> }
    /** A measure's KPI: the KPI dialog. */
    kpi?: { has: boolean; open: () => void }
    /** A hierarchy's name, hidden flag and levels (M10.5). */
    hierarchy?: HierarchyPropertyEdit
    /** A calculation group's precedence, selection expressions and items (M11.1). */
    calcGroup?: CalcGroupPropertyEdit
    /** The Q&A synonyms of a table, column or measure per culture (M11.8). */
    synonyms?: SynonymsPropertyEdit
  }

  /** The Synonyms fields: one per culture, each change one `model.synonyms.set` undo step. */
  export interface SynonymsPropertyEdit {
    fields: SynonymField[]
    commit: (field: SynonymField, text: string) => Promise<string | null>
  }

  /** The selected calculation group's editor: every change is one `model.calcGroup.*` / `model.calcItem.*` undo step. */
  export interface CalcGroupPropertyEdit {
    group: CalcGroupOut
    /** The item whose fields are shown (selected here, in the Model explorer or the formula bar). */
    selectedItem: string | null
    selectItem: (name: string | null) => void
    setPrecedence: (text: string) => Promise<string | null>
    setSelection: (kind: SelectionKind, field: SelectionField, text: string) => Promise<string | null>
    newItem: () => Promise<string | null>
    updateItem: (item: string, field: CalcItemField, value: string) => Promise<string | null>
    moveItem: (item: string, delta: -1 | 1) => Promise<string | null>
    deleteItem: (item: string) => Promise<string | null>
  }

  export type CalcItemField = 'name' | 'expression' | 'description' | 'formatStringDefinition'

  /** The Formatting fields of a measure or column: each change is one undo step. */
  export interface FormatPropertyEdit {
    fields: FormatFields
    commit: (control: FormatControl, value: string) => Promise<string | null>
  }

  /** The table a measure belongs to: a list of the tables that can hold it, applied on change. */
  export interface HomeTableEdit {
    value: string
    options: Option[]
    commit: (table: string) => Promise<string | null>
  }

  /** Sort by column, summarize by, data category and key of the selected column (M10.3). */
  export interface ColumnPropertyEdit {
    /** Select values (`''` = none or default); `isKey` is `'true'` or `'false'`. */
    values: Record<ColumnField, string>
    dataTypeOptions: Option[]
    dataTypeDisabledReason: string | null
    sortByOptions: Option[]
    summarizeByOptions: Option[]
    dataCategoryOptions: Option[]
    commit: (field: ColumnField, value: string) => Promise<string | null>
  }

  /** The selected hierarchy's editor: every change is one `model.hierarchy.update` undo step. */
  export interface HierarchyPropertyEdit {
    name: string
    hidden: boolean
    levels: { id: number; name: string; column: string }[]
    /** The "Add level" list: the table's columns that are not levels yet (`''` first). */
    columnOptions: Option[]
    rename: (name: string) => Promise<string | null>
    setHidden: (hidden: boolean) => Promise<string | null>
    renameLevel: (levelId: number, name: string) => Promise<string | null>
    moveLevel: (levelId: number, delta: -1 | 1) => Promise<string | null>
    removeLevel: (levelId: number) => Promise<string | null>
    addLevel: (column: string) => Promise<string | null>
  }

  /** Several fields selected in the Data pane (Ctrl/Shift+click): their shared properties. */
  export interface MultiPropertyEdit {
    /** "2 columns, 1 measure". */
    summary: string
    /** The shared value per field (`''` none), or `null` where they differ. */
    values: Record<MultiField, string | null>
    /** The format string is left out when a hierarchy is selected. */
    formatString: boolean
    /** Applies one field to every selected field as one undo step. */
    commit: (field: MultiField, value: string) => Promise<string | null>
  }
</script>

<script lang="ts">
  import { tick } from 'svelte'
  import CodeView from './CodeView.svelte'
  import { COLUMN_FIELD_LABELS } from '../lib/modeling'
  import { SELECTION_LABELS, orderedItems } from '../lib/calcGroups'
  import Icon from './Icon.svelte'
  import PropertyField from './PropertyField.svelte'
  import type { ObjectDetailsDto, ObjectKindDto } from '../lib/bindings'

  let {
    details,
    loading,
    error,
    explain = null,
    remove = null,
    edit = null,
    multi = null,
  }: {
    details: ObjectDetailsDto | null
    loading: boolean
    error: string | null
    /** "Explain with AI" for the selected measure (opt-in AI; disabled with a reason until it is on). */
    explain?: { enabled: boolean; title: string; run: () => void } | null
    /** "Delete from model" for the selected table, column, measure, hierarchy or relationship (M10.1). */
    remove?: { id: number; enabled: boolean; title: string; run: () => void } | null
    /** Editable fields of the selected object; read-only without. */
    edit?: PropertyEdit | null
    /** Several fields selected: shown instead of one object's properties. */
    multi?: MultiPropertyEdit | null
  } = $props()

  // The edited object's fields replace their read-only rows.
  const editing = $derived(edit && details && edit.id === details.id ? edit : null)
  const EDITED_LABELS = ['Format string', 'Format string expression', 'Display folder']
  const HIERARCHY_LABELS = ['Levels', 'Hidden']
  const edited = $derived(
    editing?.column
      ? [...EDITED_LABELS, ...COLUMN_FIELD_LABELS]
      : editing?.homeTable
        ? [...EDITED_LABELS, 'Home table']
        : editing?.hierarchy
          ? [...EDITED_LABELS, ...HIERARCHY_LABELS]
          : EDITED_LABELS,
  )
  const properties = $derived(editing ? (details?.properties ?? []).filter((p) => !edited.includes(p.label)) : (details?.properties ?? []))

  // A level button's refusal (move, remove) shows under the hierarchy's levels.
  let levelError = $state<{ id: number; message: string } | null>(null)
  let levelBusy = $state(false)

  async function levelAction(id: number, run: () => Promise<string | null>) {
    if (levelBusy) return
    levelBusy = true
    const message = await run()
    levelError = message ? { id, message } : null
    levelBusy = false
  }

  // A move to the first or last place disables the pressed button; keep focus on the item's other move button.
  async function moveAction(event: MouseEvent, id: number, run: () => Promise<string | null>) {
    const button = event.currentTarget as HTMLButtonElement
    await levelAction(id, run)
    await tick()
    if (button.isConnected && button.disabled) {
      const other = Array.from(button.parentElement?.querySelectorAll('button') ?? []).find((b) => b !== button && !b.disabled)
      other?.focus()
    }
  }

  // A calculation group's selection expressions (Desktop's Properties pane).
  const SELECTIONS: { kind: SelectionKind; id: string; label: string; placeholder: string }[] = [
    { kind: 'multipleOrEmptySelectionExpression', id: 'multiple-selection', label: SELECTION_LABELS.multipleOrEmptySelectionExpression, placeholder: 'DAX when several items or none are selected (empty: none)' },
    { kind: 'noSelectionExpression', id: 'no-selection', label: SELECTION_LABELS.noSelectionExpression, placeholder: 'DAX when no item is filtered (empty: none)' },
  ]

  const KIND_LABELS: Record<ObjectKindDto, string> = {
    model: 'Model',
    database: 'Database',
    table: 'Table',
    column: 'Column',
    measure: 'Measure',
    partition: 'Partition',
    hierarchy: 'Hierarchy',
    level: 'Level',
    relationship: 'Relationship',
    expression: 'Expression',
    queryGroup: 'Query group',
    role: 'Role',
    tablePermission: 'Table permission',
    culture: 'Culture',
    perspective: 'Perspective',
    function: 'Function',
    report: 'Report',
    page: 'Page',
    visual: 'Visual',
    filter: 'Filter',
  }
</script>

<section class="properties" aria-busy={loading}>
  {#if multi}
    <header class="object-header">
      <span class="kind">Multiple fields</span>
      <h3>{multi.summary}</h3>
      <span class="parent muted">A change applies to all of them as one undo step</span>
    </header>
    {#key multi.summary}
      <div class="edit" role="group" aria-label={`Edit ${multi.summary}`}>
        <PropertyField id="prop-multi-description" label="Description" value={multi.values.description} multiline placeholder={multi.values.description === null ? 'Multiple values' : 'Add a description'} oncommit={(v) => multi.commit('description', v)} />
        <PropertyField id="prop-multi-display-folder" label="Display folder" value={multi.values.displayFolder} placeholder={multi.values.displayFolder === null ? 'Multiple values' : 'None'} oncommit={(v) => multi.commit('displayFolder', v)} />
        {#if multi.formatString}
          <PropertyField id="prop-multi-format-string" label="Format string" value={multi.values.formatString} mono placeholder={multi.values.formatString === null ? 'Multiple values' : 'None'} oncommit={(v) => multi.commit('formatString', v)} />
        {/if}
        <PropertyField id="prop-multi-hidden" label={multi.values.isHidden === null ? 'Hidden (some are)' : 'Hidden'} value={multi.values.isHidden} checkbox oncommit={(v) => multi.commit('isHidden', v)} />
      </div>
    {/key}
  {:else if error}
    <p class="error-hint">{error}</p>
  {:else if !details}
    <p class="empty-hint">{loading ? 'Loading…' : 'Select a table, field, query, page, visual or filter.'}</p>
  {:else}
    <header class="object-header" class:stale={loading}>
      <span class="kind">{KIND_LABELS[details.kind]}</span>
      <h3 title={details.name}>{details.name}</h3>
      {#if details.parent}<span class="parent muted" title={details.parent}>in {details.parent}</span>{/if}
      {#if explain && details.kind === 'measure'}
        <button class="explain" disabled={!explain.enabled} onclick={explain.run} title={explain.title}>
          <Icon name="ai" size={14} />
          Explain with AI
        </button>
      {/if}
      {#if remove && remove.id === details.id}
        <button class="explain remove" disabled={!remove.enabled} onclick={remove.run} title={remove.title}>
          <Icon name="close" size={14} />
          Delete from model
        </button>
      {/if}
    </header>

    {#if editing}
      {#key editing.id}
        <div class="edit" role="group" aria-label={`Edit ${details.name}`}>
          {#if editing.hierarchy}
            {@const h = editing.hierarchy}
            <PropertyField id="prop-name" label="Name" value={h.name} oncommit={(v) => h.rename(v)} />
          {/if}
          <PropertyField id="prop-description" label="Description" value={editing.description} multiline placeholder="Add a description" oncommit={(v) => editing.commit('description', v)} />
          {#if editing.synonyms}
            {@const syn = editing.synonyms}
            {#each syn.fields as field (field.key)}
              <PropertyField id={`prop-synonyms-${field.key}`} label={field.label} value={field.value} placeholder="Q&A terms, separated by commas" disabledReason={field.disabledReason} oncommit={(v) => syn.commit(field, v)} />
            {/each}
          {/if}
          {#if editing.homeTable}
            {@const home = editing.homeTable}
            <PropertyField id="prop-home-table" label="Home table" value={home.value} options={home.options} oncommit={(v) => home.commit(v)} />
          {/if}
          {#if editing.displayFolder !== undefined}
            <PropertyField id="prop-display-folder" label="Display folder" value={editing.displayFolder} placeholder="None" oncommit={(v) => editing.commit('displayFolder', v)} />
          {/if}
          {#if editing.format}
            {@const f = editing.format}
            {@const fields = f.fields}
            <PropertyField id="prop-format-preset" label="Format" value={fields.kind} options={fields.kindOptions} oncommit={(v) => f.commit('kind', v)} />
            {#if fields.currency !== null}
              <PropertyField id="prop-format-currency" label="Currency" value={fields.currency} options={fields.currencyOptions} oncommit={(v) => f.commit('currency', v)} />
            {/if}
            {#if fields.dateTime !== null}
              <PropertyField id="prop-format-date" label="Date/time format" value={fields.dateTime} options={fields.dateTimeOptions} oncommit={(v) => f.commit('dateTime', v)} />
            {/if}
            {#if fields.decimals !== null}
              <PropertyField id="prop-format-decimals" label="Decimal places" value={fields.decimals} placeholder="Auto" oncommit={(v) => f.commit('decimals', v)} />
            {/if}
            {#if fields.thousands !== null}
              <PropertyField id="prop-format-thousands" label="Thousands separator" value={fields.thousands} checkbox oncommit={(v) => f.commit('thousands', v)} />
            {/if}
          {/if}
          {#if editing.formatString !== undefined}
            <PropertyField id="prop-format-string" label="Format string" value={editing.formatString} mono placeholder="None" oncommit={(v) => editing.commit('formatString', v)} />
          {/if}
          {#if editing.formatExpression}
            {@const fx = editing.formatExpression}
            <PropertyField id="prop-format-expression" label="Format string expression" value={fx.value} multiline mono placeholder="DAX returning the format string (empty: a static format)" oncommit={(v) => fx.commit(v)} />
          {/if}
          {#if editing.kpi}
            {@const kpi = editing.kpi}
            <div class="field kpi">
              <span class="kpi-label">KPI</span>
              <button id="prop-kpi" class="kpi-button" onclick={kpi.open} title={kpi.has ? 'Edit or remove the KPI: target, status, trend' : 'Add a KPI: a target, a status with thresholds and graphic, a trend'}>
                <Icon name="kpi" size={14} />
                {kpi.has ? 'Edit KPI…' : 'Add KPI…'}
              </button>
            </div>
          {/if}
          {#if editing.column}
            {@const column = editing.column}
            <PropertyField id="prop-data-type" label="Data type" value={column.values.dataType} options={column.dataTypeOptions} disabledReason={column.dataTypeDisabledReason} oncommit={(v) => column.commit('dataType', v)} />
            <PropertyField id="prop-hidden" label="Hidden" value={column.values.isHidden} checkbox oncommit={(v) => column.commit('isHidden', v)} />
            <PropertyField id="prop-sort-by" label="Sort by column" value={column.values.sortByColumn} options={column.sortByOptions} oncommit={(v) => column.commit('sortByColumn', v)} />
            <PropertyField id="prop-summarize-by" label="Summarize by" value={column.values.summarizeBy} options={column.summarizeByOptions} oncommit={(v) => column.commit('summarizeBy', v)} />
            <PropertyField id="prop-data-category" label="Data category" value={column.values.dataCategory} options={column.dataCategoryOptions} oncommit={(v) => column.commit('dataCategory', v)} />
            <PropertyField id="prop-is-key" label="Key column" value={column.values.isKey} checkbox oncommit={(v) => column.commit('isKey', v)} />
          {/if}
          {#if editing.hierarchy}
            {@const h = editing.hierarchy}
            <PropertyField id="prop-hidden" label="Hidden" value={String(h.hidden)} checkbox oncommit={(v) => h.setHidden(v === 'true')} />
            <fieldset class="levels" aria-busy={levelBusy}>
              <legend>Levels</legend>
              <ol>
                {#each h.levels as level, i (level.id)}
                  <li>
                    <div class="level-name">
                      <PropertyField id={`prop-level-${level.id}`} label={`Level ${i + 1} · column ${level.column}`} value={level.name} oncommit={(v) => h.renameLevel(level.id, v)} />
                    </div>
                    <div class="level-actions">
                      <button disabled={i === 0 || levelBusy} title="Move up" aria-label={`Move ${level.name} up`} onclick={() => void levelAction(editing.id, () => h.moveLevel(level.id, -1))}><Icon name="chevronUp" size={14} /></button>
                      <button disabled={i === h.levels.length - 1 || levelBusy} title="Move down" aria-label={`Move ${level.name} down`} onclick={() => void levelAction(editing.id, () => h.moveLevel(level.id, 1))}><Icon name="chevronDown" size={14} /></button>
                      <button disabled={levelBusy} title={h.levels.length === 1 ? 'Remove from hierarchy (deletes the hierarchy: it has no other level)' : 'Remove from hierarchy'} aria-label={`Remove ${level.name} from the hierarchy`} onclick={() => void levelAction(editing.id, () => h.removeLevel(level.id))}><Icon name="close" size={14} /></button>
                    </div>
                  </li>
                {/each}
              </ol>
              {#key h.levels.length}
                <PropertyField id="prop-add-level" label="Add level" value="" options={h.columnOptions} disabledReason={h.columnOptions.length > 1 ? null : 'Every column of the table is a level already.'} oncommit={(v) => h.addLevel(v)} />
              {/key}
              {#if levelError && levelError.id === editing.id}<p class="error" role="alert">{levelError.message}</p>{/if}
            </fieldset>
          {/if}
          {#if editing.calcGroup}
            {@const cg = editing.calcGroup}
            {@const g = cg.group}
            <PropertyField id="prop-precedence" label="Precedence" value={String(g.precedence)} oncommit={(v) => cg.setPrecedence(v)} />
            {#each SELECTIONS as s (s.kind)}
              {@const current = g[s.kind] ?? null}
              <PropertyField id={`prop-${s.id}`} label={s.label} value={current?.expression ?? null} multiline mono placeholder={s.placeholder} oncommit={(v) => cg.setSelection(s.kind, 'expression', v)} />
              {#if current}
                <PropertyField id={`prop-${s.id}-format`} label={`${s.label}: format string expression`} value={current.formatStringDefinition ?? null} multiline mono placeholder="DAX returning the format string (empty: the measure's)" oncommit={(v) => cg.setSelection(s.kind, 'formatStringDefinition', v)} />
              {/if}
            {/each}
            <fieldset class="levels" aria-busy={levelBusy}>
              <legend>Calculation items</legend>
              <ol aria-label={`Calculation items of ${g.name}`}>
                {#each orderedItems(g.items) as item, i (item.name)}
                  {@const open = cg.selectedItem === item.name}
                  <li class="item-row" class:selected-item={open}>
                    <button class="item-name" aria-expanded={open} aria-controls={open ? `prop-item-${i}-fields` : undefined} title={open ? `Hide the properties of ${item.name}` : `Show the properties of ${item.name}; its expression is in the formula bar`} onclick={() => cg.selectItem(open ? null : item.name)}>
                      <Icon name={open ? 'chevronDown' : 'chevron'} size={10} />
                      <span>{item.name}</span>
                    </button>
                    <div class="level-actions">
                      <button disabled={i === 0} title="Move up" aria-label={`Move ${item.name} up`} onclick={(e) => void moveAction(e, editing.id, () => cg.moveItem(item.name, -1))}><Icon name="chevronUp" size={14} /></button>
                      <button disabled={i === g.items.length - 1} title="Move down" aria-label={`Move ${item.name} down`} onclick={(e) => void moveAction(e, editing.id, () => cg.moveItem(item.name, 1))}><Icon name="chevronDown" size={14} /></button>
                      <button title="Delete the calculation item" aria-label={`Delete ${item.name}`} onclick={() => void levelAction(editing.id, () => cg.deleteItem(item.name))}><Icon name="close" size={14} /></button>
                    </div>
                  </li>
                  {#if open}
                    <li class="item-fields">
                      <div class="item-field-list" id={`prop-item-${i}-fields`} role="group" aria-label={`Properties of ${item.name}`}>
                        <PropertyField id="prop-item-name" label="Name" value={item.name} oncommit={(v) => cg.updateItem(item.name, 'name', v)} />
                        <PropertyField id="prop-item-expression" label="Expression" value={item.expression} multiline mono oncommit={(v) => cg.updateItem(item.name, 'expression', v)} />
                        <PropertyField id="prop-item-format" label="Format string expression" value={item.formatStringDefinition ?? null} multiline mono placeholder="DAX returning the format string (empty: the measure's)" oncommit={(v) => cg.updateItem(item.name, 'formatStringDefinition', v)} />
                        <PropertyField id="prop-item-description" label="Description" value={item.description ?? null} multiline placeholder="Add a description" oncommit={(v) => cg.updateItem(item.name, 'description', v)} />
                      </div>
                    </li>
                  {/if}
                {/each}
              </ol>
              <button class="explain new-item" title="Add a calculation item returning SELECTEDMEASURE(); write its expression in the formula bar" onclick={() => void levelAction(editing.id, () => cg.newItem())}>
                <Icon name="add" size={14} />
                New calculation item
              </button>
              {#if levelError && levelError.id === editing.id}<p class="error" role="alert">{levelError.message}</p>{/if}
            </fieldset>
          {/if}
        </div>
      {/key}
    {:else if details.description}
      <p class="description">{details.description}</p>
    {/if}

    {#if properties.length > 0}
      <dl class="props">
        {#each properties as p, i (i)}
          <dt>{p.label}</dt>
          <dd class:mono={p.mono} title={p.tooltip ?? undefined}>{p.value}</dd>
        {/each}
      </dl>
    {/if}

    {#each details.code as block, i (i)}
      <div class="code-block">
        <CodeView text={block.text} language={block.language} label={block.label} compact />
      </div>
    {/each}

    {#if details.annotations.length > 0}
      <details class="section">
        <summary>Annotations ({details.annotations.length})</summary>
        <dl class="props">
          {#each details.annotations as a, i (i)}
            <dt class="mono">{a.label}</dt>
            <dd class="mono">{a.value}</dd>
          {/each}
        </dl>
      </details>
    {/if}

    {#if details.extra.length > 0}
      <details class="section">
        <summary title="Properties DashCraft does not model yet; kept for lossless round-tripping">Other properties ({details.extra.length})</summary>
        <dl class="props">
          {#each details.extra as a, i (i)}
            <dt class="mono">{a.label}</dt>
            <dd class="mono">{a.value}</dd>
          {/each}
        </dl>
      </details>
    {/if}

    {#if details.origin}
      <p class="origin" title="Source file in the opened folder or archive">
        <span class="muted">Source</span>
        <code>{details.origin}</code>
      </p>
    {/if}
  {/if}
</section>

<style>
  .properties {
    height: 100%;
    overflow: auto;
    padding-bottom: 16px;
  }

  .object-header {
    padding: 0 12px 8px;
    border-bottom: 1px solid var(--color-border);
  }

  .object-header.stale {
    opacity: 0.6;
  }

  .kind {
    font-size: 11px;
    font-weight: 600;
    letter-spacing: 0.04em;
    text-transform: uppercase;
    color: var(--color-brand);
  }

  h3 {
    margin: 2px 0 0;
    font-size: 15px;
    overflow-wrap: anywhere;
  }

  .parent {
    display: block;
    font-size: 12px;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .explain {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    margin-top: 6px;
    padding: 2px 9px;
    border: 1px solid var(--color-border-strong);
    border-radius: 3px;
    background: var(--color-pane);
    font-size: 12px;
    cursor: pointer;
  }

  .explain:hover:not(:disabled) {
    background: var(--color-hover);
  }

  .explain:disabled {
    color: var(--color-text-disabled);
    cursor: default;
  }

  .explain + .remove {
    margin-left: 6px;
  }

  .edit {
    display: flex;
    flex-direction: column;
    gap: 8px;
    padding: 10px 12px 2px;
  }

  .levels {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0;
    padding: 6px 8px 8px;
    border: 1px solid var(--color-border);
    border-radius: 3px;
  }

  .levels legend {
    padding: 0 4px;
    color: var(--color-text-muted);
    font-size: 12px;
  }

  .levels ol {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .levels li {
    display: flex;
    align-items: flex-end;
    gap: 4px;
  }

  .level-name {
    flex: 1;
    min-width: 0;
  }

  .level-actions {
    display: flex;
    flex: none;
    gap: 2px;
    padding-bottom: 3px;
  }

  .level-actions button {
    display: grid;
    place-items: center;
    width: 24px;
    height: 24px;
    padding: 0;
    border: 1px solid var(--color-border-strong);
    border-radius: 2px;
    background: var(--color-pane);
    color: var(--color-text);
    cursor: pointer;
  }

  .level-actions button:hover:not(:disabled) {
    background: var(--color-hover);
  }

  .level-actions button:disabled {
    color: var(--color-text-disabled);
    cursor: default;
  }

  .levels .error {
    margin: 0;
    color: var(--color-danger);
    font-size: 12px;
  }

  .item-row .item-name {
    display: flex;
    flex: 1;
    align-items: center;
    gap: 6px;
    min-width: 0;
    height: 26px;
    padding: 0 6px;
    border: none;
    border-radius: 2px;
    background: transparent;
    color: var(--color-text);
    font-size: 13px;
    text-align: left;
    cursor: pointer;
  }

  .item-row .item-name span {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .levels li.item-row {
    align-items: center;
  }

  .item-row .item-name:hover {
    background: var(--color-hover);
  }

  .item-row.selected-item .item-name {
    background: var(--color-selected);
  }

  .levels li.item-fields {
    flex-direction: column;
    align-items: stretch;
    padding: 0 0 6px 16px;
  }

  .item-field-list {
    display: flex;
    flex-direction: column;
    gap: 6px;
  }

  .new-item {
    align-self: flex-start;
  }

  .description {
    margin: 8px 12px 0;
    color: var(--color-text-muted);
    white-space: pre-wrap;
  }

  .props {
    display: grid;
    grid-template-columns: minmax(80px, max-content) 1fr;
    gap: 5px 12px;
    margin: 0;
    padding: 10px 12px;
  }

  dt {
    color: var(--color-text-muted);
    overflow-wrap: anywhere;
  }

  dd {
    margin: 0;
    min-width: 0;
    overflow-wrap: anywhere;
    white-space: pre-wrap;
  }

  dd[title] {
    text-decoration: underline dotted var(--color-text-subtle);
    text-underline-offset: 3px;
    cursor: help;
  }

  .mono {
    font-family: var(--font-mono);
    font-size: 12px;
  }

  .code-block {
    margin: 0 12px 10px;
  }

  .section {
    margin: 0 12px 6px;
    border-top: 1px solid var(--color-border);
  }

  .section summary {
    padding: 6px 0;
    color: var(--color-text-muted);
    cursor: pointer;
  }

  .section .props {
    padding: 0 0 8px;
  }

  .origin {
    display: flex;
    flex-direction: column;
    gap: 2px;
    margin: 6px 12px 0;
    padding-top: 8px;
    border-top: 1px solid var(--color-border);
    font-size: 12px;
  }

  .origin code {
    overflow-wrap: anywhere;
  }

  .error-hint {
    margin: 12px;
    color: var(--color-danger);
  }
</style>
