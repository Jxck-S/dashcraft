<script lang="ts">
  import DependentsList from './DependentsList.svelte'
  import Modal from './Modal.svelte'
  import { deleteQuestion, deleteTitle, dependentsHeading, removedHeading, type DeletionCheck } from '../lib/deletion'

  // The shared delete confirmation (M10.1): the Data pane, the Table view's column menu, the Model
  // view and the Properties pane ask here before a table, column, measure, hierarchy or
  // relationship is deleted. It lists what goes with the object and what refers to it and breaks
  // (the dry run's answer); Delete applies the delete as one undo step, Cancel or Esc keeps it.
  let { check, ondelete, oncancel }: { check: DeletionCheck; ondelete: () => void; oncancel: () => void } = $props()

  const removed = $derived(removedHeading(check))
</script>

<Modal title={deleteTitle(check.kind)} width={520} onclose={oncancel}>
  <p class="question">{deleteQuestion(check)}</p>
  {#if removed}
    <p>{removed}</p>
    <ul class="removed">
      {#each check.removed as item, i (i)}<li>{item}</li>{/each}
    </ul>
  {/if}
  <p class="heading" class:breaks={check.dependents.length > 0}>{dependentsHeading(check)}</p>
  {#if check.dependents.length > 0}
    <DependentsList dependents={check.dependents} />
  {/if}
  {#each check.warnings as warning, i (i)}<p class="note">Note: {warning}</p>{/each}
  {#snippet footer()}
    <button class="primary" onclick={ondelete}>Delete</button>
    <button onclick={oncancel}>Cancel</button>
  {/snippet}
</Modal>

<style>
  p {
    margin: 6px 0;
  }

  .question {
    margin-top: 0;
  }

  .heading.breaks {
    color: var(--color-danger);
  }

  .removed {
    margin: 0 0 6px;
    padding-left: 20px;
    font-size: 12px;
  }

  .note {
    color: var(--color-text-muted);
    font-size: 12px;
  }
</style>
