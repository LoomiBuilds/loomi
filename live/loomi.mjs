// Loomi, live. An AI works on the 2018 code in a sandbox, and everyone on the site and on GitHub watches.
//
//   LOOMI_LIVE=1            turn it on (off by default, and it spends nothing while off)
//   LOOMI_DAILY_USD=5       the most it may spend in a day. A fifth is for the chat (counted in chat.mjs), the rest is for
//                           building, and Anthropic enforces that part: at the cap, Loomi stops.
//   LOOMI_GAP_MINUTES=10    rest between changes
//   GITHUB_REPO, GITHUB_TOKEN   where its work goes. Without them it only shows on the site.
//
// A change only counts if this file agrees: every test passes, no old test is gone, and the code that
// passed is exactly the code people are looking at.
import { createReadStream, existsSync, mkdirSync, readFileSync, renameSync, writeFileSync } from "node:fs";
import { createHash } from "node:crypto";
import path from "node:path";
import { fileURLToPath } from "node:url";
import { EDITS } from "../site/edits.js";
import { createChat } from "./chat.mjs";
import { createGithub } from "./github.mjs";
import { AGENT, PLACE } from "./prompt.mjs";
import { annotate, apply, fromText, hashOf, plan, textOf, wire } from "./rows.mjs";
import { manifest, readCheck, startScript } from "./sandbox.mjs";
const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));

const testNames = (text) => [...text.matchAll(/#\[test\]\s*(?:#\[[^\]]*\]\s*)*(?:pub\s+)?fn\s+(\w+)/g)].map((m) => m[1]);
const clip = (s, n) => { s = String(s ?? "").replace(/\s+/g, " ").trim(); return s.length > n ? s.slice(0, n - 1).trimEnd() + "…" : s; };
const today = () => new Date().toISOString().slice(0, 10);
const tomorrow = () => Date.parse(today() + "T00:00:00Z") + 86400000 + 60000;
const words = (content) => (content || []).filter((b) => b.type === "text").map((b) => b.text).join("\n");

/** The code as Loomi left it at the end of the replay: 2018, the first changes, and the tests for them. */
export function firstFiles() {
  const files = {};
  for (const f of JSON.parse(readFileSync(path.join(root, "site", "2018.json"), "utf8")).files) if (/^src\/.*\.rs$/.test(f.name)) files[f.name] = fromText(f.text);
  EDITS.forEach((e, i) => {
    const rows = files[e.file], at = rows.findIndex((r) => r.k === "o" && r.n === e.at);
    e.old.forEach((t, j) => { if (rows[at + j]?.t !== t) throw new Error(`${e.file}:${e.at + j} is not the line this change expects`); });
    files[e.file] = annotate(apply(rows, { i: at, n: e.old.length, add: e.now }, i + 1), i + 1, e.why, e.test);
  });
  files["tests/loomi.rs"] = fromText(readFileSync(path.join(root, "tools", "rust", "loomi.rs"), "utf8").replace(/\r/g, ""), EDITS.length);
  return files;
}

export function create({ data, client, github = null, usdPerDay = 5, gapMs = 600000, sleep = (ms) => new Promise((r) => setTimeout(r, ms)), log = console.log }) {
  const capCents = Math.round(usdPerDay * 100); if (!(capCents >= 50 && capCents <= 10000)) throw new Error("LOOMI_DAILY_USD must be between 0.5 and 100");
  if (!(gapMs >= 0)) throw new Error("LOOMI_GAP_MINUTES must be a number");
  mkdirSync(data, { recursive: true });
  const file = path.join(data, "live.json");
  const state = existsSync(file) ? JSON.parse(readFileSync(file, "utf8")) : { files: firstFiles(), changes: [], passed: 0, day: "", spent: {}, ids: null, synced: false };
  const save = () => { writeFileSync(file + ".tmp", JSON.stringify(state)); renameSync(file + ".tmp", file); };

  // ---------- people watching ----------
  const watchers = new Set(); let draft = null, now = { status: "off", on: null, say: "", until: 0 };
  const picture = () => ({ t: "all", ...now, github: github?.url || null, changes: state.changes, files: Object.fromEntries(Object.entries(draft?.files || state.files).filter(([, r]) => r.some((x) => x.c)).map(([n, r]) => [n, wire(r)])) });
  const send = (res, o) => res.write(`data: ${JSON.stringify(o)}\n\n`);
  const tell = (o) => { for (const w of watchers) send(w, o); };
  const set = (o) => { now = { ...now, ...o }; tell(now.status === "working" ? picture() : { t: "now", ...now }); }; // waking up sends everything, so pages can switch over from the replay
  function watch(req, res) {
    if (watchers.size >= 3000) { res.writeHead(503); return res.end(); }
    res.writeHead(200, { "content-type": "text/event-stream", "cache-control": "no-store", "x-accel-buffering": "no" });
    send(res, picture()); watchers.add(res); req.on("close", () => watchers.delete(res));
  }
  setInterval(() => { for (const w of watchers) w.write(": still here\n\n"); }, 20000).unref();

  // ---------- GitHub: "building" gets every edit, "main" gets every finished change ----------
  const inRepo = (files) => Object.fromEntries(Object.entries(files).map(([n, r]) => [`loomi/${n}`, textOf(r)]));
  const worklog = () => `# What Loomi has built\n\nEvery change here passed all the tests before it was kept. Prototype code, not reviewed by an expert and not for real money.\n\n${[...state.changes].reverse().map((c) => `## ${c.n}. ${c.title}\n\n${c.at.slice(0, 16).replace("T", " ")} UTC, \`${c.file}\`, ${c.passed} tests passing\n\n${c.why}\n\nTest: \`${c.test}\`\n${c.said?.length ? `\nWhat Loomi said while working:\n\n${c.said.map((s) => `> ${s}\n`).join("\n")}` : ""}`).join("\n")}`;
  const everything = () => ({ ...inRepo(state.files), "loomi/Cargo.toml": manifest("../tools/rust"), "loomi/WORKLOG.md": worklog() });
  async function sync() { if (github && !state.synced && (await github.push("main", "the code so far", everything()))) { state.synced = true; save(); } }
  function pushEdit(f) { github?.push("building", clip(draft.said.at(-1) || `working on ${f}`, 200), inRepo({ [f]: draft.files[f] })); }
  function pushChange(c, files) {
    if (!github) return; const all = { ...inRepo(files), "loomi/WORKLOG.md": worklog() }, message = `${c.title}\n\n${c.why}\n\nTest: ${c.test}. ${c.passed} tests passing.`;
    github.push("main", message, all).then((ok) => { if (!ok) { state.synced = false; save(); } }); github.push("building", message, all);
  }

  // ---------- one change ----------
  const change = () => EDITS.length + state.changes.length + 1;
  const local = (p) => { const m = /^(?:\/workspace\/loom\/)?((?:src|tests)\/[\w/]+\.rs)$/.exec(p || ""); return m && m[1]; };
  const fresh = () => ({ files: { ...state.files }, touched: new Set(), failed: new Set(), said: [], check: null, published: false });
  function edited(name, input) {
    const f = local(input.file_path ?? input.path); if (!f) return;
    const rows = draft.files[f] || [], text = textOf(rows); let next;
    draft.check = null; // whatever passed before, passed on different code
    if (name === "write") next = String(input.content ?? input.file_text ?? "");
    else {
      const from = input.old_string ?? input.old_str, to = String(input.new_string ?? input.new_str ?? "");
      if (typeof from !== "string" || !from || !text.includes(from)) return log(`couldn't follow an edit to ${f} (fields: ${Object.keys(input)}), so publishing is refused until the file is rewritten`);
      next = input.replace_all ? text.replaceAll(from, () => to) : text.replace(from, () => to);
    }
    const op = plan(rows, next); if (!op) return;
    draft.files = { ...draft.files, [f]: apply(rows, op, change()) }; draft.touched.add(f);
    now.on = f; tell({ t: "edit", file: f, ...op }); pushEdit(f);
  }
  function checked(out) {
    const c = readCheck(out); if (!c.done) return;
    draft.check = c; for (const [t, ok] of Object.entries(c.tests)) if (!ok) draft.failed.add(t);
    tell({ t: "test", ok: c.ok, passed: c.passed, failed: c.failed });
  }
  /** Why a change can't be kept, or "" if it can. */
  function problem(p) {
    const c = draft.check, names = (files) => Object.values(files).flatMap((r) => testNames(textOf(r))), after = new Set(names(draft.files));
    if (!draft.touched.size) return "nothing has changed yet.";
    if (![p.title, p.why, p.test].every((x) => typeof x === "string" && x.trim())) return "title, why and test are all needed.";
    if (!c) return "run bash /workspace/check.sh after your last edit, then publish.";
    if (!c.ok || c.failed) return `the last check did not pass (${c.failed} failing).`;
    if (!Object.keys(c.files).length) return "the end of the check's output was cut off. Run exactly: bash /workspace/check.sh (nothing piped after it), then publish.";
    const odd = [...new Set([...Object.keys(draft.files), ...Object.keys(c.files)])].filter((f) => c.files[f] !== (draft.files[f] && hashOf(draft.files[f])));
    if (odd.length) return `people are looking at a different version of ${odd.join(", ")} than the one you tested. Write the whole file again with the write tool, run the check, then publish.`;
    const gone = names(state.files).filter((t) => !after.has(t)); if (gone.length) return `these tests were there before and are gone: ${gone.join(", ")}. Put them back.`;
    if (c.passed < state.passed) return `${c.passed} tests ran, and ${state.passed} ran last time. None should be lost.`;
    if (!c.tests[p.test]) return `there is no passing test called ${p.test}.`;
    if (p.kind === "fix" && !draft.failed.has(p.test)) return `for a fix, ${p.test} has to be seen failing first. Undo the fix, run the check, put it back and run it again. If this wasn't broken before, publish it as an addition.`;
    return "";
  }
  function publish(p) {
    const no = problem(p); if (no) { log("not published:", no); return { text: `Not published: ${no}`, error: true }; }
    const n = change(), touched = [...draft.touched], main = touched.find((f) => f.startsWith("src/")) || touched[0], why = clip(p.why, 240);
    state.files = { ...draft.files, [main]: annotate(draft.files[main], n, why, p.test) }; state.passed = draft.check.passed;
    const c = { n, at: new Date().toISOString(), file: main, title: clip(p.title, 90), why, test: p.test, kind: p.kind, passed: state.passed, said: draft.said };
    state.changes.push(c); draft = { ...fresh(), published: true }; save(); log(`published ${n}: ${c.title}`); tell(picture());
    pushChange(c, Object.fromEntries(touched.map((f) => [f, state.files[f]])));
    return { text: "Published. Everyone can see it. Stop here." };
  }

  async function turn(session, text) {
    const S = client.beta.sessions, calls = new Map(), late = Date.now() + 45 * 60000; let sent = false, started = false, tries = 0;
    draft = fresh();
    const post = (event) => S.events.send(session.id, { events: [event] });
    async function handle(e) {
      if (!e.id || session.seen.has(e.id)) return; session.seen.add(e.id);
      if (e.type.startsWith("agent.") || e.type === "session.status_running") started = true;
      if (e.type === "agent.message") { const t = clip(words(e.content), 420); if (t) { now.say = t; draft.said.push(t); tell({ t: "say", text: t }); } }
      if (e.type === "agent.tool_use") {
        const i = e.input || {}, f = local(i.file_path ?? i.path); calls.set(e.id, { name: e.name, input: i });
        if (e.evaluated_permission === "ask") await post({ type: "user.tool_confirmation", tool_use_id: e.id, result: "deny", deny_message: "Nobody is here to approve that. Find another way." });
        if (e.name === "read" && draft.files[f]) { now.on = f; tell({ t: "open", file: f, line: Number(i.offset) || 0 }); }
        if (e.name === "bash" && /check\.sh/.test(i.command || "")) tell({ t: "testing" });
      }
      if (e.type === "agent.tool_result") {
        const c = calls.get(e.tool_use_id); calls.delete(e.tool_use_id);
        if (!e.is_error && (c?.name === "edit" || c?.name === "write")) edited(c.name, c.input);
        if (c?.name === "bash" && /check\.sh/.test(c.input.command || "")) checked(words(e.content));
      }
      if (e.type === "agent.custom_tool_use" && (e.evaluated_permission ?? "allow") === "allow") {
        const r = e.name === "publish" ? publish(e.input || {}) : { text: "There is no such tool.", error: true };
        await post({ type: "user.custom_tool_result", custom_tool_use_id: e.id, content: [{ type: "text", text: r.text }], is_error: !!r.error });
      }
      if (e.type === "session.error") log("session error:", clip(JSON.stringify(e.error ?? e), 300));
      if (e.type === "session.status_terminated") return "terminated";
      if (e.type === "session.status_idle" && started && e.stop_reason?.type !== "requires_action") return e.stop_reason?.type || "end_turn";
    }
    for (;;) {
      let stream;
      try {
        stream = await S.events.stream(session.id); // open first, so nothing is missed
        if (!sent) { await post({ type: "user.message", content: [{ type: "text", text }] }); sent = true; }
        else for await (const e of S.events.list(session.id)) { const end = await handle(e); if (end) return end; }
        for await (const e of stream) {
          tries = 0; const end = await handle(e); if (end) return end;
          if (Date.now() > late) { await post({ type: "user.interrupt" }); return "too long"; }
        }
      } catch (e) {
        if (++tries > 6 || (e.status >= 400 && e.status < 500 && ![408, 409, 429].includes(e.status))) throw e;
        log("stream dropped, reconnecting:", e.message);
      } finally { stream?.controller?.abort(); }
      await sleep(Math.min(30000, 1000 * 2 ** tries));
    }
  }

  // ---------- the day, and what it may cost ----------
  async function settle() { // what earlier sessions today really cost. If that can't be read, assume all of it.
    if (state.day !== today()) { state.day = today(); state.spent = {}; }
    for (const [id, was] of Object.entries(state.spent)) if (was.open) {
      try {
        let s = await client.beta.sessions.retrieve(id); const busy = () => s.status === "running" || s.status === "rescheduling";
        if (busy()) { await client.beta.sessions.events.send(id, { events: [{ type: "user.interrupt" }] }); await sleep(5000); s = await client.beta.sessions.retrieve(id); }
        const amount = s.usage?.list_cost?.amount; if (busy() || amount === undefined || !Number.isFinite(Number(amount))) continue;
        state.spent[id] = { cents: Number(amount) + 1, open: false };
      } catch (e) { log("couldn't read a session's cost, so counting its whole budget:", e.message); }
    }
    save(); return Math.floor(capCents - Object.values(state.spent).reduce((a, s) => a + s.cents, 0));
  }
  async function ready() { // made once, then reused. Updated in place when the instructions change.
    const mark = createHash("sha256").update(JSON.stringify([AGENT, PLACE])).digest("hex");
    if (state.ids?.mark === mark) return state.ids;
    const env = state.ids?.env || (await client.beta.environments.create(PLACE)).id;
    const agent = state.ids?.agent ? await client.beta.agents.update(state.ids.agent, { version: state.ids.version, ...AGENT }) : await client.beta.agents.create(AGENT);
    state.ids = { mark, env, agent: agent.id, version: agent.version }; save(); return state.ids;
  }
  async function open(cents) {
    const ids = await ready(), script = path.join(data, "start.sh");
    writeFileSync(script, startScript(Object.fromEntries(Object.entries(state.files).map(([n, r]) => [n, textOf(r)]))));
    const up = await client.beta.files.upload({ file: createReadStream(script) });
    // Async tools stay off on purpose: people follow one thing at a time, and work left running could pass the daily cap.
    const s = await client.beta.sessions.create({
      agent: { type: "agent", id: ids.agent, version: ids.version }, environment_id: ids.env, title: `Loomi ${today()}`,
      budget: { type: "limit", max_list_cost: { amount: String(cents), currency: "USD" } },
      resources: [{ type: "file", file_id: up.id, mount_path: "/start.sh" }],
    });
    state.spent[s.id] = { cents, open: true }; save(); log(`session ${s.id}, up to $${(cents / 100).toFixed(2)}`);
    return { id: s.id, seen: new Set(), turns: 0 };
  }
  const ask = (s) => `${s.turns ? "" : "Set up first: bash /mnt/session/uploads/start.sh\n\n"}Take the next step.\n\nAlready done:\n${[...EDITS.filter((e) => e.test).map((e) => e.why), ...state.changes.map((c) => `${c.title} (${c.file})`)].map((t) => `- ${t}`).join("\n")}`;

  let stopped = false;
  async function run() {
    let session = null, misses = 0, trouble = 0;
    while (!stopped) {
      try {
        await sync();
        if (state.day !== today()) { session = null; misses = 0; }
        if (!session) {
          const left = await settle();
          if (left < 25 || misses >= 3) { misses = 0; const until = tomorrow(); set({ status: "asleep", until, say: "" }); log("asleep until", new Date(until).toISOString()); await sleep(until - Date.now()); continue; }
          session = await open(left);
        }
        set({ status: "working", until: 0 });
        const end = await turn(session, ask(session)), kept = draft.published; session.turns++; draft = null; trouble = 0; log("turn ended:", end, kept ? "with a change" : "without one");
        if (kept) misses = 0; else { misses++; session = null; tell(picture()); } // unfinished work is dropped, and the next session starts from the last good code
        if (end !== "end_turn") session = null;
        if (end === "budget_reached") continue;
        set({ status: "resting", until: Date.now() + gapMs, say: "" }); await sleep(gapMs);
      } catch (e) {
        draft = null; session = null; log("trouble:", e.status || "", e.message);
        if (e.status === 401 || e.status === 403) { set({ status: "off", until: 0, say: "" }); tell(picture()); log("sign-in was refused, so Loomi is off until the server restarts"); return; }
        const wait = Math.min(3600000, 60000 * 2 ** trouble++); set({ status: "resting", until: Date.now() + wait, say: "" }); tell(picture()); await sleep(wait);
      }
    }
  }
  return { watch, run, picture, state, tell, stop: () => { stopped = true; } };
}

/** Used by server.js. Without LOOMI_LIVE=1 the site still works and shows the replay. */
export async function start(data, env = process.env) {
  const on = env.LOOMI_LIVE === "1"; let client = null;
  if (on) client = new (await import("@anthropic-ai/sdk")).default();
  const github = env.GITHUB_TOKEN && env.GITHUB_REPO ? createGithub({ token: env.GITHUB_TOKEN, repo: env.GITHUB_REPO }) : null;
  const usd = Number(env.LOOMI_DAILY_USD || 5);
  const loomi = create({ data, client, github, usdPerDay: usd * 0.8, gapMs: Number(env.LOOMI_GAP_MINUTES || 10) * 60000 });
  const about = () => ({ status: loomi.picture().status, changes: loomi.state.changes.slice(-12).map((c) => c.title).join("; ") });
  loomi.chat = createChat({ data, client, usdPerDay: usd * 0.2, about, tell: loomi.tell });
  if (on) loomi.run().catch((e) => console.error("loomi stopped:", e)); else console.log("loomi is not live (LOOMI_LIVE is not 1), so the site shows the replay");
  return loomi;
}
