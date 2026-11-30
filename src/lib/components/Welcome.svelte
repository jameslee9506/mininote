<script lang="ts">
  // No vault open (VAULT-01/02/05): the app's name and version, an open-folder and a settings
  // button, and the recent vaults below, each a name and the folder it is in. A vault leaves
  // the list one at a time, from its context menu; nothing clears the whole list.
  // The update button, when there is one, sits in the top-right corner (§6.7).
  import { isTauri } from "@tauri-apps/api/core";
  import { homeDir } from "@tauri-apps/api/path";
  import Icon from "./Icon.svelte";
  import UpdateButton from "./UpdateButton.svelte";
  import { forgetVault, openFolderDialog, openVault, unavailableVaults } from "../appCommands";
  import { t } from "../i18n";
  import { settings } from "../state/settings.svelte";
  import { ui } from "../state/ui.svelte";
  import { updater } from "../state/updater.svelte";
  import { isMac, isWindows } from "../utils/platform";
  import { vaultLabel } from "../utils/vaultLabel";

  /** The home folder to write "~" for; undefined until known, so no location changes as it arrives. */
  const asksHome = !isWindows && isTauri();
  let home = $state<string | null | undefined>(asksHome ? undefined : null);
  if (asksHome) {
    homeDir().then(
      (dir) => (home = dir),
      () => (home = null),
    );
  }

  const recent = $derived(
    settings.values.recentVaults.map((root) => ({ root, ...vaultLabel(root, home ?? null) })),
  );

  let busy = false;

  /** One open at a time (a double click must not start two). */
  async function once(action: () => Promise<unknown>): Promise<void> {
    if (busy) return;
    busy = true;
    try {
      await action();
    } finally {
      busy = false;
    }
  }

  function showVaultMenu(e: MouseEvent, root: string): void {
    e.preventDefault();
    ui.showMenu(e.clientX, e.clientY, [{ label: t("removeFromRecent"), run: () => forgetVault(root) }]);
  }
</script>

<div class="welcome">
  {#if isMac}
    <div class="drag" data-tauri-drag-region></div>
  {/if}
  <!-- Where the main strip keeps it once a vault opens; a sibling of the drag region, so clicks never drag. -->
  <div class="corner">
    <UpdateButton />
  </div>
  <div class="content">
    <div class="heading">
      <h1 class="title">{t("appName")}</h1>
      {#if updater.current}<span class="version">{t("appVersion", { version: updater.current })}</span>{/if}
    </div>
    <div class="actions">
      <button type="button" class="action" onclick={() => once(openFolderDialog)}>
        <Icon name="folder" />
        {t("openFolder")}
      </button>
      <button type="button" class="action" onclick={() => ui.openModal("settings")}>
        <Icon name="settings" />
        {t("settings")}
      </button>
    </div>
    {#if recent.length > 0}
      <p class="caption" id="welcome-recent">{t("recentVaults")}</p>
      <ul class="recent" aria-labelledby="welcome-recent">
        {#each recent as { root, name, location } (root)}
          <li>
            <button
              type="button"
              class="vault"
              class:unavailable={unavailableVaults.has(root)}
              onclick={() => once(() => openVault(root))}
              oncontextmenu={(e) => showVaultMenu(e, root)}
            >
              <span class="name">{name}</span>
              {#if location && home !== undefined}
                <!-- Cut from the left, so the folder nearest the vault stays. -->
                <span class="location"><bdi dir="ltr">{location}</bdi></span>
              {/if}
            </button>
          </li>
        {/each}
      </ul>
    {/if}
  </div>
</div>

<style>
  .welcome {
    position: relative;
    display: flex;
    align-items: center;
    justify-content: center;
    height: 100%;
    padding: var(--header-h) 16px;
    background: var(--c-bg);
  }

  /* macOS: the overlay title bar has no native drag area; the traffic lights sit here. */
  .drag {
    position: absolute;
    top: 0;
    left: 0;
    right: 0;
    height: var(--header-h);
  }

  /* Centered in the strip's height like the main strip's icon buttons (28px). */
  .corner {
    position: absolute;
    top: calc((var(--header-h) - 28px) / 2);
    right: 8px;
  }

  .content {
    display: flex;
    flex-direction: column;
    width: 100%;
    max-width: 560px;
    max-height: 100%;
  }

  .heading {
    display: flex;
    align-items: baseline;
    gap: 8px;
  }

  .title {
    margin: 0;
    font-size: var(--fs-title);
    font-weight: 600;
    line-height: var(--lh-heading);
    letter-spacing: -0.01em;
    color: var(--c-text-strong);
  }

  .version {
    font-size: var(--fs-ui-small);
    font-variant-numeric: tabular-nums;
    color: var(--c-text-faint);
  }

  .actions {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
    margin-top: 16px;
  }

  .action {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    height: 32px;
    padding: 0 14px 0 12px;
    border: 1px solid var(--c-border-strong);
    border-radius: var(--radius-m);
    font-size: var(--fs-ui);
    font-weight: 500;
    color: var(--c-text);
    transition: background-color var(--dur-fast);
  }

  .action :global(.icon) {
    color: var(--c-text-muted);
  }

  .action:hover {
    background: var(--c-bg-hover);
  }

  .action:active {
    background: var(--c-bg-active);
  }

  .caption {
    margin: 32px 0 4px;
    font-size: var(--fs-ui);
    color: var(--c-text-muted);
  }

  /* Rows reach 8px past the column, so their names start where the title does. */
  .recent {
    min-height: 0;
    margin: 0 -8px;
    padding: 0;
    overflow-y: auto;
    list-style: none;
  }

  .vault {
    display: flex;
    align-items: center;
    gap: 12px;
    width: 100%;
    height: var(--row-h);
    padding: 0 8px;
    border-radius: var(--radius-s);
    font-size: var(--fs-ui);
    text-align: left;
    transition: background-color var(--dur-fast);
  }

  .vault:hover {
    background: var(--c-bg-hover);
  }

  .vault:active {
    background: var(--c-bg-active);
  }

  .name,
  .location {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .name {
    flex: 0 1 auto;
    max-width: 60%;
    font-weight: 500;
    color: var(--c-text-strong);
  }

  /* Right-to-left only to put the ellipsis on the left; the <bdi> keeps the path's own order. */
  .location {
    flex: 1 1 0;
    min-width: 0;
    direction: rtl;
    text-align: left;
    color: var(--c-text-muted);
  }

  /* Missing or unreadable this session (VAULT-02): still clickable to retry. */
  .unavailable .name,
  .unavailable .location {
    color: var(--c-text-faint);
  }
</style>
