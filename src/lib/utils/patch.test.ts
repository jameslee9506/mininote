import { describe, expect, it } from "vitest";
import { changedRanges, parsePatch, segmentsOf, type DiffLine } from "./patch";

/** `[kind, old, new, text]` of each line. */
const rows = (lines: DiffLine[]) => lines.map((l) => [l.kind, l.old, l.new, l.text]);

describe("parsePatch", () => {
  it("numbers the lines of both sides and skips the header", () => {
    const patch = parsePatch(
      [
        "diff --git a/n.md b/n.md",
        "index 1..2 100644",
        "--- a/n.md",
        "+++ b/n.md",
        "@@ -3,4 +3,4 @@ heading",
        " three",
        "-four",
        "-- dash",
        "+4",
        "+--- rule",
        " five",
        "",
      ].join("\n"),
    );
    expect(patch.binary).toBe(false);
    expect(patch.hunks).toHaveLength(1);
    expect(patch.hunks[0].skipped).toBe(2);
    expect(rows(patch.hunks[0].lines)).toEqual([
      ["same", 3, 3, "three"],
      ["del", 4, null, "four"],
      ["del", 5, null, "- dash"],
      ["add", null, 4, "4"],
      ["add", null, 5, "--- rule"],
      ["same", 6, 6, "five"],
    ]);
    expect(patch.maxLine).toBe(6);
  });

  it("reads a new file, the gaps between hunks and the missing final newline", () => {
    const added = parsePatch("new file mode 100644\n@@ -0,0 +1,2 @@\n+one\n+two\n\\ No newline at end of file\n");
    expect(rows(added.hunks[0].lines)).toEqual([
      ["add", null, 1, "one"],
      ["add", null, 2, "two"],
    ]);
    expect(added.hunks[0].skipped).toBe(0);

    const two = parsePatch("@@ -1 +1 @@\n-a\n+b\n@@ -10,2 +10,2 @@\n x\r\n-y\r\n+z\r\n");
    expect(two.hunks.map((h) => h.skipped)).toEqual([0, 8]);
    expect(rows(two.hunks[1].lines)).toEqual([
      ["same", 10, 10, "x"],
      ["del", 11, null, "y"],
      ["add", null, 11, "z"],
    ]);
  });

  it("tells binary content", () => {
    const patch = parsePatch("diff --git a/x.png b/x.png\nBinary files a/x.png and b/x.png differ\n");
    expect(patch).toEqual({ hunks: [], binary: true, maxLine: 0 });
  });

  it("marks the words a replaced line changed", () => {
    const patch = parsePatch("@@ -1 +1 @@\n-I like red apples\n+I love green apples\n");
    const [del, add] = patch.hunks[0].lines;
    expect(del.marks).toEqual([[2, 10]]);
    expect(add.marks).toEqual([[2, 12]]);
    expect(segmentsOf(add)).toEqual([
      { text: "I ", changed: false },
      { text: "love green", changed: true },
      { text: " apples", changed: false },
    ]);
  });
});

describe("changedRanges", () => {
  it("compares Hangul by syllable", () => {
    // A particle changes: only its syllable is marked, not the whole word.
    const a = "\uC0AC\uACFC\uB97C \uBA39\uC5C8\uB2E4";
    const b = "\uC0AC\uACFC\uAC00 \uBA39\uC5C8\uB2E4";
    expect(changedRanges(a, b)).toEqual([[[2, 3]], [[2, 3]]]);
  });

  it("marks a task box and an insertion", () => {
    expect(changedRanges("- [ ] task", "- [x] task")).toEqual([[[3, 4]], [[3, 4]]]);
    expect(changedRanges("one two", "one and two")).toEqual([[], [[4, 7]]]);
  });

  it("leaves a rewrite and an identical line unmarked", () => {
    expect(changedRanges("the quick brown fox", "a slow red dog")).toBeNull();
    expect(changedRanges("same", "same")).toBeNull();
    expect(changedRanges("", "new")).toBeNull();
  });
});
