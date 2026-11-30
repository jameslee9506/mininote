/**
 * The file history (NAV-11): the commits that changed the open file in git, and the changes
 * of the one selected, shown over the document by FileHistory.svelte. The strip shows its
 * button while git tracks the open file.
 *
 * Calls go one way: this store asks the editor to flush and to let go of the keyboard; the
 * editor never asks it anything.
 */
import { t } from "../i18n";
import { gitDiff, gitHistory, gitTracked } from "../ipc/commands";
import type { GitCommit, GitHistory, VaultPath } from "../types";
import { fileKindOf, titleOf } from "../utils/names";
import { basename, nfc } from "../utils/path";
import { parsePatch, type Patch } from "../utils/patch";
import { within } from "./autosave";
import { editor, SWITCH_FLUSH_MS } from "./editor.svelte";
import { ui } from "./ui.svelte";

/** The entry of the changes not committed yet, in place of a commit's id (which is hex). */
export const UNCOMMITTED = "uncommitted";

/** How long a selection made by a repeating key rests before its changes are read. */
const FOLLOW_MS = 60;
/** The patches kept, for the entries shown last. */
const KEPT_PATCHES = 40;

/** One row of the list: a commit, or the changes not committed yet (`commit` null). */
export interface HistoryEntry {
  id: string;
  commit: GitCommit | null;
}

/** What the changes pane shows: an entry with its patch, read. */
export interface ShownChange extends HistoryEntry {
  patch: Patch;
  /** The patch was cut short. */
  truncated: boolean;
}

const displayName = (path: VaultPath): string => titleOf(nfc(basename(path)), fileKindOf(path));

class FileHistoryStore {
  /** Git tracks the open file: it has a history, and the strip shows the button. */
  available = $state(false);
  /** The file whose history is shown; null while none is. */
  path = $state<VaultPath | null>(null);
  commits = $state.raw<GitCommit[]>([]);
  /** The file has changes not committed yet: they are the list's first entry. */
  changed = $state(false);
  /** The history has been read. Nothing is drawn before. */
  ready = $state(false);
  /** The entry selected in the list. */
  selected = $state<string | null>(null);
  /** The entry whose changes are shown: the selected one once its patch is read. */
  shown = $state.raw<ShownChange | null>(null);

  entries: HistoryEntry[] = $derived([
    ...(this.changed ? [{ id: UNCOMMITTED, commit: null }] : []),
    ...this.commits.map((commit) => ({ id: commit.oid, commit })),
  ]);

  /** The file `check` was asked about last. */
  #checked: VaultPath | null = null;
  #checkSeq = 0;
  /** Bumped when a history opens or closes: what was read for another one is dropped. */
  #seq = 0;
  /** Bumped by every patch asked for: only the last one is shown. */
  #loadSeq = 0;
  #timer: ReturnType<typeof setTimeout> | undefined;
  #patches = new Map<string, ShownChange>();
  /** What had the keyboard when the history opened: it gets it back when the history is closed. */
  #returnFocus: HTMLElement | null = null;

  /**
   * Asks whether git tracks `path`, the open note or code file (null for anything else). The
   * button keeps its state until the answer, so it does not blink between two tracked files.
   */
  check = (path: VaultPath | null): void => {
    this.#checked = path;
    const seq = ++this.#checkSeq;
    if (path === null) {
      this.available = false;
      return;
    }
    gitTracked(path).then(
      (tracked) => {
        if (seq === this.#checkSeq) this.available = tracked;
      },
      () => {
        if (seq === this.#checkSeq) this.available = false;
      },
    );
  };

  /**
   * The window came forward: a commit made meanwhile, in a terminal or another app, shows. The
   * button is asked for again, and a history on screen is read again, keeping its selection.
   */
  recheck = (): void => {
    this.check(this.#checked);
    if (this.path !== null) void this.#reload();
  };

  /** The strip's button: opens the history of `path`, or closes the one shown. */
  toggle = (path: VaultPath | null): void => {
    if (this.path !== null) this.close({ refocus: true });
    else void this.open(path);
  };

  /**
   * Shows the history of `path`. The keyboard leaves the document for the list, and what is
   * typed and not saved yet is saved first, as for a switch to another note: it is part of
   * the changes not committed.
   */
  open = async (path: VaultPath | null): Promise<void> => {
    if (path === null || this.path === path) return;
    const active = document.activeElement;
    this.#returnFocus = active instanceof HTMLElement && active !== document.body ? active : null;
    editor.blur();
    this.#reset();
    this.path = path;
    const seq = this.#seq;
    try {
      await within(editor.flush(), SWITCH_FLUSH_MS);
      const history = await gitHistory(path);
      if (seq !== this.#seq) return;
      this.commits = history.commits;
      this.changed = history.changed;
      this.ready = true;
      this.select(this.entries[0]?.id ?? null, true);
    } catch (e) {
      if (seq !== this.#seq) return;
      console.error("file history failed", e);
      ui.notify(t("errHistory", { name: displayName(path) }));
      this.close();
    }
  };

  /** Hides the history. With `refocus`, what had the keyboard before it opened gets it back. */
  close = (opts?: { refocus?: boolean }): void => {
    if (this.path === null) return;
    this.#reset();
    this.path = null;
    const back = this.#returnFocus;
    this.#returnFocus = null;
    if (opts?.refocus && back?.isConnected) back.focus({ preventScroll: true });
  };

  /**
   * Selects an entry. Its changes are read at once with `now`, else once the selection has
   * rested a moment, so a held arrow key does not read every patch it passes. Until they
   * come, the changes of the entry before stay on screen.
   */
  select = (id: string | null, now = false): void => {
    this.selected = id;
    clearTimeout(this.#timer);
    if (id === null) {
      this.#loadSeq++;
      this.shown = null;
    } else if (now) void this.#load(id);
    else this.#timer = setTimeout(() => void this.#load(id), FOLLOW_MS);
  };

  #reset(): void {
    this.#seq++;
    this.#loadSeq++;
    clearTimeout(this.#timer);
    this.#patches.clear();
    this.commits = [];
    this.changed = false;
    this.ready = false;
    this.selected = null;
    this.shown = null;
  }

  async #load(id: string): Promise<void> {
    const path = this.path;
    const seq = this.#seq;
    const req = ++this.#loadSeq;
    if (path === null) return;
    const kept = this.#patches.get(id);
    if (kept) {
      this.shown = kept;
      return;
    }
    const entry = this.entries.find((e) => e.id === id);
    if (!entry) return;
    try {
      const patch = await gitDiff(path, entry.commit?.oid ?? null);
      if (seq !== this.#seq || req !== this.#loadSeq) return;
      const shown: ShownChange = { ...entry, patch: parsePatch(patch.text), truncated: patch.truncated };
      this.#keep(id, shown);
      this.shown = shown;
    } catch (e) {
      if (seq !== this.#seq || req !== this.#loadSeq) return;
      console.error("file history: patch failed", e);
      ui.notify(t("errHistory", { name: displayName(path) }));
    }
  }

  #keep(id: string, shown: ShownChange): void {
    this.#patches.delete(id);
    this.#patches.set(id, shown);
    if (this.#patches.size > KEPT_PATCHES) {
      const oldest = this.#patches.keys().next().value;
      if (oldest !== undefined) this.#patches.delete(oldest);
    }
  }

  /** Reads the shown history again: new commits come in, and the selection stays where it is. */
  async #reload(): Promise<void> {
    const path = this.path;
    const seq = this.#seq;
    if (path === null || !this.ready) return;
    let history: GitHistory;
    try {
      history = await gitHistory(path);
    } catch (e) {
      console.error("file history: reload failed", e);
      return; // the list stays as it was
    }
    if (seq !== this.#seq) return;
    // The changes not committed are the file's now: never the patch read before.
    this.#patches.delete(UNCOMMITTED);
    this.commits = history.commits;
    this.changed = history.changed;
    const ids = this.entries.map((e) => e.id);
    const keep = this.selected !== null && ids.includes(this.selected) ? this.selected : (ids[0] ?? null);
    if (keep !== this.selected || keep === UNCOMMITTED) this.select(keep, true);
  }
}

export const fileHistory = new FileHistoryStore();
