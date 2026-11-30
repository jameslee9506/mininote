/**
 * A unified diff as git writes it (`git_diff`, NAV-11), read into the lines the file history
 * shows, with the words that changed inside a line that replaces another. Pure.
 */

export type DiffLineKind = "same" | "add" | "del";

/** [start, end) in UTF-16 units of a line's text. */
export type Range = readonly [number, number];

export interface DiffLine {
  kind: DiffLineKind;
  /** Its number in the file before the change; null for an added line. */
  old: number | null;
  /** Its number after the change; null for a removed line. */
  new: number | null;
  /** The line without its sign and its line break. */
  text: string;
  /** What changed in a removed or added line that reads as an edit of its counterpart. */
  marks: Range[] | null;
}

export interface DiffHunk {
  /** The unchanged lines left out before it: since the hunk before, or since the file's top. */
  skipped: number;
  lines: DiffLine[];
}

export interface Patch {
  hunks: DiffHunk[];
  /** git wrote no lines: the content is binary. */
  binary: boolean;
  /** The highest line number shown, for the width of the number columns. */
  maxLine: number;
}

const HUNK_HEADER = /^@@ -(\d+)(?:,(\d+))? \+(\d+)(?:,(\d+))? @@/;

/**
 * The hunks of a one-file patch. Each hunk takes as many lines as its header counts, so a
 * line of the file that looks like a header ("--- a") stays a line. What lies outside the
 * hunks (the `diff --git` header, rename and mode lines) is skipped.
 */
export function parsePatch(text: string): Patch {
  const rows = text.split("\n");
  if (rows[rows.length - 1] === "") rows.pop();
  const hunks: DiffHunk[] = [];
  const budget = { cells: PATCH_CELLS };
  let binary = false;
  let maxLine = 0;
  /** The first line of the old side after the hunk before. */
  let nextOld = 1;
  let i = 0;
  while (i < rows.length) {
    const row = rows[i++];
    const header = HUNK_HEADER.exec(row);
    if (!header) {
      if (row.startsWith("Binary files ") || row === "GIT binary patch") binary = true;
      continue;
    }
    let leftOld = header[2] === undefined ? 1 : Number(header[2]);
    let leftNew = header[4] === undefined ? 1 : Number(header[4]);
    // A side without lines names the line before the hunk ("-0,0" in a new file).
    let o = Number(header[1]) + (leftOld === 0 ? 1 : 0);
    let n = Number(header[3]) + (leftNew === 0 ? 1 : 0);
    const lines: DiffLine[] = [];
    const skipped = Math.max(0, o - nextOld);
    while (i < rows.length && (leftOld > 0 || leftNew > 0)) {
      const line = rows[i];
      const sign = line.charAt(0);
      const body = line.endsWith("\r") ? line.slice(1, -1) : line.slice(1);
      if (sign === "\\") {
        // "\ No newline at end of file", about the line before it.
      } else if ((sign === " " || line === "") && leftOld > 0 && leftNew > 0) {
        lines.push({ kind: "same", old: o++, new: n++, text: body, marks: null });
        leftOld--;
        leftNew--;
      } else if (sign === "-" && leftOld > 0) {
        lines.push({ kind: "del", old: o++, new: null, text: body, marks: null });
        leftOld--;
      } else if (sign === "+" && leftNew > 0) {
        lines.push({ kind: "add", old: null, new: n++, text: body, marks: null });
        leftNew--;
      } else break;
      i++;
    }
    while (i < rows.length && rows[i].startsWith("\\")) i++;
    nextOld = o;
    maxLine = Math.max(maxLine, o - 1, n - 1);
    markEdits(lines, budget);
    hunks.push({ skipped, lines });
  }
  return { hunks, binary, maxLine };
}

// ── What changed inside a line ───────────────────────────────────────────

/**
 * A token: one Han, Hangul or kana character (a word there is too long a unit: a particle
 * changes a whole eojeol), a run of other letters and digits, a run of blanks, or any other
 * character.
 */
const TOKEN = /[\p{Script=Han}\p{Script=Hangul}\p{Script=Hiragana}\p{Script=Katakana}]|[\p{L}\p{N}\p{M}_]+|\s+|./gsu;
const BLANK = /^\s/;
/** Below this share of their text in common, two lines are a rewrite: nothing is marked in them. */
const MIN_SAME = 0.4;
/** The largest table compared for one pair of lines; past it, only the ends they share count. */
const PAIR_CELLS = 250_000;
/** All the tables of one patch together. */
const PATCH_CELLS = 4_000_000;

/**
 * In each run of removed lines followed by added ones, the n-th added line is taken as the
 * edit of the n-th removed one, and both get the ranges that changed, if they read as one.
 */
function markEdits(lines: DiffLine[], budget: { cells: number }): void {
  let i = 0;
  while (i < lines.length) {
    if (lines[i].kind !== "del") {
      i++;
      continue;
    }
    const start = i;
    while (i < lines.length && lines[i].kind === "del") i++;
    const mid = i;
    while (i < lines.length && lines[i].kind === "add") i++;
    for (let k = 0; k < Math.min(mid - start, i - mid); k++) {
      const del = lines[start + k];
      const add = lines[mid + k];
      const marks = changedRanges(del.text, add.text, budget);
      if (marks) [del.marks, add.marks] = marks;
    }
  }
}

/**
 * The ranges of `a` and of `b` that differ, word by word, when `b` reads as an edit of `a`;
 * null when they are the same, or have too little in common. Changes that only blanks
 * separate are one range.
 */
export function changedRanges(a: string, b: string, budget = { cells: PAIR_CELLS }): [Range[], Range[]] | null {
  if (a === b || a === "" || b === "") return null;
  const ta = a.match(TOKEN) ?? [];
  const tb = b.match(TOKEN) ?? [];
  let head = 0;
  while (head < ta.length && head < tb.length && ta[head] === tb[head]) head++;
  let tail = 0;
  while (tail < ta.length - head && tail < tb.length - head && ta[ta.length - 1 - tail] === tb[tb.length - 1 - tail]) tail++;
  const n = ta.length - head - tail;
  const m = tb.length - head - tail;
  const keepA = ta.map((_, x) => x < head || x >= ta.length - tail);
  const keepB = tb.map((_, y) => y < head || y >= tb.length - tail);
  const cells = (n + 1) * (m + 1);
  if (n > 0 && m > 0 && cells <= PAIR_CELLS && cells <= budget.cells) {
    budget.cells -= cells;
    keepCommon(ta, tb, head, n, m, keepA, keepB);
  }
  let same = 0;
  let solidA = 0;
  let solidB = 0;
  ta.forEach((t, x) => {
    if (BLANK.test(t)) return;
    solidA += t.length;
    if (keepA[x]) same += t.length;
  });
  for (const t of tb) if (!BLANK.test(t)) solidB += t.length;
  if (same < MIN_SAME * Math.max(solidA, solidB)) return null;
  return [rangesOf(a, ta, keepA), rangesOf(b, tb, keepB)];
}

/**
 * Marks as kept the longest common subsequence of `a` and `b` between `off` and their
 * shared ends (`n` and `m` tokens long).
 */
function keepCommon(a: string[], b: string[], off: number, n: number, m: number, keepA: boolean[], keepB: boolean[]): void {
  // len[x * w + y]: the longest common subsequence of a[off + x..] and b[off + y..].
  const w = m + 1;
  const len = new Uint32Array((n + 1) * w);
  for (let x = n - 1; x >= 0; x--) {
    for (let y = m - 1; y >= 0; y--) {
      len[x * w + y] = a[off + x] === b[off + y] ? len[(x + 1) * w + y + 1] + 1 : Math.max(len[(x + 1) * w + y], len[x * w + y + 1]);
    }
  }
  let x = 0;
  let y = 0;
  while (x < n && y < m) {
    if (a[off + x] === b[off + y]) {
      keepA[off + x] = keepB[off + y] = true;
      x++;
      y++;
    } else if (len[(x + 1) * w + y] >= len[x * w + y + 1]) x++;
    else y++;
  }
}

/**
 * The ranges of the tokens not kept, joined across blanks. A range starts and ends at a
 * character that is not blank, unless it holds nothing else.
 */
function rangesOf(text: string, tokens: string[], keep: boolean[]): Range[] {
  const out: [number, number][] = [];
  let pos = 0;
  /** Only blanks were kept since the last changed token. */
  let bridge = false;
  tokens.forEach((t, x) => {
    if (!keep[x]) {
      const last = out[out.length - 1];
      if (last && bridge) last[1] = pos + t.length;
      else out.push([pos, pos + t.length]);
      bridge = true;
    } else if (!BLANK.test(t)) bridge = false;
    pos += t.length;
  });
  return out.map(([from, to]) => {
    let start = from;
    let end = to;
    while (start < end && BLANK.test(text[start])) start++;
    while (end > start && BLANK.test(text[end - 1])) end--;
    return start < end ? [start, end] : [from, to];
  });
}

export interface Segment {
  text: string;
  changed: boolean;
}

/** A line's text in runs, marked where it changed. */
export function segmentsOf(line: DiffLine): Segment[] {
  if (!line.marks || line.marks.length === 0) return [{ text: line.text, changed: false }];
  const out: Segment[] = [];
  let pos = 0;
  for (const [start, end] of line.marks) {
    if (start > pos) out.push({ text: line.text.slice(pos, start), changed: false });
    out.push({ text: line.text.slice(start, end), changed: true });
    pos = end;
  }
  if (pos < line.text.length) out.push({ text: line.text.slice(pos), changed: false });
  return out;
}
