<script module lang="ts">
  /** Focus request already handled; module-level because the list remounts with the sidebar. */
  let handledFocusTick = 0;
</script>

<script lang="ts">
  // The app's trash (TREE-23): what the sidebar's trash row shows where the file tree stands.
  // The newest entry first, each with the folder it was in and when it was deleted. An entry
  // comes back with its restore button, Enter or its menu, and goes for good with its delete
  // button, Delete or its menu; the menus also empty the whole trash.
  import Icon, { type IconName } from "./Icon.svelte";
  import { fileStepKey, runFileStep } from "../appCommands";
  import { editor } from "../state/editor.svelte";
  import { listTime, startOfDay } from "../state/recent";
  import { trash, trashTitle } from "../state/trash.svelte";
  import { ui, type MenuEntry } from "../state/ui.svelte";
  import { vault } from "../state/vault.svelte";
  import type { TrashItem } from "../types";
  import { t } from "../i18n";
  import { fileKindOf } from "../utils/names";
  import { dirname, nfc } from "../utils/path";
  import { isComposing, isMac } from "../utils/platform";

  const uid = $props.id();

  let list: HTMLDivElement | undefined = $state();
  /** Midnight of the current day: an entry deleted before it shows its date. */
  let today = $state(startOfDay(Date.now()));
  /** The entry the keyboard is on. */
  let selectedId = $state<string | null>(null);

  const rows = $derived(trash.items);
  const selectedIndex = $derived(selectedId === null ? -1 : rows.findIndex((r) => r.id === selectedId));
  const activeId = $derived(selectedIndex >= 0 ? `${uid}-${selectedIndex}` : undefined);

  // What was deleted "today" shows its date once the day is over.
  $effect(() => {
    let timer: ReturnType<typeof setTimeout>;
    const arm = (): void => {
      const now = Date.now();
      const start = startOfDay(now);
      today = start;
      const next = new Date(start);
      next.setDate(next.getDate() + 1);
      timer = setTimeout(arm, next.getTime() - now + 1000);
    };
    arm();
    return () => clearTimeout(timer);
  });

  // ui.focusList(): take the keyboard.
  $effect(() => {
    const el = list;
    const tick = ui.trashFocusTick;
    if (!el || tick === handledFocusTick) return;
    handledFocusTick = tick;
    el.focus({ preventScroll: true });
  });

  /** The tree's icons: a closed folder, or the page of the file's kind. */
  function iconOf(item: TrashItem): IconName {
    if (item.kind === "dir") return "folder";
    const kind = fileKindOf(item.path);
    if (kind === "note" || kind === "code" || kind === "pdf" || kind === "image") return kind;
    return "file";
  }

  function safely(p: Promise<unknown>): void {
    p.catch((err) => {
      console.error(err);
      ui.notify(t("errGeneric"));
    });
  }

  /** Where the keyboard goes on when `item` leaves the list: the entry after it, else the one before. */
  function neighborOf(item: TrashItem): string | null {
    const i = rows.indexOf(item);
    return (rows[i + 1] ?? rows[i - 1])?.id ?? null;
  }

  function restore(item: TrashItem): void {
    // The entry leaves the list once the trash is read again, after the restore.
    if (selectedId === item.id) selectedId = neighborOf(item);
    safely(vault.restoreTrashed(item));
  }

  function deleteForever(item: TrashItem): void {
    const next = neighborOf(item);
    safely(
      trash.deleteForever(item).then(() => {
        if (selectedId === item.id && !rows.some((r) => r.id === item.id)) selectedId = next;
        // The question took the keyboard: it comes back to the list.
        list?.focus({ preventScroll: true });
      }),
    );
  }

  /** A row's button: its entry is selected and the list takes the keyboard, as a click on the row does. */
  function act(item: TrashItem, action: (item: TrashItem) => void): void {
    list?.focus({ preventScroll: true });
    selectedId = item.id;
    action(item);
  }

  function empty(): void {
    safely(trash.empty().then(() => list?.focus({ preventScroll: true })));
  }

  function select(i: number): void {
    const row = rows[i];
    if (!row) return;
    selectedId = row.id;
    document.getElementById(`${uid}-${i}`)?.scrollIntoView({ block: "nearest" });
  }

  function onkeydown(e: KeyboardEvent): void {
    if (isComposing(e)) return;
    // The undo and redo keys are the file operations' here, as in the tree: a restore is one (TREE-21).
    const step = fileStepKey(e);
    if (step !== null) {
      e.preventDefault();
      if (!e.repeat) runFileStep(step);
      return;
    }
    const plain = !e.altKey && !e.ctrlKey && !e.metaKey && !e.shiftKey;
    const cmdOnly = isMac && e.metaKey && !e.altKey && !e.ctrlKey && !e.shiftKey;
    const n = rows.length;
    const cur = selectedIndex;
    const row = cur >= 0 ? rows[cur] : undefined;
    switch (e.key) {
      case "ArrowDown":
        if (!plain || n === 0) return;
        select(cur < 0 ? 0 : Math.min(cur + 1, n - 1));
        break;
      case "ArrowUp":
        if (!plain || n === 0) return;
        select(cur < 0 ? n - 1 : Math.max(cur - 1, 0));
        break;
      case "Home":
        if (!plain || n === 0) return;
        select(0);
        break;
      case "End":
        if (!plain || n === 0) return;
        select(n - 1);
        break;
      case "Enter":
        if (!plain) return;
        if (row && !e.repeat) restore(row);
        break;
      case "Delete":
        if (!plain) return;
        if (row && !e.repeat) deleteForever(row);
        break;
      case "Backspace":
        // ⌘⌫ on macOS, as in the tree; a bare Backspace never deletes (TREE-08).
        if (!cmdOnly) return;
        if (row && !e.repeat) deleteForever(row);
        break;
      case "Escape":
        if (!plain) return;
        selectedId = null;
        if (editor.path !== null && (editor.kind === "note" || editor.kind === "code")) editor.focusEditor();
        break;
      default:
        return;
    }
    e.preventDefault();
  }

  function rowAt(target: EventTarget | null): TrashItem | undefined {
    const el = target instanceof Element ? target.closest<HTMLElement>("[data-id]") : null;
    return el ? rows.find((r) => r.id === el.dataset.id) : undefined;
  }

  /** A click selects its entry and leaves the keyboard in the list (NAV-04); nothing opens. A row's buttons do their own. */
  function onclick(e: MouseEvent): void {
    if (e.target instanceof Element && e.target.closest("button")) return;
    if (document.activeElement !== list) list?.focus({ preventScroll: true });
    const item = rowAt(e.target);
    if (item) selectedId = item.id;
  }

  function oncontextmenu(e: MouseEvent): void {
    e.preventDefault();
    if (document.activeElement !== list) list?.focus({ preventScroll: true });
    const item = rowAt(e.target);
    const items: MenuEntry[] = [];
    if (item) {
      selectedId = item.id;
      items.push(
        { label: t("restore"), run: () => restore(item) },
        { label: t("deletePermanently"), run: () => deleteForever(item) },
        { separator: true },
      );
    }
    items.push({ label: t("emptyTrash"), run: empty, disabled: rows.length === 0 });
    ui.showMenu(e.clientX, e.clientY, items);
  }
</script>

<div
  bind:this={list}
  class="trash"
  class:no-active={activeId === undefined}
  role="listbox"
  tabindex="0"
  aria-label={t("trash")}
  aria-activedescendant={activeId}
  {onkeydown}
  {onclick}
  {oncontextmenu}
>
  {#each rows as item, i (item.id)}
    {@const title = trashTitle(item)}
    {@const folder = nfc(dirname(item.path))}
    <div
      id="{uid}-{i}"
      class="row"
      class:selected={selectedId === item.id}
      class:dir={item.kind === "dir"}
      role="option"
      aria-selected={selectedId === item.id}
      data-id={item.id}
    >
      <span class="icon"><Icon name={iconOf(item)} /></span>
      <span class="name">{title}</span>
      {#if folder}<span class="folder">{folder}</span>{/if}
      <span class="time">{listTime(item.deletedAt, today)}</span>
      <span class="actions">
        <!-- The pointer's way: the keys are Enter and Delete, so the buttons take no focus. -->
        <button
          type="button"
          tabindex="-1"
          aria-label={t("ariaRestore", { name: title })}
          onmousedown={(e) => e.preventDefault()}
          onclick={() => act(item, restore)}
        >
          <Icon name="reset" size={12} />
        </button>
        <button
          type="button"
          tabindex="-1"
          aria-label={t("ariaDeletePermanently", { name: title })}
          onmousedown={(e) => e.preventDefault()}
          onclick={() => act(item, deleteForever)}
        >
          <Icon name="close" size={12} />
        </button>
      </span>
    </div>
  {/each}
</div>

<style>
  .trash {
    flex: 1;
    min-height: 0;
    padding: 4px 4px 8px;
    overflow-x: hidden;
    overflow-y: auto;
  }

  /* The selected row carries the ring; the list shows it only with nothing selected. */
  .trash:focus-visible {
    outline: none;
  }

  .trash.no-active:focus-visible,
  .trash:focus-visible .row.selected {
    outline: 1px solid var(--c-focus);
    outline-offset: -1px;
  }

  /* A tree row at the top level: its icon, its name, then where it was and when it went. */
  .row {
    display: flex;
    align-items: center;
    gap: var(--tree-icon-gap);
    height: var(--row-h);
    padding: 0 var(--tree-pad-x);
    border-radius: var(--radius-s);
    color: var(--c-text);
    white-space: nowrap;
    transition: background-color var(--dur-fast);
  }

  .row:hover {
    background: var(--c-bg-hover);
  }

  .row.selected {
    background: var(--c-bg-active);
  }

  .icon {
    display: flex;
    flex: none;
    align-items: center;
    justify-content: center;
    width: var(--icon);
    height: var(--icon);
    color: var(--c-icon-tree);
  }

  /* A folder takes its color, and whether it is solid, from the icon set (SET-08, tokens.css). */
  .dir .icon {
    color: var(--tree-folder);
    --icon-fill: var(--tree-folder-fill);
  }

  .dir .name {
    font-size: var(--fs-tree-folder);
  }

  .name {
    flex: 1 1 auto;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .folder,
  .time {
    margin-left: 2px;
    color: var(--c-text-muted);
    font-size: var(--fs-ui-small);
  }

  .folder {
    flex: 0 1 auto;
    max-width: 40%;
    overflow: hidden;
    text-overflow: ellipsis;
  }

  .time {
    flex: none;
    font-variant-numeric: tabular-nums;
  }

  /* Under the pointer the buttons stand where the time does. */
  .actions {
    display: none;
    flex: none;
    gap: 2px;
    margin-right: -4px;
  }

  .row:hover .time {
    display: none;
  }

  .row:hover .actions {
    display: flex;
  }

  .actions button {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 20px;
    height: 20px;
    border-radius: var(--radius-s);
    color: var(--c-text-faint);
  }

  .actions button:hover {
    background: var(--c-bg-active);
    color: var(--c-text);
  }
</style>
