<script module lang="ts">
  import { settings } from "../state/settings.svelte";

  /**
   * Narrow windows (PLAT-12): below 700 px the sidebar overlays the content and is
   * hidden by default. Keep in sync with the media queries in this file and Resizer.
   */
  const NARROW_QUERY = "(max-width: 699px)";
  const narrow = typeof window !== "undefined" ? window.matchMedia(NARROW_QUERY) : null;
  /** The sidebar was hidden by narrowing the window, so widening brings it back. */
  let autoHidden = false;
  let startupChecked = false;

  function hideForNarrow(): void {
    if (!settings.values.sidebarVisible) return;
    autoHidden = true;
    settings.update({ sidebarVisible: false });
  }

  /**
   * Starting in a narrow window hides the sidebar. Called once at startup, right after the
   * settings load, never when the sidebar mounts: a mount the user asked for must not be undone.
   */
  export function checkNarrowStartup(): void {
    if (startupChecked) return;
    startupChecked = true;
    if (narrow?.matches) hideForNarrow();
  }

  // Registered once at import: it must also see the window widen while the sidebar is unmounted.
  narrow?.addEventListener("change", (e) => {
    if (!settings.loaded) return;
    if (e.matches) {
      hideForNarrow();
    } else if (autoHidden) {
      autoHidden = false;
      if (!settings.values.sidebarVisible) settings.update({ sidebarVisible: true });
    }
  });
</script>

<script lang="ts">
  // The sidebar (DESIGN §4, NAV-04): a header that doubles as the macOS window drag
  // region (the recent list's toggle, collapse all), the search field over the file tree
  // or, while the toggle is on, the notes changed last (NAV-10; the results take that
  // list's place while a query is typed), the trash row, which shows the app's trash there
  // instead (TREE-23), and a footer with the vault menu (VAULT-05) and the settings gear.
  import { untrack } from "svelte";
  import Icon from "./Icon.svelte";
  import FileTree from "./FileTree.svelte";
  import RecentList from "./RecentList.svelte";
  import SearchPanel from "./SearchPanel.svelte";
  import TrashList from "./TrashList.svelte";
  import { forgetVault, leaveNewNote, newWindow, openFolderDialog, openVault } from "../appCommands";
  import { fresh } from "../state/newNote.svelte";
  import { trash } from "../state/trash.svelte";
  import { vault } from "../state/vault.svelte";
  import { ui, type MenuEntry } from "../state/ui.svelte";
  import { t } from "../i18n";
  import { isMac } from "../utils/platform";
  import { key, nfc } from "../utils/path";

  const vaultName = $derived(vault.info ? vault.info.name || vault.info.root : "");

  // The trash row counts the entries (TREE-23): read again for each vault, and whenever one may
  // have gone in or come out.
  $effect(() => {
    if (!settings.values.appTrash || !vault.info) return;
    void vault.trashTick;
    untrack(() => void trash.load());
  });

  function showTrashMenu(e: MouseEvent): void {
    e.preventDefault();
    ui.showMenu(e.clientX, e.clientY, [
      { label: t("emptyTrash"), run: () => safely(trash.empty()), disabled: trash.items.length === 0 },
    ]);
  }

  function safely(p: Promise<unknown>): void {
    p.catch((err) => {
      console.error(err);
      ui.notify(t("errGeneric"));
    });
  }

  /** Last component of an absolute OS path ("C:\" stays "C:"). */
  function baseName(root: string): string {
    const parts = root.split(/[\\/]/).filter((s) => s !== "");
    return nfc(parts.length > 0 ? parts[parts.length - 1] : root);
  }

  /**
   * Recent vaults (the open one skipped; same-named ones by full path), then "Open
   * another folder" and "New window". Opening goes through appCommands, like the
   * Welcome screen; a vault open in another window comes forward there (VAULT-07).
   * A vault's × takes it off the list (VAULT-05), and the menu is drawn again without
   * it, so several can go one after another.
   */
  function showVaultMenu(anchor: HTMLElement): void {
    const roots = settings.values.recentVaults.filter((r) => r !== vault.info?.root);
    const names = roots.map(baseName);
    const items: MenuEntry[] = roots.map((root, i) => {
      const label = names.filter((n) => key(n) === key(names[i])).length > 1 ? nfc(root) : names[i];
      return {
        label,
        icon: "notebook",
        run: () => safely(openVault(root)),
        side: {
          icon: "close",
          label: t("ariaRemoveVault", { name: label }),
          run: () => {
            // The list has changed once this call returns, before its request is answered.
            safely(forgetVault(root));
            showVaultMenu(anchor);
          },
        },
      };
    });
    if (items.length > 0) items.push({ separator: true });
    items.push({ label: t("openAnotherFolder"), run: () => safely(openFolderDialog()) });
    items.push({ label: t("newWindow"), run: () => safely(newWindow()) });

    // Anchored at the button's top edge: near the window bottom, the menu opens upward.
    const rect = anchor.getBoundingClientRect();
    ui.showMenu(rect.left, rect.top, items, anchor);
  }

  /** The vault name opens the menu; a click while the menu is open closes it. */
  function toggleVaultMenu(e: MouseEvent & { currentTarget: HTMLButtonElement }): void {
    if (ui.menu?.anchor === e.currentTarget) ui.hideMenu();
    else showVaultMenu(e.currentTarget);
  }

  /**
   * A press anywhere in the sidebar takes the keyboard out of the main area (NAV-04): no caret
   * stays in the note while the sidebar is used. The press may not move the focus by itself:
   * a search result and the drag region cancel it, and WebKit gives a button none. What is
   * pressed takes the keyboard when it can (the tree, a field); focus already in the sidebar,
   * such as a rename input's, is left alone.
   */
  function releaseKeyboard(e: MouseEvent & { currentTarget: HTMLElement }): void {
    // The one exception (TREE-04): a new note with nothing typed in it keeps the keyboard when
    // what is pressed stands for that very note. The press is cancelled, so nothing takes it.
    if (onBlankNote(e.target)) {
      e.preventDefault();
      return;
    }
    const active = document.activeElement;
    if (active instanceof HTMLElement && active !== document.body && !e.currentTarget.contains(active)) active.blur();
  }

  /** What is pressed stands for the new note that has nothing typed in it: its row in the tree or the recent list, or a search result in it. */
  function onBlankNote(target: EventTarget | null): boolean {
    const row = target instanceof Element ? target.closest<HTMLElement>("[data-path]") : null;
    return row !== null && fresh.holds(row.dataset.path);
  }

  /**
   * A click or a right-click in the sidebar leaves the new note that has nothing typed in it,
   * and that note is deleted (TREE-04). Not on what stands for the note itself. It runs after
   * what was clicked has acted, so the file a row opens is shown first, and a press that is no
   * click (a drag of the window or of a row, the scrollbar) deletes nothing.
   */
  function leaveBlankNote(e: MouseEvent): void {
    if (onBlankNote(e.target)) return;
    leaveNewNote();
  }
</script>

<!-- svelte-ignore a11y_no_noninteractive_element_interactions, a11y_click_events_have_key_events -->
<aside class="sidebar" onmousedown={releaseKeyboard} onclick={leaveBlankNote} oncontextmenu={leaveBlankNote}>
  <!-- Buttons are direct children: Tauri drags only on the region element itself. -->
  <header class="header" class:mac={isMac} data-tauri-drag-region={isMac ? "" : undefined}>
    <button
      type="button"
      class="icon-btn first"
      aria-label={t("ariaRecent")}
      aria-pressed={ui.recentShown}
      onclick={ui.toggleRecent}
    >
      <Icon name="clock" />
    </button>
    <button type="button" class="icon-btn" aria-label={t("collapseAll")} onclick={() => vault.collapseAll()}>
      <Icon name="collapse" />
    </button>
  </header>

  <div class="body">
    <SearchPanel />
    {#if !ui.searching}
      {#if ui.trashOpen}
        <TrashList />
      {:else if ui.recentShown}
        <RecentList />
      {:else}
        <FileTree />
      {/if}
    {/if}
  </div>

  {#if settings.values.appTrash}
    <div class="trash-row">
      <button type="button" class="trash" aria-pressed={ui.trashOpen} onclick={ui.toggleTrash} oncontextmenu={showTrashMenu}>
        <Icon name="trash" />
        <span class="trash-name">{t("trash")}</span>
        {#if trash.items.length > 0}<span class="count">{trash.items.length}</span>{/if}
      </button>
    </div>
  {/if}

  <footer class="footer">
    <button type="button" class="vault" aria-haspopup="menu" onclick={toggleVaultMenu}>
      <Icon name="notebook" />
      <span class="vault-name">{vaultName}</span>
    </button>
    <button type="button" class="icon-btn" aria-label={t("ariaSettings")} onclick={() => ui.openModal("settings")}>
      <Icon name="settings" />
    </button>
  </footer>
</aside>

<style>
  .sidebar {
    display: flex;
    flex: none;
    flex-direction: column;
    width: var(--sidebar-width);
    height: 100%;
    min-width: 0;
    overflow: hidden;
    border-right: 1px solid var(--c-border);
    background: var(--c-bg-alt);
  }

  .header {
    display: flex;
    flex: none;
    align-items: center;
    gap: 2px;
    height: var(--header-h);
    padding: 0 8px;
  }

  /* Room for the traffic lights, which sit inside this header on macOS. */
  .header.mac {
    padding-left: 76px;
  }

  .first {
    margin-left: auto;
  }

  /* At the narrowest width (and 76 px reserved on macOS) the buttons may shrink a little. */
  .header .icon-btn {
    flex: 0 1 28px;
    width: auto;
    min-width: 22px;
  }

  /* The toggle while the recent list shows: as dark as an icon under the pointer. */
  .header .icon-btn[aria-pressed="true"] {
    color: var(--c-text);
  }

  .body {
    display: flex;
    flex: 1;
    flex-direction: column;
    min-height: 0;
  }

  .footer {
    display: flex;
    flex: none;
    align-items: center;
    gap: 4px;
    height: var(--header-h);
    padding: 0 8px;
  }

  /* Right above the footer, made like its vault button: the app's trash (TREE-23). */
  .trash-row {
    flex: none;
    padding: 4px 8px 0;
  }

  .trash {
    display: flex;
    align-items: center;
    gap: var(--tree-icon-gap);
    width: 100%;
    height: 28px;
    padding: 0 6px;
    border-radius: var(--radius-s);
    color: var(--c-text-muted);
    font-size: var(--fs-ui-small);
    text-align: left;
    transition:
      background-color var(--dur-fast),
      color var(--dur-fast);
  }

  .trash:hover,
  .trash:focus-visible {
    background: var(--c-bg-hover);
    color: var(--c-text);
  }

  /* While the trash stands where the tree does: as the selected row of a list. */
  .trash[aria-pressed="true"] {
    background: var(--c-bg-active);
    color: var(--c-text);
  }

  .trash-name {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .count {
    flex: none;
    font-variant-numeric: tabular-nums;
  }

  /* The bound notebook of the vault menu's recent vaults, then the name. */
  .vault {
    display: flex;
    flex: 1;
    align-items: center;
    gap: var(--tree-icon-gap);
    min-width: 0;
    height: 28px;
    padding: 0 6px;
    border-radius: var(--radius-s);
    color: var(--c-text-muted);
    font-size: var(--fs-ui-small);
    text-align: left;
    transition:
      background-color var(--dur-fast),
      color var(--dur-fast);
  }

  .vault:hover,
  .vault:focus-visible {
    background: var(--c-bg-hover);
    color: var(--c-text);
  }

  .vault:active {
    background: var(--c-bg-active);
  }

  .vault-name {
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  /* PLAT-12: over the content instead of beside it; never wider than the window allows. */
  @media (max-width: 699px) {
    .sidebar {
      position: fixed;
      top: 0;
      bottom: 0;
      left: 0;
      z-index: var(--z-sidebar);
      width: min(var(--sidebar-width), calc(100vw - var(--header-h)));
      height: auto;
      box-shadow: var(--shadow-elev);
    }
  }
</style>
