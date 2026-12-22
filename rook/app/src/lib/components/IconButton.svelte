<!-- A square button with only an icon; `label` is its name. -->
<script lang="ts">
  import Button, { type ButtonForm } from "./Button.svelte";
  import Icon from "./Icon.svelte";
  import type { IconName } from "./icons";

  interface Props {
    label: string;
    icon: IconName;
    form?: ButtonForm;
    disabled?: boolean;
    onclick: () => void;
  }

  let { label, icon, form, disabled, onclick }: Props = $props();
</script>

<Button {label} {form} {disabled} {onclick} square><Icon name={icon} /></Button>
