/**
 * Selecting several rows of the tree (TREE-22). A selection holds the entries of one folder
 * only: a range runs over the rows of that folder between two of them, and the rows of an
 * open subfolder between them are not part of it. Pure functions over the tree's visible rows.
 */
import type { VaultPath } from "../types";

interface Row {
  node: { path: VaultPath; parent: VaultPath; depth: number };
}

/**
 * The rows of one folder from `from` to `to`, both included, in the order they are shown.
 * Null when the two are in different folders or either is not on the list.
 */
export function siblingRange(
  rows: readonly Row[],
  indexOf: ReadonlyMap<VaultPath, number>,
  from: VaultPath,
  to: VaultPath,
): VaultPath[] | null {
  const a = indexOf.get(from);
  const b = indexOf.get(to);
  if (a === undefined || b === undefined) return null;
  const parent = rows[a].node.parent;
  if (rows[b].node.parent !== parent) return null;
  const out: VaultPath[] = [];
  for (let i = Math.min(a, b); i <= Math.max(a, b); i++) if (rows[i].node.parent === parent) out.push(rows[i].node.path);
  return out;
}

/**
 * The index of the row of the same folder next to row `i`, below it (`dir` 1) or above it
 * (-1), over the rows of any open subfolder between them. Null at the folder's first or last row.
 */
export function siblingStep(rows: readonly Row[], i: number, dir: 1 | -1): number | null {
  const own = rows[i]?.node;
  if (own === undefined) return null;
  for (let j = i + dir; j >= 0 && j < rows.length; j += dir) {
    const node = rows[j].node;
    if (node.depth < own.depth) return null; // out of the folder
    if (node.parent === own.parent) return j;
  }
  return null;
}
