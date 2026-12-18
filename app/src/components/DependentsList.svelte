<script lang="ts">
  import { groupDependents, propertyLabel } from '../lib/deletion'
  import type { DependentOut } from '../lib/ops'

  // What refers to an object about to be deleted, grouped by kind (measures, calculated columns,
  // visuals, …): the delete confirmation and Manage relationships' Delete show it (M10.1).
  let { dependents, limit = 8 }: { dependents: DependentOut[]; limit?: number } = $props()

  const groups = $derived(groupDependents(dependents))
  let expanded = $state<Record<string, boolean>>({})
</script>

<div class="dependents">
  {#each groups as group (group.kind)}
    {@const shown = expanded[group.kind] ? group.items : group.items.slice(0, limit)}
    <section aria-label={`${group.label} (${group.items.length})`}>
      <h3>{group.label} <span class="count">({group.items.length})</span></h3>
      <ul>
        {#each shown as item, i (i)}
          <li><span class="location">{item.location}</span> <span class="property">{propertyLabel(item.property)}</span></li>
        {/each}
      </ul>
      {#if group.items.length > limit}
        <button class="more" onclick={() => (expanded = { ...expanded, [group.kind]: !expanded[group.kind] })}>
          {expanded[group.kind] ? 'Show fewer' : `Show all ${group.items.length}`}
        </button>
      {/if}
    </section>
  {/each}
</div>

<style>
  .dependents {
    display: flex;
    flex-direction: column;
    gap: 6px;
    max-height: 260px;
    overflow: auto;
    padding: 6px 8px;
    border: 1px solid var(--color-border);
    border-radius: 2px;
    background: var(--color-code-bg);
  }

  h3 {
    margin: 0 0 2px;
    font-size: 12px;
    font-weight: 600;
  }

  .count {
    color: var(--color-text-muted);
    font-weight: normal;
  }

  ul {
    margin: 0;
    padding-left: 18px;
  }

  li {
    font-size: 12px;
    line-height: 1.5;
    overflow-wrap: anywhere;
  }

  .property {
    color: var(--color-text-muted);
  }

  .property::before {
    content: '· ';
  }

  .more {
    margin: 2px 0 0 18px;
    padding: 0;
    border: none;
    background: none;
    color: var(--color-brand);
    font-size: 12px;
    cursor: pointer;
  }
</style>
