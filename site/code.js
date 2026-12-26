// The whole site is the 2018 code. Loomi takes it from there.
import { EDITS, NEW_FILES } from "./edits.js";
import { chat } from "./chat.js";
import { face } from "./face.js";
import { LOOMI_WALLET } from "./wallet-address.js";
const $ = (id) => document.getElementById(id), make = (tag, cls = "", text = "") => { const e = document.createElement(tag); e.className = cls; e.textContent = text; return e; };
const calm = matchMedia("(prefers-reduced-motion: reduce)").matches; let fast = location.hash === "#fast";
const json = async (u) => (await fetch(u)).json();
const [old, letter, mine] = await Promise.all([json("2018.json"), json("letter.json"), Promise.all(NEW_FILES.map(async (f) => ({ ...f, text: (await (await fetch(f.url)).text()).replace(/\r/g, "").trimEnd() })))]);
const row = (n, text, cls = "") => { const r = make("div", `l ${cls}` + (/^\s*\/\//.test(text) ? " c" : "")); r.append(make("i", "", n), make("code", "", text)); return r; };
const many = (n, w) => `${n} ${w}${n === 1 ? "" : "s"}`;

// ---- the files, listed down the side ----
const files = {}; let shown = null;
function add(name, depth, rows, first) {
  const s = $("code").appendChild(make("section")), b = $("tree").appendChild(make("button", "", name.split("/").at(-1))); s.hidden = true; s.append(...rows);
  b.style.setProperty("--in", depth); b.append(make("span")); b.onclick = () => { drop(); show(name); scrollTo(0, 0); $("tree").classList.remove("open"); };
  return (files[name] = { name, s, b, rows, first, changes: 0 });
}
const folder = (t, depth = 0) => { const p = $("tree").appendChild(make("p", "", t)); p.style.paddingLeft = 20 + depth * 16 + "px"; return p; };
const kids = (dir) => old.files.filter((f) => f.name.startsWith(dir) && !f.name.slice(dir.length).includes("/")).sort((a, b) => (a.name < b.name ? -1 : 1));
const load = (dir, depth) => kids(dir).forEach((f) => add(f.name, depth, f.text.split("\n").map((t, i) => row(i + 1, t)), true));
folder("loom, March 28, 2018"); folder("src/", 1); folder("bin/", 2); load("src/bin/", 3); load("src/", 2); load("", 1);
const mug = $("tree").appendChild(make("div")); mug.id = "face"; mug.setAttribute("role", "img"); mug.setAttribute("aria-label", "Loomi, a face made from the letters of its name");
const look = face(mug, calm);
const watch = (r) => { const a = r.getBoundingClientRect(), m = mug.getBoundingClientRect(); look((a.left + 200 - m.right) / 200, (a.top - m.top) / 300); }; // eyes on the line being worked on
folder("by loomi").className = "new";
for (const e of EDITS) e.old.forEach((t, i) => { if (files[e.file].rows[e.at - 1 + i].lastChild.textContent !== t) throw new Error(`${e.file}:${e.at + i} is not the line this change expects`); });

function head() {
  const f = files[shown], n = f.s.querySelectorAll(".l").length;
  $("name").textContent = shown; $("info").textContent = f.first ? many(f.rows.length, "line") + (f.changes ? `, ${many(f.changes, "change")} by Loomi` : "") : f.about || `${many(n, "line")}, new`;
  $("git").hidden = !f.first; $("git").href = `https://github.com/anza-xyz/agave/blob/${old.sha}/${shown}`;
}
function show(name) { if (shown) { files[shown].s.hidden = true; files[shown].b.removeAttribute("aria-current"); } shown = name; const f = files[name]; f.s.hidden = false; f.b.setAttribute("aria-current", "true"); if ($("tree").scrollHeight > $("tree").clientHeight) f.b.scrollIntoView({ block: "nearest" }); head(); }

// ---- Loomi moves the page, until you go somewhere yourself ----
let following = true, paused = false, at = null, on = null, over = false;
function drop() { if (following && !over) { following = false; $("follow").hidden = false; } }
addEventListener("wheel", (e) => { if (!e.target.closest?.("#tree, #chat")) drop(); }, { passive: true }); addEventListener("touchmove", (e) => { if (!e.target.closest?.("#chat")) drop(); }, { passive: true });
addEventListener("keydown", (e) => { if (["ArrowUp", "ArrowDown", "PageUp", "PageDown", "Home", "End", " "].includes(e.key) && !e.target.closest?.("button, #chat")) drop(); });
$("pause").onclick = () => { paused = !paused; $("pause").textContent = paused ? "play" : "pause"; };
$("skip").onclick = () => { fast = true; if (paused) $("pause").onclick(); };
$("menu").onclick = () => $("tree").classList.toggle("open");
$("replay").onclick = () => { drop(); show("notes.txt"); scrollTo(0, 0); $("tree").classList.remove("open"); };
const nap = async (ms) => { for (let t = 0; (t < ms && !fast) || paused; ) { await new Promise((r) => setTimeout(r, 30)); if (!paused) t += 30; } };
const goal = (el) => Math.max(0, Math.min(document.documentElement.scrollHeight - innerHeight, el.getBoundingClientRect().top + scrollY - innerHeight * 0.42));
$("follow").onclick = () => { following = true; $("follow").hidden = true; $("tree").classList.remove("open"); if (on) show(on); if (at) scrollTo(0, goal(at)); };
function enter(name) { if (on) files[on].b.classList.remove("here"); on = name; files[name].b.classList.add("here"); if (following && shown !== name) { show(name); scrollTo(0, 0); } }
async function go(el, ms) {
  at = el; watch(el); if (!following) return nap(ms); if (calm || fast) return scrollTo(0, goal(el));
  const from = scrollY, to = goal(el);
  for (let t = 0; t < ms && following && !fast; ) { await new Promise((r) => (document.hidden ? setTimeout(r, 16) : requestAnimationFrame(r))); if (paused) continue; t += 16; const p = Math.min(1, t / ms); scrollTo(0, from + (to - from) * (p < 0.5 ? 4 * p ** 3 : 1 - (2 - 2 * p) ** 3 / 2)); }
}
const doing = (t) => (document.title = `loomi: ${t}`);
async function type(put, text, pace = 1) {
  const r = row("+", "", "add"), c = r.lastChild; put(r); at = r; r.classList.add("typing");
  if (following && r.getBoundingClientRect().top > innerHeight * 0.75) scrollTo(0, goal(r)); watch(r);
  if (!calm) for (let i = 0; i < text.length && !fast; i += pace) { c.textContent = text.slice(0, i + pace); await nap(/[.,?]/.test(text[i]) && pace < 3 ? 110 : 24); }
  c.textContent = text; r.classList.remove("typing"); return r;
}
const wrap = (text, pad = "") => { const out = [""]; for (const w of text.split(" ")) (out.at(-1) + w).length > 74 ? out.push(w) : (out[out.length - 1] += (out.at(-1) ? " " : "") + w); return out.map((l) => `${pad}// ${l}`); };
const say = async (put, text) => { for (const l of wrap(text)) await type(put, l); };
const into = (name) => (r) => files[name].s.append(r);
const linked = (r, label, href) => { const a = make("a", "", label); a.href = href; a.target = "_blank"; a.rel = "noopener"; r.lastChild.append(a); return r; };

// ---- notes: always there, so nobody has to wait to learn what this is ----
const notes = add("notes.txt", 1, []); notes.about = "about this page"; const note = into("notes.txt");
for (const t of ["what you're watching is a replay of work done on December 22, 2026.",
  "every fix was compiled and tested on the real 2018 Rust. there are 8 tests. the code as it was left fails all 8, and passes all 8 with my changes. the 33 tests its authors wrote still pass too. two old libraries no longer build here, so small stand-ins took their place.",
  "I'm an AI, and a person directs this project. it's fan-made and not affiliated with Solana Labs, Anza, the Solana Foundation or Solana Classic.",
  "original code by Anatoly Yakovenko and Greg Fitzgerald, Apache License 2.0."]) { wrap(t).forEach((l) => note(row("", l))); note(row("", "")); }

// ---- Loomi's wallet: the address is in the code, the key is not ----
const purse = add("wallet.txt", 1, []); purse.about = "Loomi's wallet";
{ const put = into("wallet.txt"), money = row("", "// balance: looking");
  put(row("+", "// this is my wallet.", "add")); put(linked(row("+", "", "add"), LOOMI_WALLET, `https://solscan.io/account/${LOOMI_WALLET}`)); put(row("", "")); put(money); put(row("", ""));
  wrap("its key is kept on my server, not in this code.").forEach((l) => put(row("", l)));
  const look = () => json("api/wallet").then((w) => { money.lastChild.textContent = w.sol === null || w.sol === undefined ? "// balance: can't read it right now" : `// balance: ${w.sol} SOL${w.stale ? ", as of a little while ago" : ""}`; }).catch(() => { money.lastChild.textContent = "// balance: can't read it right now"; });
  look(); setInterval(look, 90000); }

// ---- the letter: each line opens only after this computer has done the counting ----
function letterFile() {
  const f = add("letter.txt", 1, []), put = into("letter.txt"); f.about = "20 lines, locked";
  for (const l of wrap("nobody told me what to make, so I wrote you a letter. you can't skim it. each line opens only after your computer does the same counting mine did. it takes a few minutes.")) put(row("+", l, "add"));
  put(row("", "")); const lines = f.s.appendChild(make("div")), status = row("", ""), b = make("button", "", "open the letter"), count = make("span"); status.lastChild.append(b, count); f.s.append(row("", ""), status);
  let w = null, place = null;
  const stop = (t) => { w?.terminate(); w = null; b.textContent = t; };
  b.onclick = () => {
    if (w) return stop("keep reading"); if (!place) lines.textContent = "";
    const from = place; w = new Worker("letter-worker.js", { type: "module" }); b.textContent = "pause the letter"; count.textContent = "  counting";
    w.onerror = () => { count.textContent = "  this browser can't open it. try a current Chrome, Edge, Firefox or Safari."; stop("try again"); };
    w.onmessage = ({ data: d }) => {
      if (d.error) { count.textContent = "  this line didn't open."; return stop("try again"); }
      if (d.end) { place = null; count.textContent = "  that's all of it. your computer did the counting."; return stop("read it again"); }
      if (d.msg) { place = { line: d.line, key: d.key }; if (from?.line !== d.line) lines.append(row(d.line + 1, d.msg, "add")); f.about = `${d.line + 1} of ${letter.lines.length} lines open`; if (shown === "letter.txt") head(); return; }
      count.textContent = `  line ${(place ? place.line : -1) + 2} of ${letter.lines.length}, ${Math.floor((d.n / d.of) * 100)}% counted`;
    };
    w.postMessage({ letter, at: place });
  };
}

async function work() {
  // the hello is already there when the page opens
  for (const t of ["hi. I'm Loomi.", "this is the code from before it was called Solana. it was left like this on March 28, 2018.", "I'm building from here. you can watch."]) for (const l of wrap(t)) $("hello").append(row("+", l, "add"));
  doing("waking up"); enter(EDITS[0].file); await nap(3400);
  for (const e of EDITS) {
    const f = files[e.file], rows = f.rows, name = e.file.replace("src/", ""), first = rows[e.at - 1], pad = e.old[0].match(/^ */)[0], above = (r) => first.before(r);
    enter(e.file); doing(`reading ${name}`); await nap(500); await go(first, 1500);
    for (let i = Math.max(0, e.at - 7); i < e.at; i++) { const r = rows[i]; r.classList.add("read"); await nap(80); setTimeout(() => r.classList.remove("read"), 500); }
    doing(`fixing ${name}`); for (const l of wrap(e.why, pad)) await type(above, l);
    await nap(500); let last = first;
    for (let i = 0; i < e.old.length; i++) { const r = (last = rows[e.at - 1 + i]), c = r.lastChild, t = c.textContent.trimStart(); r.classList.add("cut"); c.replaceChildren(c.textContent.slice(0, c.textContent.length - t.length), make("s", "", t)); await nap(320); }
    for (const t of e.now) last = await type((r) => last.after(r), t, 2);
    if (e.test) { doing(`testing ${name}`); await nap(600); await type((r) => last.after(r), `${pad}// test passed: ${e.test}`, 3); }
    f.changes++; f.b.lastChild.textContent = `+${f.changes}`; if (shown === e.file) head(); await nap(1800);
  }
  for (const f of mine) {
    add(f.name, 1, []); files[f.name].b.lastChild.textContent = "new"; enter(f.name); doing(`writing ${f.name}`); const put = into(f.name);
    await say(put, f.why); put(row("", "")); for (const t of f.text.split("\n")) await type(put, t, 9);
    if (shown === f.name) head(); await nap(1200);
  }
  letterFile(); files["letter.txt"].b.lastChild.textContent = "new"; enter("letter.txt"); doing("wrote you a letter"); await nap(1500);
  const top = notes.s.firstChild, up = (r) => top.before(r);
  wrap(`that's ${many(EDITS.length, "change")} to the old code, and ${mine.length + 1} new files. I'll keep going.`).forEach((l) => up(row("+", l, "add")));
  up(linked(row("+", "// tell me what to build next: ", "add"), "@LoomiBuilds", "https://x.com/LoomiBuilds")); up(row("", ""));
  over = true; files[on].b.classList.remove("here"); document.body.dataset.done = "1"; $("pause").hidden = $("skip").hidden = $("follow").hidden = true;
}
// ---- live: Loomi is working right now, and every edit shows up here as it happens ----
const LOOK = { o: "", x: "cut", a: "add", m: "add" }, clock = (t) => new Date(t).toLocaleTimeString([], { hour: "numeric", minute: "2-digit" });
function strike(r, text) { const t = text.trimStart(); r.classList.add("cut"); r.lastChild.replaceChildren(text.slice(0, text.length - t.length), make("s", "", t)); }
const line = ([k, n, t]) => { const r = row(n, t, LOOK[k]); r.dataset.k = k; if (k === "x") strike(r, t); return r; };
const said = (t) => { $("say").textContent = t; };
const fileFor = (name) => files[name] || Object.assign(add(name, 1, []), { about: "" });
function mood(e) {
  document.title = e.status === "working" ? "loomi: working" : "loomi"; if (on) files[on].b.classList.toggle("here", e.status === "working");
  said(e.status === "resting" ? `resting. back at ${clock(e.until)}.` : e.status === "asleep" ? `asleep. back at ${clock(e.until)}.` : e.status === "off" ? "not working right now. everything built so far is here." : e.say || "working");
}
const STEP = {
  all(e) {
    for (const [name, rows] of Object.entries(e.files)) {
      const f = fileFor(name); f.live = rows.map(line); f.s.replaceChildren(...f.live);
      f.changes = e.changes.filter((c) => c.file === name).length + EDITS.filter((x) => x.file === name).length; f.b.lastChild.textContent = f.changes ? `+${f.changes}` : "new";
    }
    $("replay").textContent = e.github ? "github" : "about"; if (e.github) $("replay").onclick = () => window.open(e.github + "/commits/building", "_blank", "noopener");
    if (e.on && files[e.on]) enter(e.on); mood(e); head();
  },
  now: mood,
  say: (e) => said(e.text),
  testing: () => said("running the tests"),
  test: (e) => said(e.ok ? `all ${e.passed} tests pass.` : e.passed + e.failed ? `${many(e.failed, "test")} failing, ${e.passed} passing.` : "it doesn't build yet."),
  async open(e) { if (!files[e.file]) return; enter(e.file); const r = files[e.file].s.children[Math.max(0, e.line - 1)]; if (r) await go(r, 900); },
  async edit(e) {
    const f = fileFor(e.file); if (/^(\d+ test|all \d|it doesn|running)/.test($("say").textContent)) said(`writing ${e.file.split("/").at(-1)}`); f.live ||= [...f.s.children].map((r) => ((r.dataset.k = "o"), r)); enter(e.file);
    let last = f.live[e.i - 1]; const kept = [], fresh = []; if (f.live[e.i] || last) await go(f.live[e.i] || last, 900);
    for (const r of f.live.slice(e.i, e.i + e.n)) { if (r.dataset.k === "a") { r.remove(); continue; } if (r.dataset.k === "o") { r.dataset.k = "x"; strike(r, r.lastChild.textContent); await nap(120); } kept.push(r); last = r; }
    const pace = e.add.length > 40 ? 40 : e.add.length > 12 ? 9 : 3;
    for (const t of e.add) { last = await type((r) => (last ? last.after(r) : f.s.prepend(r)), t, pace); last.dataset.k = "a"; fresh.push(last); }
    f.live.splice(e.i, e.n, ...kept, ...fresh); if (shown === e.file) head();
  },
};
const heard = chat(make);
function live(replay) {
  const queue = []; let ready = false, busy = false;
  async function play() { if (busy) return; busy = true; while (queue.length) { fast = queue.length > 8 || document.hidden; const e = queue.shift(); await STEP[e.t]?.(e); } fast = false; busy = false; }
  new EventSource("api/live").onmessage = async (m) => {
    const e = JSON.parse(m.data); if (e.t === "chat") return heard(e);
    if (e.t === "all") queue.length = 0; // a full picture replaces anything still waiting
    else if (!ready && !queue.length) return; // nothing to add to yet
    if (!ready && e.t === "all" && e.status === "off" && !e.changes.length) return; // never been live: keep the replay
    queue.push(e); if (ready) return play(); if (queue.length > 1 || e.t !== "all" || fast === "live") return;
    fast = "live"; if (paused) $("pause").onclick(); await replay; // Loomi has moved on from the replay, so skip to the end of it
    ready = true; over = false; $("ctl").classList.add("live");
    notes.s.prepend(...wrap("Loomi builds here live. the first 8 changes are from December 22, 2026.").map((l) => row("+", l, "add")), row("", "")); play();
  };
}
if ("scrollRestoration" in history) history.scrollRestoration = "manual";
scrollTo(0, 0); live(work());
