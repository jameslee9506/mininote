/**
 * How the Welcome screen names a recent vault (VAULT-05): the folder's own name, and the
 * folder that holds it, with the home folder written "~" as a terminal writes it. Works on
 * absolute OS paths with either separator, never on a VaultPath; both parts are NFC, for
 * display only.
 */
import { nfc } from "./path";

export interface VaultLabel {
  name: string;
  /** The folder the vault is in; empty for a root such as "/" or "C:\". */
  location: string;
}

/** `home` is the home folder to shorten to "~", or null to show locations whole. */
export function vaultLabel(root: string, home: string | null): VaultLabel {
  const trimmed = root.replace(/[\\/]+$/, "");
  const cut = Math.max(trimmed.lastIndexOf("/"), trimmed.lastIndexOf("\\"));
  if (cut < 0) return { name: nfc(root), location: "" };
  let location = trimmed.slice(0, cut);
  // The parent is a root: "/" or a drive ("C:\"), which keeps its separator.
  if (location === "" || /^[A-Za-z]:$/.test(location)) location = trimmed.slice(0, cut + 1);
  return { name: nfc(trimmed.slice(cut + 1)), location: nfc(shortenHome(location, home)) };
}

function shortenHome(path: string, home: string | null): string {
  const base = home?.replace(/[\\/]+$/, "");
  if (!base) return path;
  if (path === base) return "~";
  const rest = path.slice(base.length);
  return path.startsWith(base) && (rest[0] === "/" || rest[0] === "\\") ? "~" + rest : path;
}
