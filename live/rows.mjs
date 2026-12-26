// A file as people see it: the lines from 2018, the ones Loomi cut, the ones it added, and its notes.
// Row: { k: "o" old | "x" cut | "a" added | "m" note, n: line number in 2018 or "+", t: text, c: change number }
import { createHash } from "node:crypto";

export const fromText = (text, change = 0) => text.split("\n").map((t, i) => (change ? { k: "a", n: "+", t, c: change } : { k: "o", n: i + 1, t, c: 0 }));
const real = (r) => r.k === "o" || r.k === "a";
export const textOf = (rows) => rows.filter(real).map((r) => r.t).join("\n");
export const hashOf = (rows) => createHash("sha256").update(textOf(rows)).digest("hex");

/** What has to happen to `rows` for the file to read `text`. null if nothing changes. */
export function plan(rows, text) {
  const live = rows.flatMap((r, i) => (real(r) ? [{ i, t: r.t }] : [])), next = text.split("\n");
  let p = 0; while (p < live.length && p < next.length && live[p].t === next[p]) p++;
  let s = 0; while (s < live.length - p && s < next.length - p && live.at(-1 - s).t === next.at(-1 - s)) s++;
  const gone = live.slice(p, live.length - s), add = next.slice(p, next.length - s);
  if (!gone.length && !add.length) return null;
  const i = gone.length ? gone[0].i : p ? live[p - 1].i + 1 : 0;
  return { i, n: gone.length ? gone.at(-1).i - i + 1 : 0, add };
}
/** Old lines stay visible, struck out. Loomi's own earlier lines are simply replaced. */
export function apply(rows, op, change) {
  const mid = rows.slice(op.i, op.i + op.n).filter((r) => r.k !== "a").map((r) => (r.k === "o" ? { ...r, k: "x", c: change } : r));
  return [...rows.slice(0, op.i), ...mid, ...op.add.map((t) => ({ k: "a", n: "+", t, c: change })), ...rows.slice(op.i + op.n)];
}
export const wrap = (text, pad = "") => { const out = [""]; for (const w of text.split(/\s+/)) (out.at(-1) + w).length > 74 ? out.push(w) : (out[out.length - 1] += (out.at(-1) ? " " : "") + w); return out.map((l) => `${pad}// ${l}`); };
/** Put the reason above a change and the passed test below it. */
export function annotate(rows, change, why, test) {
  const a = rows.findIndex((r) => r.c === change); if (a < 0) return rows;
  let b = a; while (b + 1 < rows.length && rows[b + 1].c === change) b++;
  const pad = rows[a].t.match(/^ */)[0], note = (t) => ({ k: "m", n: "+", t, c: change });
  return [...rows.slice(0, a), ...wrap(why, pad).map(note), ...rows.slice(a, b + 1), ...(test ? [note(`${pad}// test passed: ${test.replaceAll("_", " ")}`)] : []), ...rows.slice(b + 1)];
}
export const wire = (rows) => rows.map((r) => [r.k, r.n, r.t]);
