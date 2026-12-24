<!-- The two fields of a commit message, for a new commit and for an amend. -->
<script lang="ts">
  interface Props {
    title: string;
    description: string;
    titleLabel: string;
    descriptionLabel: string;
    readonly: boolean;
    /** The ID of why the button below them is off. */
    describedBy: string | undefined;
    onkeydown: (event: KeyboardEvent) => void;
    /** The title's field, to move the focus to. */
    field?: HTMLInputElement;
  }

  let {
    title = $bindable(),
    description = $bindable(),
    titleLabel,
    descriptionLabel,
    readonly,
    describedBy,
    onkeydown,
    field = $bindable(),
  }: Props = $props();
</script>

<label>
  <span>{titleLabel}</span>
  <input
    type="text"
    autocomplete="off"
    bind:this={field}
    bind:value={title}
    {readonly}
    aria-describedby={describedBy}
    {onkeydown}
  />
</label>
<label>
  <span>{descriptionLabel}</span>
  <textarea bind:value={description} {readonly} aria-describedby={describedBy} {onkeydown}></textarea>
</label>

<style>
  label {
    display: grid;
    grid-template-columns: minmax(0, 1fr);
    gap: var(--b);
    font-size: var(--sm);
  }
  input,
  textarea {
    min-height: var(--hit);
    padding: var(--a) var(--b);
    border: var(--outline);
    border-radius: var(--r);
    background: var(--canvas);
    color: inherit;
    font: inherit;
  }
  textarea {
    height: var(--field-height);
    max-height: var(--field-limit);
    resize: vertical;
  }
  [readonly] {
    border-style: dotted;
    color: var(--secondary);
  }
</style>
