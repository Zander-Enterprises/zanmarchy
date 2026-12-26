<!-- The Apps page: the comparison of `zanmarchy apps plan`. It changes nothing. -->
<script lang="ts">
  import { visible } from "../chat/text";
  import Report from "../report/Report.svelte";

  interface App {
    package: string;
    class: "user" | "system";
    status: "present" | "missing" | "excluded";
    reason: string | null;
  }

  interface Plan {
    profile: string;
    apps: App[];
  }

  const CLASSES = [
    { of: "user", heading: "Apps you open" },
    { of: "system", heading: "System apps" },
  ] as const;
  const STATUSES = [
    { of: "present", heading: "Installed" },
    { of: "missing", heading: "Missing" },
    { of: "excluded", heading: "Left out on purpose" },
  ] as const;

  /** The classes and, in each, the statuses that have any app. */
  function grouped(apps: App[]) {
    return CLASSES.map(({ of, heading }) => ({
      heading,
      groups: STATUSES.map((status) => ({
        // An id has no spaces, where `aria-labelledby` would split it.
        id: `apps-${of}-${status.of}`,
        heading: status.heading,
        apps: apps.filter((app) => app.class === of && app.status === status.of),
      })).filter((group) => group.apps.length > 0),
    })).filter((section) => section.groups.length > 0);
  }
</script>

<Report title="Apps" command="zanmarchy_apps">
  {#snippet children({ profile, apps }: Plan)}
    <p class="note">
      The list for the “{visible(profile)}” profile. Installing from here isn't available yet. Apps you installed that
      aren't on the list are left alone and not shown.
    </p>
    {#each grouped(apps) as section (section.heading)}
      <section>
        <h2>{section.heading}</h2>
        {#each section.groups as group (group.heading)}
          <h3 id={group.id}>{group.heading} ({group.apps.length})</h3>
          <ul aria-labelledby={group.id}>
            {#each group.apps as app, index (index)}
              <li>
                <code>{visible(app.package)}</code>
                {#if app.reason}<span class="note">{visible(app.reason)}</span>{/if}
              </li>
            {/each}
          </ul>
        {/each}
      </section>
    {:else}
      <p>zanmarchy lists no apps for this profile.</p>
    {/each}
  {/snippet}
</Report>

<style>
  section {
    display: grid;
    gap: var(--b);
  }
  h3 {
    margin: 0;
    font-size: var(--sm);
    font-weight: var(--strong-weight);
  }
  ul {
    display: grid;
    gap: var(--a);
    padding: 0;
    list-style: none;
  }
  .note {
    color: var(--secondary);
    font-size: var(--sm);
  }
  li .note {
    margin-left: var(--b);
  }
</style>
