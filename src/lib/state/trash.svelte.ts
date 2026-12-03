/**
 * The app's trash (TREE-23): what the sidebar's trash row counts and its list shows, and
 * deleting from it for good. Bringing an entry back is a file operation of the vault store
 * (`vault.restoreTrashed`), which undo can take back.
 */
import { isIpcError, trashDelete, trashList } from "../ipc/commands";
import { t } from "../i18n";
import type { TrashItem, VaultInfo } from "../types";
import { fileKindOf, titleOf } from "../utils/names";
import { basename, nfc } from "../utils/path";
import { ui } from "./ui.svelte";
import { vault } from "./vault.svelte";

/** An entry's name as the tree shows it: a note without its ".md". */
export function trashTitle(item: TrashItem): string {
  const name = nfc(basename(item.path));
  return item.kind === "dir" ? name : titleOf(name, fileKindOf(name));
}

class TrashStore {
  /** The entries of the open vault's trash, the newest first, as the last listing gave them. */
  items = $state.raw<TrashItem[]>([]);
  /** The vault `items` belong to: another one's never show. */
  #info: VaultInfo | null = null;
  /** Only the answer to the latest listing is taken. */
  #seq = 0;

  /** Reads the open vault's trash again; the backend deletes what is past its 30 days first. */
  load = async (): Promise<void> => {
    const info = vault.info;
    const seq = ++this.#seq;
    if (info !== this.#info) {
      this.#info = info;
      this.items = [];
    }
    if (!info) return;
    try {
      const items = await trashList();
      if (seq === this.#seq && vault.info === info) this.items = items;
    } catch (e) {
      if (seq !== this.#seq || vault.info !== info || isIpcError(e, "no_vault") || isIpcError(e, "root_unavailable")) return;
      console.error("trash: listing failed", e);
      ui.notify(t("errGeneric"));
    }
  };

  /** Deletes `item` for good, once the user agrees. */
  deleteForever = async (item: TrashItem): Promise<void> => {
    const info = vault.info;
    if (!info) return;
    const name = trashTitle(item);
    if (!(await ui.confirm(t("confirmDeleteTrashed", { name })))) return;
    await this.#delete([item.id], info, t("errTrash", { name }));
  };

  /** Deletes everything in the trash for good, once the user agrees: what the list showed then. */
  empty = async (): Promise<void> => {
    const info = vault.info;
    if (!info) return;
    await this.load();
    const ids = this.items.map((item) => item.id);
    if (ids.length === 0 || vault.info !== info) return;
    if (!(await ui.confirm(t("confirmEmptyTrash"), t("emptyTrash")))) return;
    await this.#delete(ids, info, t("errEmptyTrash"));
  };

  async #delete(ids: string[], info: VaultInfo, failure: string): Promise<void> {
    if (vault.info !== info) return;
    try {
      await trashDelete(ids, info.epoch);
    } catch (e) {
      if (vault.info !== info) return;
      console.error("trash: delete failed", e);
      ui.notify(failure);
    }
    await this.load();
  }
}

export const trash = new TrashStore();
