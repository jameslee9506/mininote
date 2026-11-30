<script module lang="ts">
  import type { DiffLineKind } from "../utils/patch";

  /** The system's short forms, as the recent list writes them: a time of day, a day of this year, a date of another year. */
  const SHORT = {
    time: new Intl.DateTimeFormat(undefined, { timeStyle: "short" }),
    day: new Intl.DateTimeFormat(undefined, { month: "short", day: "numeric" }),
    date: new Intl.DateTimeFormat(undefined, { dateStyle: "short" }),
  };
  /** Over the changes, the whole moment: "November 22, 2026 at 2:32 PM". */
  const LONG = new Intl.DateTimeFormat(undefined, { dateStyle: "long", timeStyle: "short" });
  const SIGN: Record<DiffLineKind, string> = { same: "", add: "+", del: "−" };
  /** The height of a row of the list, for Page Up and Page Down. */
  const ENTRY_H = 48;
</script>

<script lang="ts">
  // The file history (NAV-11), over the document below the strip: at the right the commits
  // that changed the open file, the newest first, after its changes not committed yet; at
  // the left what the selected one changed, the lines it removed and added with the words
  // that changed in them.
  import { t } from "../i18n";
  import { editor } from "../state/editor.svelte";
  import { fileHistory } from "../state/fileHistory.svelte";
  import { startOfDay, timeStyle } from "../state/recent";
  import type { GitCommit } from "../types";
  import { basename, dirname, nfc } from "../utils/path";
  import { segmentsOf } from "../utils/patch";
  import { isComposing } from "../utils/platform";

  /** Tells the strip whether the changes are scrolled down, as the document does. */
  let { trackScroll }: { trackScroll: (scroller: HTMLElement) => () => void } = $props();

  const uid = $props.id();
  const today = startOfDay(Date.now());

  let list: HTMLDivElement | undefined = $state();
  let pane: HTMLDivElement | undefined = $state();
  let listScrolled = $state(false);

  const entries = $derived(fileHistory.entries);
  const selectedIndex = $derived(entries.findIndex((e) => e.id === fileHistory.selected));
  const activeId = $derived(selectedIndex >= 0 ? `${uid}-${selectedIndex}` : undefined);
  /** A file one person wrote does not repeat their name on every row. */
  const severalAuthors = $derived(new Set(fileHistory.commits.map((c) => c.author)).size > 1);
  const shown = $derived(fileHistory.shown);
  const shownId = $derived(shown?.id ?? null);
  const commit = $derived(shown?.commit ?? null);
  /** Where the file came from, when the commit renamed or copied it. */
  const origin = $derived(commit?.oldPath ? originOf(commit) : null);
  const wide = $derived(editor.kind === "code");
  /** Room for the longest line number, in each of the two number columns. */
  const digits = $derived(`${Math.max(2, String(shown?.patch.maxLine ?? 0).length)}ch`);

  // The list takes the keyboard from the document as soon as it is there.
  $effect(() => {
    list?.focus({ preventScroll: true });
  });

  // Other changes start at their top.
  $effect(() => {
    void shownId;
    if (pane) pane.scrollTop = 0;
  });

  /** The name the file had: its old name in the same folder, else its old path. */
  function originOf(c: GitCommit): string {
    const old = c.oldPath ?? "";
    const name = dirname(old) === dirname(c.path) ? basename(old) : old;
    return t(c.status === "C" ? "historyCopiedFrom" : "historyRenamedFrom", { name: nfc(name) });
  }

  function select(i: number): void {
    const entry = entries[i];
    if (!entry) return;
    fileHistory.select(entry.id);
    document.getElementById(`${uid}-${i}`)?.scrollIntoView({ block: "nearest" });
  }

  function onListKeydown(e: KeyboardEvent): void {
    if (isComposing(e)) return;
    if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    const n = entries.length;
    if (n === 0) return;
    const cur = selectedIndex;
    const page = Math.max(1, Math.floor((list?.clientHeight ?? 0) / ENTRY_H) - 1);
    let next: number;
    switch (e.key) {
      case "ArrowDown":
        next = cur < 0 ? 0 : Math.min(cur + 1, n - 1);
        break;
      case "ArrowUp":
        next = cur < 0 ? 0 : Math.max(cur - 1, 0);
        break;
      case "PageDown":
        next = Math.min(Math.max(cur, 0) + page, n - 1);
        break;
      case "PageUp":
        next = Math.max(cur - page, 0);
        break;
      case "Home":
        next = 0;
        break;
      case "End":
        next = n - 1;
        break;
      default:
        return;
    }
    e.preventDefault();
    if (next !== cur) select(next);
  }

  /** A click shows the entry's changes at once and leaves the keyboard in the list. */
  function onListClick(e: MouseEvent): void {
    if (document.activeElement !== list) list?.focus({ preventScroll: true });
    const row = e.target instanceof Element ? e.target.closest<HTMLElement>("[data-index]") : null;
    const entry = row ? entries[Number(row.dataset.index)] : undefined;
    if (entry) fileHistory.select(entry.id, true);
  }

  /** Esc closes the history wherever the keyboard is in it, and gives the keyboard back. */
  function onKeydown(e: KeyboardEvent): void {
    if (isComposing(e) || e.key !== "Escape") return;
    if (e.altKey || e.ctrlKey || e.metaKey || e.shiftKey) return;
    e.preventDefault();
    e.stopPropagation();
    fileHistory.close({ refocus: true });
  }
</script>

<div class="history" role="presentation" onkeydown={onKeydown}>
  <!-- Focusable, so that a click in the changes keeps Esc and the scrolling keys here. -->
  <div class="pane" tabindex="-1" bind:this={pane} {@attach trackScroll}>
    {#if shown}
      <div class="column" class:wide>
        <header class="head">
          <h2 class="title">{commit ? commit.subject || commit.oid.slice(0, 7) : t("historyUncommitted")}</h2>
          {#if commit}
            <p class="meta">
              <span>{commit.author}</span>
              <span class="dot" aria-hidden="true">·</span>
              <span>{LONG.format(commit.time)}</span>
              <span class="dot" aria-hidden="true">·</span>
              <span class="oid">{commit.oid.slice(0, 7)}</span>
            </p>
            {#if origin}<p class="meta">{origin}</p>{/if}
          {/if}
        </header>
        {#if shown.patch.binary}
          <p class="note">{t("historyBinary")}</p>
        {:else if shown.patch.hunks.length === 0}
          {#if !origin}<p class="note">{t("historyNoTextChanges")}</p>{/if}
        {:else}
          <div class="diff" style:--digits={digits}>
            {#each shown.patch.hunks as hunk, h (h)}
              {#if h > 0 || hunk.skipped > 0}<div class="gap" aria-hidden="true"></div>{/if}
              {#each hunk.lines as line, l (l)}
                <!-- One line of markup: the text keeps its white space, and so would the template's. -->
                <div class="line {line.kind}"><span class="num">{line.old ?? ""}</span><span class="num">{line.new ?? ""}</span><span class="sign">{SIGN[line.kind]}</span><span class="text">{#each segmentsOf(line) as s, k (k)}{#if s.changed}<mark>{s.text}</mark>{:else}{s.text}{/if}{/each}</span></div>
              {/each}
            {/each}
            {#if shown.truncated}<div class="gap" aria-hidden="true"></div>{/if}
          </div>
          {#if shown.truncated}<p class="note">{t("historyTruncated")}</p>{/if}
        {/if}
      </div>
    {/if}
  </div>

  <div
    bind:this={list}
    class="list"
    class:scrolled={listScrolled}
    class:no-active={activeId === undefined}
    role="listbox"
    tabindex="0"
    aria-label={t("ariaHistoryList")}
    aria-activedescendant={activeId}
    onkeydown={onListKeydown}
    onclick={onListClick}
    onscroll={() => (listScrolled = (list?.scrollTop ?? 0) > 0)}
  >
    {#each entries as entry, i (entry.id)}
      <div
        id="{uid}-{i}"
        class="entry"
        class:selected={entry.id === fileHistory.selected}
        role="option"
        aria-selected={entry.id === fileHistory.selected}
        data-index={i}
      >
        {#if entry.commit}
          <span class="subject">{entry.commit.subject || entry.commit.oid.slice(0, 7)}</span>
          <span class="when"
            >{SHORT[timeStyle(entry.commit.time, today)].format(entry.commit.time)}{#if severalAuthors}{" · "}{entry.commit.author}{/if}</span
          >
        {:else}
          <span class="subject">{t("historyUncommitted")}</span>
        {/if}
      </div>
    {/each}
  </div>
</div>

<style>
  /* Over the document, below the strip: the document stays as it was, scrolled where it was. */
  .history {
    position: absolute;
    inset: var(--header-h) 0 0 0;
    z-index: 1;
    display: flex;
    background: var(--c-bg);
  }

  .pane {
    flex: 1;
    min-width: 0;
    overflow-x: hidden;
    overflow-y: auto;
    scrollbar-gutter: stable;
  }

  .pane:focus-visible {
    outline: none;
  }

  /* The document's column: the changes stand where its text does. */
  .column {
    box-sizing: content-box;
    display: flex;
    flex-direction: column;
    gap: 20px;
    max-width: var(--content-max);
    margin: 0 auto;
    padding: var(--content-pad-top) var(--content-pad-x) 48px;
  }

  /* A code file's changes take the code view's measure (DESIGN §6). */
  .column.wide {
    max-width: max(var(--content-max), var(--code-max));
  }

  .head {
    display: flex;
    flex-direction: column;
    gap: 4px;
    user-select: text;
    -webkit-user-select: text;
    cursor: auto;
  }

  .title {
    margin: 0;
    color: var(--c-text-strong);
    font-size: var(--fs-h3);
    font-weight: var(--fw-heading);
    line-height: var(--lh-heading);
    overflow-wrap: anywhere;
  }

  .meta {
    display: flex;
    flex-wrap: wrap;
    gap: 0 6px;
    margin: 0;
    color: var(--c-text-muted);
    font-size: var(--fs-ui);
  }

  .dot,
  .oid {
    color: var(--c-text-faint);
  }

  .oid {
    font-family: var(--font-mono);
    font-size: var(--fs-ui-small);
    line-height: inherit;
  }

  .note {
    margin: 0;
    color: var(--c-text-muted);
    font-size: var(--fs-ui);
  }

  /* ── The changes ─────────────────────────────────────────────── */

  .diff {
    border: 1px solid var(--c-border);
    border-radius: var(--radius-m);
    overflow: hidden;
    font-family: var(--font-mono);
    font-size: var(--fs-code);
    line-height: var(--md-code-lh);
    font-variant-ligatures: none;
  }

  .line {
    display: grid;
    grid-template-columns: calc(var(--digits) + 20px) calc(var(--digits) + 12px) 20px minmax(0, 1fr);
    min-height: calc(var(--fs-code) * var(--md-code-lh));
  }

  .line.add {
    background: var(--c-diff-add);
  }

  .line.del {
    background: var(--c-diff-del);
  }

  .num,
  .sign {
    color: var(--c-text-faint);
    font-variant-numeric: tabular-nums;
    text-align: right;
  }

  .num {
    padding-right: 4px;
  }

  .sign {
    text-align: center;
  }

  .text {
    padding-right: 16px;
    color: var(--c-text);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    tab-size: 4;
    user-select: text;
    -webkit-user-select: text;
    cursor: text;
  }

  mark {
    border-radius: 2px;
    color: inherit;
  }

  .add mark {
    background: var(--c-diff-add-word);
  }

  .del mark {
    background: var(--c-diff-del-word);
  }

  /* Unchanged lines left out: a quiet band with an ellipsis where the numbers stand. */
  .gap {
    display: flex;
    align-items: center;
    height: 22px;
    padding-left: 8px;
    border-block: 1px solid var(--c-border);
    background: var(--c-bg-alt);
    color: var(--c-text-faint);
  }

  .gap::before {
    content: "⋯";
    width: calc(var(--digits) + 12px);
    text-align: right;
  }

  .gap:first-child {
    border-top: 0;
  }

  .gap:last-child {
    border-bottom: 0;
  }

  /* ── The list ────────────────────────────────────────────────── */

  .list {
    flex: none;
    width: var(--history-width);
    max-width: 45%;
    padding: 4px 4px 8px;
    border-left: 1px solid var(--c-border);
    background: var(--c-bg-alt);
    overflow-x: hidden;
    overflow-y: auto;
    transition: box-shadow var(--dur-fast);
  }

  .list.scrolled {
    box-shadow: inset 0 1px var(--c-border);
  }

  /* The selected row carries the ring; the list shows it only with nothing selected. */
  .list:focus-visible {
    outline: none;
  }

  .list.no-active:focus-visible,
  .list:focus-visible .entry.selected {
    outline: 1px solid var(--c-focus);
    outline-offset: -1px;
  }

  .entry {
    display: flex;
    flex-direction: column;
    justify-content: center;
    gap: 1px;
    min-height: 48px;
    padding: 6px var(--tree-pad-x);
    border-radius: var(--radius-s);
    transition: background-color var(--dur-fast);
  }

  .entry:hover {
    background: var(--c-bg-hover);
  }

  .entry.selected {
    background: var(--c-bg-active);
  }

  .subject,
  .when {
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }

  .subject {
    color: var(--c-text);
  }

  .entry.selected .subject {
    color: var(--c-text-strong);
  }

  .when {
    color: var(--c-text-muted);
    font-size: var(--fs-ui-small);
    font-variant-numeric: tabular-nums;
  }
</style>
