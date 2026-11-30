import { describe, expect, it } from "vitest";
import { siblingRange, siblingStep } from "./treeSelection";

/** Visible rows from paths in display order; the depth and the parent come from the path. */
function rows(...paths: string[]) {
  const list = paths.map((path) => {
    const cut = path.lastIndexOf("/");
    return { node: { path, parent: cut < 0 ? "" : path.slice(0, cut), depth: path.split("/").length - 1 } };
  });
  return { list, index: new Map(list.map((r, i) => [r.node.path, i])) };
}

// a/ is open, with a/x.md and a/y/ (open, holding a/y/z.md); b.md and c.md follow at the top.
const tree = rows("a", "a/x.md", "a/y", "a/y/z.md", "b.md", "c.md");

describe("siblingRange", () => {
  it("takes the rows of one folder between two of them, over an open subfolder", () => {
    expect(siblingRange(tree.list, tree.index, "a", "c.md")).toEqual(["a", "b.md", "c.md"]);
    expect(siblingRange(tree.list, tree.index, "c.md", "a")).toEqual(["a", "b.md", "c.md"]);
    expect(siblingRange(tree.list, tree.index, "a/x.md", "a/y")).toEqual(["a/x.md", "a/y"]);
    expect(siblingRange(tree.list, tree.index, "b.md", "b.md")).toEqual(["b.md"]);
  });

  it("refuses rows of different folders, or a row that is not shown", () => {
    expect(siblingRange(tree.list, tree.index, "a/x.md", "c.md")).toBeNull();
    expect(siblingRange(tree.list, tree.index, "a/y/z.md", "a/x.md")).toBeNull();
    expect(siblingRange(tree.list, tree.index, "gone.md", "c.md")).toBeNull();
  });
});

describe("siblingStep", () => {
  it("steps to the next row of the same folder, over open subfolders", () => {
    expect(siblingStep(tree.list, 0, 1)).toBe(4);
    expect(siblingStep(tree.list, 4, -1)).toBe(0);
    expect(siblingStep(tree.list, 1, 1)).toBe(2);
    expect(siblingStep(tree.list, 2, -1)).toBe(1);
  });

  it("stops at the folder's first and last row", () => {
    expect(siblingStep(tree.list, 0, -1)).toBeNull();
    expect(siblingStep(tree.list, 5, 1)).toBeNull();
    expect(siblingStep(tree.list, 2, 1)).toBeNull();
    expect(siblingStep(tree.list, 1, -1)).toBeNull();
    expect(siblingStep(tree.list, 3, 1)).toBeNull();
  });
});
