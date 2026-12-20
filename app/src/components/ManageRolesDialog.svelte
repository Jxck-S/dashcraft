<script lang="ts">
  import { untrack } from 'svelte'
  import Icon from './Icon.svelte'
  import Modal from './Modal.svelte'
  import type { TableDto } from '../lib/bindings'
  import { ops, type ObjectPermissionParam, type RoleEditOut, type RuleJoin, type RuleOperator, type SecurityRoleOut } from '../lib/ops'
  import { OPERATORS, arity, filterOf, formatMembers, membersChanged, parseMembers, roleNameError, ruleParams, valuePlaceholder, type RuleDraft } from '../lib/roles'
  import { plural } from '../lib/format'
  import { keepRadio, sameSelection } from '../lib/focus'
  import { OBJECT_PERMISSIONS, columnAccess, objectPermissionMessage, objectPermissionParams, securedCount, tableAccess } from '../lib/ols'

  // Modeling → Manage roles: Power BI Desktop's "Manage security roles" dialog (M11.4). Roles on
  // the left (New, Delete), the model's tables in the middle (a filter icon marks the filtered
  // ones) and, on the right, the selected role's name, description and members (as text; members
  // are usually assigned in the Power BI service) and the selected table's row filter, built from
  // simple rules or typed as DAX. Every change applies at once through `security.role.*` as one
  // undo step; an active View as follows it without a refresh. A filter whose DAX does not parse
  // is kept, with a warning. Under the filter, object-level security (M11.5) hides the selected
  // table or some of its columns from the role's users (`metadataPermission: none`).
  let {
    docId,
    roles,
    tables,
    onclose,
    onchanged,
  }: {
    docId: string
    roles: SecurityRoleOut[]
    tables: TableDto[]
    onclose: () => void
    /** A role edit applied (one undo step): show `message` and reload the views. */
    onchanged: (result: RoleEditOut, message: string) => void
  } = $props()

  type Mode = 'rules' | 'dax'

  const same = (a: string, b: string) => a.toLowerCase() === b.toLowerCase()

  let selected = $state<string | null>(untrack(() => roles[0]?.name ?? null))
  let table = $state<string | null>(untrack(() => tables[0]?.name ?? null))
  /** The role as the last edit returned it (the `roles` prop catches up after the views reload). */
  let latest = $state<SecurityRoleOut | null>(null)
  let nameText = $state('')
  let descriptionText = $state('')
  let membersText = $state('')
  let mode = $state<Mode>('rules')
  let daxText = $state('')
  let drafts = $state<RuleDraft[]>([])
  let join = $state<RuleJoin>('and')
  let confirmDelete = $state(false)
  let busy = $state(false)
  let error = $state<string | null>(null)
  let warnings = $state<string[]>([])
  let done = $state('')
  let newButton = $state<HTMLButtonElement | null>(null)

  const role = $derived.by(() => {
    if (selected === null) return null
    if (latest && same(latest.name, selected)) return latest
    return roles.find((r) => same(r.name, selected ?? '')) ?? null
  })
  const tableDto = $derived(tables.find((t) => t.name === table) ?? null)
  const columns = $derived((tableDto?.columns ?? []).filter((c) => c.kind !== 'rowNumber').map((c) => ({ name: c.name, dataType: c.dataType })))
  const currentFilter = $derived(table ? filterOf(role, table) : '')
  const nameProblem = $derived(role ? roleNameError(nameText, roles, role.name) : null)
  const membersDirty = $derived(role ? membersChanged(membersText, role.memberNames ?? []) : false)

  // The first role and table start selected.
  untrack(() => selectRole(selected))

  function newDraft(): RuleDraft {
    return { column: columns[0]?.name ?? '', operator: 'equals', value: '' }
  }

  /** Loads the filter editor for the selected role and table. */
  function loadFilter() {
    daxText = currentFilter
    drafts = [newDraft()]
    join = 'and'
    mode = currentFilter.trim() !== '' ? 'dax' : 'rules'
  }

  /** A role radio changed: while an edit applies, the role it started on stays selected. */
  function pickRole(input: HTMLInputElement, name: string) {
    if (busy) keepRadio(input, role?.name ?? null)
    else selectRole(name)
  }

  function pickTable(input: HTMLInputElement, name: string) {
    if (busy) keepRadio(input, table)
    else selectTable(name)
  }

  function selectRole(name: string | null) {
    selected = name
    latest = null
    confirmDelete = false
    const r = roles.find((x) => same(x.name, name ?? ''))
    nameText = r?.name ?? ''
    descriptionText = r?.description ?? ''
    membersText = formatMembers(r?.memberNames ?? [])
    error = null
    warnings = []
    loadFilter()
  }

  function selectTable(name: string) {
    table = name
    error = null
    warnings = []
    loadFilter()
  }

  /** Runs one `security.role.*` edit; on success the dialog shows the role it returns. */
  async function edit(run: () => ReturnType<typeof ops.securityRoleUpdate>, message: (out: RoleEditOut) => string): Promise<RoleEditOut | null> {
    if (busy) return null
    busy = true
    error = null
    done = ''
    const start = selected
    const result = await run()
    busy = false
    if (!result.ok) {
      error = result.error
      return null
    }
    const out = result.value
    warnings = out.warnings ?? []
    // Follows the returned role (a new or renamed one) only when the selection is the one the edit started on.
    if (out.role && sameSelection(start, selected)) {
      latest = out.role
      selected = out.role.name
    }
    done = out.changed ? message(out) : 'Nothing changed'
    if (out.changed) onchanged(out, done)
    return out
  }

  async function create() {
    const out = await edit(() => ops.securityRoleCreate({ docId }), (o) => `New role '${o.role?.name ?? ''}'`)
    if (out?.role && sameSelection(selected, out.role.name)) {
      const r = out.role
      nameText = r.name
      descriptionText = ''
      membersText = ''
      loadFilter()
      queueMicrotask(() => document.getElementById('role-name')?.focus())
    }
  }

  async function rename() {
    if (!role || nameText.trim() === role.name) return
    if (nameProblem) {
      error = nameProblem
      return
    }
    const from = role.name
    const out = await edit(() => ops.securityRoleUpdate({ docId, role: from, name: nameText.trim() }), (o) => `Renamed role '${from}' to '${o.role?.name ?? ''}'`)
    if (out?.role && sameSelection(selected, out.role.name)) nameText = out.role.name
  }

  async function describe() {
    if (!role || descriptionText.trim() === (role.description ?? '')) return
    const name = role.name
    await edit(() => ops.securityRoleUpdate({ docId, role: name, description: descriptionText.trim() || null }), () => `Edited the description of role '${name}'`)
  }

  async function applyMembers() {
    if (!role || !membersDirty) return
    const name = role.name
    const members = parseMembers(membersText)
    const out = await edit(() => ops.securityRoleUpdate({ docId, role: name, members }), () => `Role '${name}' has ${plural(members.length, 'member')}`)
    if (out?.role && sameSelection(selected, out.role.name)) membersText = formatMembers(out.role.memberNames ?? [])
  }

  async function remove() {
    if (!role) return
    const name = role.name
    const out = await edit(() => ops.securityRoleDelete({ docId, role: name }), () => `Deleted role '${name}'`)
    if (!out) return
    const rest = roles.filter((r) => !same(r.name, name))
    selectRole(rest[0]?.name ?? null)
    queueMicrotask(() => newButton?.focus())
  }

  async function applyFilter() {
    if (!role || !table) return
    const name = role.name
    const t = table
    let params: Parameters<typeof ops.securityRoleSetTablePermission>[0]
    if (mode === 'rules') {
      const built = ruleParams(drafts, columns)
      if ('error' in built) {
        error = built.error
        return
      }
      params = { docId, role: name, table: t, rules: built.rules, ruleJoin: join }
    } else params = { docId, role: name, table: t, filterExpression: daxText.trim() === '' ? null : daxText }
    const out = await edit(() => ops.securityRoleSetTablePermission(params), (o) => (filterOf(o.role, t) ? `Set the filter of role '${name}' on '${t}'` : `Cleared the filter of role '${name}' on '${t}'`))
    if (out?.role && sameSelection(selected, out.role.name) && table === t) daxText = filterOf(out.role, t)
  }

  /** Sets the role's object-level security on the selected table (`column` null) or one of its columns. */
  async function setAccess(select: HTMLSelectElement, column: string | null) {
    if (!role || !table) return
    const name = role.name
    const t = table
    const before = column === null ? tableAccess(role, t) : columnAccess(role, t, column)
    const value = select.value as ObjectPermissionParam
    const out = await edit(() => ops.securityRoleSetObjectPermission(objectPermissionParams(docId, name, t, column, value)), () => objectPermissionMessage(name, t, column, value))
    // A refused change (an edit in flight, an engine error) leaves the select showing the stored access.
    if (!out) select.value = before
  }

  async function clearFilter() {
    if (!role || !table || currentFilter === '') return
    const name = role.name
    const t = table
    const out = await edit(() => ops.securityRoleSetTablePermission({ docId, role: name, table: t, filterExpression: null }), () => `Cleared the filter of role '${name}' on '${t}'`)
    if (out && sameSelection(selected, out.role?.name ?? name) && table === t) loadFilter()
  }

  function setDraft(i: number, patch: Partial<RuleDraft>) {
    drafts = drafts.map((d, j) => (j === i ? { ...d, ...patch } : d))
    error = null
  }

  function enter(event: KeyboardEvent, run: () => void) {
    if (event.key === 'Enter') {
      event.preventDefault()
      run()
    }
  }
</script>

<Modal title="Manage roles" width={980} {onclose}>
  <p class="muted intro">
    Roles limit the rows their members see: a table's DAX filter keeps the rows for which it is TRUE, and the filter follows the model's relationships. Each change
    can be undone. Use Modeling → View as to test a role.
  </p>
  <div class="columns" aria-busy={busy}>
    <section class="pane" aria-labelledby="roles-heading">
      <h3 id="roles-heading">Roles</h3>
      {#if roles.length === 0 && !latest}
        <p class="muted small empty">The model has no roles. Create one with New.</p>
      {:else}
        <div class="list" role="radiogroup" aria-labelledby="roles-heading">
          {#each roles as r (r.name)}
            <label class="item" class:selected={role?.name === r.name}>
              <input type="radio" name="role" value={r.name} checked={role?.name === r.name} onchange={(e) => pickRole(e.currentTarget, r.name)} />
              <span class="name">{r.name}</span>
              {#if r.tablePermissions.some((p) => p.filterExpression)}
                <span class="muted small">{plural(r.tablePermissions.filter((p) => p.filterExpression).length, 'filter')}</span>
              {/if}
            </label>
          {/each}
        </div>
      {/if}
      <div class="actions">
        <button bind:this={newButton} onclick={() => void create()} title="Create a role (Untitled)"><Icon name="add" size={14} /> New</button>
        <button onclick={() => (confirmDelete = true)} disabled={!role} title={role ? `Delete role '${role.name}'` : 'Select a role first'}>Delete</button>
      </div>
      {#if confirmDelete && role}
        <div class="confirm" role="group" aria-label="Confirm delete">
          <p class="small">Delete role '{role.name}'? You can undo it.</p>
          <button class="danger" onclick={() => void remove()}>Delete role</button>
          <button onclick={() => (confirmDelete = false)}>Keep it</button>
        </div>
      {/if}
    </section>

    <section class="pane" aria-labelledby="tables-heading">
      <h3 id="tables-heading">Tables</h3>
      <div class="list" role="radiogroup" aria-labelledby="tables-heading">
        {#each tables as t (t.id)}
          {@const filtered = filterOf(role, t.name) !== ''}
          <label class="item" class:selected={table === t.name} title={filtered ? filterOf(role, t.name) : undefined}>
            <input type="radio" name="role-table" value={t.name} checked={table === t.name} onchange={(e) => pickTable(e.currentTarget, t.name)} disabled={!role} />
            <span class="name">{t.name}</span>
            {#if filtered}
              <span class="tag" role="img" aria-label="Filtered"><Icon name="filter" size={12} /></span>
            {/if}
            {#if securedCount(role, t.name) > 0}
              <span class="tag" role="img" aria-label="Object security" title="Hides objects (object-level security)"><Icon name="hidden" size={12} /></span>
            {/if}
          </label>
        {/each}
      </div>
    </section>

    <section class="pane detail" aria-label="Role details">
      {#if !role}
        <p class="muted small empty">Select or create a role.</p>
      {:else}
        <div class="fields">
          <label for="role-name">Role name</label>
          <input
            id="role-name"
            type="text"
            bind:value={nameText}
            onkeydown={(e) => enter(e, () => void rename())}
            onchange={() => void rename()}
            aria-invalid={nameProblem !== null}
            aria-describedby={nameProblem ? 'role-name-error' : undefined}
            spellcheck="false"
            autocomplete="off"
          />
          {#if nameProblem}<p id="role-name-error" class="error small">{nameProblem}</p>{/if}
          <label for="role-description">Description</label>
          <input id="role-description" type="text" bind:value={descriptionText} onkeydown={(e) => enter(e, () => void describe())} onchange={() => void describe()} />
          <label for="role-members">Members <span class="muted">(one per line; usually assigned in the Power BI service)</span></label>
          <textarea id="role-members" rows="3" bind:value={membersText} spellcheck="false" placeholder="someone@contoso.com"></textarea>
          <div class="row-end">
            <button onclick={() => void applyMembers()} disabled={!membersDirty}>Apply members</button>
          </div>
        </div>

        {#if table}
          <fieldset class="filter">
            <legend>Filter data: {table}</legend>
            <div class="modes" role="radiogroup" aria-label="Filter editor">
              <label class="check"><input type="radio" name="filter-mode" value="rules" checked={mode === 'rules'} onchange={() => (mode = 'rules')} /> Rules</label>
              <label class="check"><input type="radio" name="filter-mode" value="dax" checked={mode === 'dax'} onchange={() => (mode = 'dax')} /> DAX editor</label>
            </div>
            <p class="current small">
              Current filter:
              {#if currentFilter}<code class="mono" title={currentFilter}>{currentFilter}</code>{:else}<span class="muted">none (every row is visible)</span>{/if}
            </p>
            {#if mode === 'rules'}
              <p class="muted small">Rows that meet the rules are visible. Applying replaces the current filter; switch to the DAX editor to see or refine the result.</p>
              <ol class="rules" aria-label="Rules">
                {#each drafts as d, i (i)}
                  <li class="rule">
                    {#if i > 0}
                      <span class="join small">{join === 'and' ? 'And' : 'Or'}</span>
                    {/if}
                    <select aria-label={`Column of rule ${i + 1}`} value={d.column} onchange={(e) => setDraft(i, { column: e.currentTarget.value })}>
                      {#each columns as c (c.name)}<option value={c.name}>{c.name}</option>{/each}
                    </select>
                    <select aria-label={`Condition of rule ${i + 1}`} value={d.operator} onchange={(e) => setDraft(i, { operator: e.currentTarget.value as RuleOperator })}>
                      {#each OPERATORS as o (o.value)}<option value={o.value}>{o.label}</option>{/each}
                    </select>
                    {#if arity(d.operator) !== 0}
                      <input
                        type="text"
                        aria-label={`Value of rule ${i + 1}`}
                        value={d.value}
                        oninput={(e) => setDraft(i, { value: e.currentTarget.value })}
                        onkeydown={(e) => enter(e, () => void applyFilter())}
                        placeholder={valuePlaceholder(d.operator, columns.find((c) => c.name === d.column)?.dataType)}
                      />
                    {/if}
                    <button class="icon" aria-label={`Remove rule ${i + 1}`} title="Remove the rule" onclick={() => (drafts = drafts.filter((_, j) => j !== i))} disabled={drafts.length === 1}>×</button>
                  </li>
                {/each}
              </ol>
              <div class="row">
                <button onclick={() => (drafts = [...drafts, newDraft()])} disabled={columns.length === 0}><Icon name="add" size={14} /> Add rule</button>
                {#if drafts.length > 1}
                  <label for="rule-join">Combine with</label>
                  <select id="rule-join" bind:value={join}>
                    <option value="and">And (every rule)</option>
                    <option value="or">Or (any rule)</option>
                  </select>
                {/if}
              </div>
            {:else}
              <label for="role-dax">DAX filter expression <span class="muted">(TRUE keeps the row; empty clears the filter)</span></label>
              <textarea
                id="role-dax"
                class="mono"
                rows="4"
                bind:value={daxText}
                onkeydown={(e) => {
                  if (e.key === 'Enter' && e.ctrlKey) {
                    e.preventDefault()
                    void applyFilter()
                  }
                }}
                spellcheck="false"
                placeholder={`[Region] = "West"`}
              ></textarea>
            {/if}
            <div class="row-end">
              <button onclick={() => void clearFilter()} disabled={currentFilter === ''}>Clear filter</button>
              <button class="primary" onclick={() => void applyFilter()} disabled={(mode === 'rules' && columns.length === 0)}>Apply filter</button>
            </div>
          </fieldset>

          <fieldset class="filter objects">
            <legend>Object security: {table}</legend>
            <p class="muted small">None hides the table or column from the role's members, as if it did not exist: queries and measures that use it fail. Test it with View as.</p>
            <div class="access" role="group" aria-label={`Object security of ${table}`}>
              <label for="ols-table">Table '{table}'</label>
              <select id="ols-table" value={tableAccess(role, table)} onchange={(e) => void setAccess(e.currentTarget, null)}>
                {#each OBJECT_PERMISSIONS as o (o.value)}<option value={o.value}>{o.label}</option>{/each}
              </select>
              {#each columns as c, i (c.name)}
                <label for={`ols-column-${i}`}>{c.name}</label>
                <select
                  id={`ols-column-${i}`}
                  value={columnAccess(role, table, c.name)}
                  onchange={(e) => void setAccess(e.currentTarget, c.name)}
                  disabled={tableAccess(role, table) === 'none'}
                  title={tableAccess(role, table) === 'none' ? 'The whole table is hidden' : undefined}
                >
                  {#each OBJECT_PERMISSIONS as o (o.value)}<option value={o.value}>{o.label}</option>{/each}
                </select>
              {/each}
            </div>
          </fieldset>
        {/if}
      {/if}
    </section>
  </div>
  {#if error}
    <p class="error" role="alert">{error}</p>
  {/if}
  {#each warnings as w, i (i)}
    <p class="note small" role="note"><Icon name="warning" size={14} /> {w}</p>
  {/each}
  <p class="status small" role="status">{done}</p>
  {#snippet footer()}
    <span class="spacer"></span>
    <button class="primary" onclick={onclose}>Close</button>
  {/snippet}
</Modal>

<style>
  .intro {
    margin: 0 0 10px;
    font-size: 12px;
  }

  .columns {
    display: grid;
    grid-template-columns: 200px 200px 1fr;
    gap: 12px;
    min-height: 360px;
  }

  .pane {
    display: flex;
    flex-direction: column;
    gap: 6px;
    min-width: 0;
  }

  h3 {
    margin: 0;
    font-size: 13px;
    font-weight: 600;
  }

  .list {
    flex: 1;
    max-height: 340px;
    padding: 2px 0;
    overflow: auto;
    border: 1px solid var(--color-border);
    border-radius: 2px;
  }

  .item {
    display: flex;
    align-items: center;
    gap: 6px;
    padding: 4px 8px;
    font-size: 13px;
    cursor: pointer;
  }

  .item:hover {
    background: var(--color-hover);
  }

  .item.selected {
    background: var(--color-selected);
  }

  .item .name {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .tag {
    display: inline-flex;
    color: var(--color-brand);
  }

  .actions,
  .row,
  .row-end {
    display: flex;
    align-items: center;
    gap: 6px;
  }

  .row-end {
    justify-content: flex-end;
  }

  .confirm {
    padding: 6px 8px;
    border: 1px solid var(--color-border);
    border-radius: 2px;
  }

  .confirm p {
    margin: 0 0 6px;
  }

  .fields {
    display: flex;
    flex-direction: column;
    gap: 4px;
  }

  label {
    color: var(--color-text-muted);
    font-size: 12px;
  }

  /* A 24 px row keeps each radio button clear of its neighbours (WCAG 2.5.8). */
  label.check {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    min-height: 24px;
    color: var(--color-text);
    font-size: 13px;
  }

  input[type='text'],
  textarea,
  select {
    padding: 4px 6px;
    border: 1px solid var(--color-border-strong);
    border-bottom-color: var(--color-border-accessible);
    border-radius: 2px;
    background: var(--color-pane);
    color: var(--color-text);
    font: inherit;
    font-size: 13px;
  }

  textarea {
    resize: vertical;
  }

  input:focus-visible,
  textarea:focus-visible,
  select:focus-visible,
  button:focus-visible {
    outline: 2px solid var(--color-brand);
  }

  input[aria-invalid='true'] {
    border-color: var(--color-danger);
  }

  fieldset.filter {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 8px 0 0;
    padding: 8px 10px 10px;
    border: 1px solid var(--color-border);
    border-radius: 4px;
  }

  .access {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 160px;
    align-items: center;
    gap: 4px 8px;
    max-height: 180px;
    overflow: auto;
  }

  .access label {
    overflow: hidden;
    color: var(--color-text);
    font-size: 13px;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  legend {
    padding: 0 4px;
    font-weight: 600;
  }

  .modes {
    display: flex;
    gap: 14px;
  }

  .current {
    margin: 0;
    overflow-wrap: anywhere;
  }

  .rules {
    display: flex;
    flex-direction: column;
    gap: 6px;
    margin: 0;
    padding: 0;
    list-style: none;
  }

  .rule {
    display: grid;
    grid-template-columns: 34px minmax(0, 1fr) minmax(0, 1fr) minmax(0, 1fr) 28px;
    align-items: center;
    gap: 6px;
  }

  .rule .join {
    grid-column: 1;
    color: var(--color-text-muted);
  }

  .rule > select:first-of-type {
    grid-column: 2;
  }

  .rule > button {
    grid-column: 5;
  }

  .mono {
    font-family: var(--font-mono, Consolas, monospace);
  }

  .small {
    font-size: 12px;
  }

  .muted {
    color: var(--color-text-muted);
  }

  .empty {
    margin: 4px 0;
  }

  .error {
    margin: 8px 0 0;
    color: var(--color-danger);
  }

  .note {
    display: flex;
    align-items: center;
    gap: 6px;
    margin: 6px 0 0;
  }

  .status {
    min-height: 1em;
    margin: 6px 0 0;
  }

  .spacer {
    flex: 1;
  }

  button {
    display: inline-flex;
    align-items: center;
    gap: 4px;
    height: 28px;
    padding: 0 12px;
    border: 1px solid var(--color-border-strong);
    border-radius: 4px;
    background: var(--color-pane);
    color: var(--color-text);
    cursor: pointer;
  }

  button:disabled {
    color: var(--color-text-disabled);
    cursor: default;
  }

  button.icon {
    justify-content: center;
    width: 28px;
    padding: 0;
  }

  button.primary {
    border-color: var(--color-brand);
    background: var(--color-brand);
    color: #fff;
  }

  button.primary:disabled {
    opacity: 0.6;
  }

  /* Outside the button: a brand ring on a brand fill would not show. */
  button.primary:focus-visible {
    outline-offset: 2px;
  }

  button.danger {
    border-color: var(--color-danger);
    color: var(--color-danger);
  }
</style>
