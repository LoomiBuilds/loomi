// Runs Loomi's live engine with a pretend AI and a pretend GitHub. Free, offline, and nothing leaves this computer.
import assert from "node:assert/strict";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import os from "node:os";
import path from "node:path";
import { create, firstFiles } from "../live/loomi.mjs";
import { createGithub } from "../live/github.mjs";
import { annotate, apply, fromText, hashOf, plan, textOf } from "../live/rows.mjs";
import { manifest, startScript } from "../live/sandbox.mjs";

export const F = "/workspace/loom/";
/** A pretend Anthropic client. `script(turn, box)` returns the events of each turn; box.files is the sandbox's own copy. */
export function pretend(script, { cost = 100 } = {}) {
  const box = { files: null, tests: {}, sent: [], sessions: [], n: 0 }; let wake, turn = 0; const id = () => `e${++box.n}`;
  const text = (t) => [{ type: "text", text: t }];
  const make = {
    say: (t) => [{ id: id(), type: "agent.message", content: text(t) }],
    edit(file, a, b) { box.files[file] = box.files[file].replace(a, () => b); return make.tool("edit", { file_path: F + file, old_string: a, new_string: b }, "ok"); },
    write(file, t) { box.files[file] = t; return make.tool("write", { file_path: F + file, content: t }, "ok"); },
    read: (file) => make.tool("read", { file_path: F + file }, box.files[file]),
    tool(name, input, out, more = {}) { const i = id(); return [{ id: i, type: "agent.tool_use", name, input, evaluated_permission: "allow" }, { id: id(), type: "agent.tool_result", tool_use_id: i, content: text(out), is_error: false, ...more }]; },
    check(tests, pass = Object.values(tests).every(Boolean)) {
      const out = [...Object.entries(tests).map(([t, ok]) => `test ${t} ... ${ok ? "ok" : "FAILED"}`), ...Object.entries(box.files).map(([f, t]) => `LOOMI-FILE ${hashOf(fromText(t))}  ${f}`), `LOOMI-CHECK ${pass ? "PASS" : "FAIL"}`].join("\n");
      return make.tool("bash", { command: "bash /workspace/check.sh" }, out);
    },
    publish: (o) => [{ id: id(), type: "agent.custom_tool_use", name: "publish", input: { title: "A change", why: "Because.", kind: "addition", test: "new_one", ...o } }, { id: id(), type: "session.status_idle", stop_reason: { type: "requires_action" } }],
    end: (type = "end_turn") => [{ id: id(), type: "session.status_idle", stop_reason: { type } }],
  };
  const client = { beta: {
    environments: { create: async () => ({ id: "env" }) }, agents: { create: async (a) => ((box.agent = a), { id: "agent", version: 1 }) }, files: { upload: async ({ file }) => (file.destroy(), { id: "file" }) },
    sessions: {
      create: async (s) => { box.sessions.push(s); return { id: `s${box.sessions.length}` }; }, retrieve: async () => ({ status: "idle", usage: { list_cost: { amount: String(cost), currency: "USD" } } }),
      events: {
        send: async (_, { events }) => { box.sent.push(...events); for (const e of events) if (e.type === "user.message") wake?.(e); },
        list: async function* () {},
        stream: async () => { const asked = new Promise((r) => (wake = r)); return { controller: { abort() {} }, async *[Symbol.asyncIterator]() { await asked; for await (const e of script(turn++, make, box)) yield* e; } }; },
      },
    },
  } };
  return { client, box };
}
export const texts = (files) => Object.fromEntries(Object.entries(files).map(([n, r]) => [n, textOf(r)]));
if (process.argv[1]?.endsWith("test_live.mjs")) {
  // ---- the rows people see always match the real file
  const words = ["a", "b", "", "c", "  d"]; let rand = 7; const r = (n) => (rand = (rand * 48271) % 2147483647) % n;
  for (let i = 0; i < 400; i++) {
    let rows = fromText(Array.from({ length: r(9) + 1 }, () => words[r(5)]).join("\n")); const was = textOf(rows);
    for (let c = 1; c < 6; c++) { const next = Array.from({ length: r(9) + 1 }, () => words[r(5)]).join("\n"), op = plan(rows, next); if (op) rows = annotate(apply(rows, op, c), c, "why", "t"); assert.equal(textOf(rows), next); }
    assert.equal(rows.filter((x) => x.k === "o" || x.k === "x").map((x) => x.t).join("\n"), was); // 2018 is never lost
  }
  // ---- it starts from exactly the code that was tested
  const base = firstFiles(), want = texts(base); assert.equal(want["tests/loomi.rs"].match(/#\[test\]/g).length, 8);
  assert.match(manifest(), /curve25519-dalek = "4"\n\n\[patch/); assert.ok(startScript(want).includes("cargo test --no-run"));

  const FAR = Symbol(), dir = mkdtempSync(path.join(os.tmpdir(), "loomi-live-")), T = "tests/loomi.rs", E = "src/entry.rs", good = { old_one: true, new_one: true };
  const run = async (script, opt = {}, more = {}) => {
    const p = pretend(script, opt), d = mkdtempSync(path.join(dir, "t")); p.box.files = { ...want }; let naps = 0; const moods = [];
    const l = create({ data: d, client: p.client, usdPerDay: 5, gapMs: 1, log: () => {}, github: more.github, sleep: async () => { moods.push(l.picture().status); if (++naps >= (more.naps || 1)) { l.stop(); throw FAR; } } });
    await l.run().catch((e) => { if (e !== FAR) throw e; }); return { ...p, l, d, moods, answers: p.box.sent.filter((e) => e.type === "user.custom_tool_result").map((e) => e.content[0].text) };
  };
  const test = (box) => box.files[T] + "\n#[test]\nfn new_one() {}\n", line = want[E].split("\n").find((l) => l.length > 20);

  // ---- a good change is kept, saved, and pushed
  const hub = []; let sha = 0; const fetchImpl = async (url, o) => { const p = url.split("/repos/a/b")[1], b = o.body && JSON.parse(o.body); hub.push([o.method, p, b]); const ok = (j) => ({ ok: true, status: 200, json: async () => j });
    if (p.includes("/git/ref/heads/building") && !hub.some(([m, , x]) => m === "POST" && x?.ref)) return { ok: false, status: 404 }; if (p.includes("/git/ref/")) return ok({ object: { sha: "h" } }); if (o.method === "GET") return ok({ tree: { sha: "base" } }); return ok({ sha: "n" + ++sha }); };
  let a = await run(async function* (n, m, box) { yield m.say("hi"); yield m.read(E); yield m.write(T, test(box)); yield m.edit(E, line, line + "\n// more $& text"); yield m.check(good); yield m.publish(); yield m.end(); }, {}, { github: createGithub({ token: "SECRET", repo: "a/b", fetchImpl, log: () => {} }) });
  assert.deepEqual(a.answers, ["Published. Everyone can see it. Stop here."]); assert.equal(a.l.state.changes.length, 1); assert.deepEqual(texts(a.l.state.files), a.box.files);
  assert.equal(a.box.sessions[0].budget.max_list_cost.amount, "500"); assert.deepEqual(JSON.parse(readFileSync(path.join(a.d, "live.json"), "utf8")).changes[0].said, ["hi"]);
  await new Promise((r) => setTimeout(r, 50)); const commits = hub.filter(([m, p]) => m === "POST" && p === "/git/commits").map(([, , b]) => b.message); assert.equal(commits.length, 5, String(commits)); // first copy, two edits, then the finished change on both branches
  assert.ok(!hub.some(([, , b]) => JSON.stringify(b || "").includes("SECRET"))); assert.ok(!hub.some(([m, , b]) => m === "DELETE" || b?.force));

  // ---- everything that should be refused is refused
  const no = async (want, script) => { const x = await run(async function* (n, m, box) { yield* script(m, box); yield m.end(); }); assert.match(x.answers[0], want); assert.equal(x.l.state.changes.length, 0); assert.deepEqual(texts(x.l.state.files), want0); }, want0 = want;
  await no(/did not pass/, function* (m, b) { yield m.write(T, test(b)); yield m.check({ old_one: false, new_one: true }); yield m.publish(); });
  await no(/after your last edit/, function* (m, b) { yield m.write(T, test(b)); yield m.check(good); yield m.edit(E, line, line + " "); yield m.publish(); });
  await no(/different version of src\/entry.rs/, function* (m, b) { yield m.write(T, test(b)); b.files[E] += "\n// sneaky"; yield m.check(good); yield m.publish(); });
  await no(/different version of src\/extra.rs/, function* (m, b) { yield m.write(T, test(b)); b.files["src/extra.rs"] = "x"; yield m.check(good); yield m.publish(); });
  await no(/were there before and are gone/, function* (m) { yield m.write(T, "#[test]\nfn new_one() {}"); yield m.check(good); yield m.publish(); });
  await no(/no passing test called/, function* (m, b) { yield m.write(T, test(b)); yield m.check({ old_one: true }); yield m.publish(); });
  await no(/seen failing first/, function* (m, b) { yield m.write(T, test(b)); yield m.check(good); yield m.publish({ kind: "fix" }); });
  await no(/nothing has changed/, function* (m) { yield m.publish(); });
  a = await run(async function* (n, m, b) { yield m.write(T, test(b)); yield m.check({ old_one: true, new_one: false }); yield m.edit(E, line, line + " "); yield m.check(good); yield m.publish({ kind: "fix" }); yield m.end(); }); assert.equal(a.l.state.changes.length, 1); // seen failing, then fixed

  // ---- money: the next session only gets what's left of the day, and at the cap it sleeps
  a = await run(async function* (n, m) { yield m.say("hm"); yield m.end("budget_reached"); }, { cost: 300 }); assert.deepEqual(a.box.sessions.map((s) => s.budget.max_list_cost.amount), ["500", "199"]); assert.equal(a.moods[0], "asleep");
  assert.throws(() => create({ data: dir, client: null, usdPerDay: 5000 })); assert.throws(() => create({ data: dir, client: null, usdPerDay: NaN }));
  // ---- a tool that asks for approval is turned down, and web access is off
  a = await run(async function* (n, m) { yield [{ ...m.tool("bash", { command: "x" }, "")[0], evaluated_permission: "ask" }]; yield m.end(); }); assert.equal(a.box.sent.find((e) => e.type === "user.tool_confirmation").result, "deny"); assert.equal(a.box.agent.tools[0].configs.every((c) => c.enabled === false), true);
  rmSync(dir, { recursive: true, force: true }); console.log("live engine: ok"); process.exit(0);
}
