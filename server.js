// Loomi's server: serves the site and keeps ONE shared Loom ledger.
// People send signed threads -> checked (signature, recent last_id, filters, rate limits) -> woven into PoH -> saved.
// No dependencies. Node 20+ (WebCrypto Ed25519). Run: node server.js  (PORT env, default 6940)
import http from "node:http";
import { readFile, writeFile, mkdir, rename } from "node:fs/promises";
import { existsSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
import * as L from "./site/loom/loom.js";
import { createCoins } from "./coin.js";
import { createWallet } from "./wallet.js";
import { start as startLoomi } from "./live/loomi.mjs";
import { LOOMI_WALLET } from "./site/wallet-address.js";

const ROOT = path.dirname(fileURLToPath(import.meta.url));
const SITE = path.join(ROOT, "site"), DATA = process.env.DATA_DIR || path.join(ROOT, "data");
const PORT = Number(process.env.PORT || 6940);
const fromHex = (h) => Uint8Array.from(h.match(/../g) || [], (x) => parseInt(x, 16));
const hex = L.toHex;

// ---------- ledger state ----------
await mkdir(DATA, { recursive: true });
const LEDGER = path.join(DATA, "ledger.json"), PICKS = path.join(DATA, "picks.json");
const rec = new L.Recorder(L.ZERO);
let threads = []; // flat list for the API, newest last
let picks = existsSync(PICKS) ? JSON.parse(await readFile(PICKS, "utf8")) : [];

const enc = (e) => ({ numHashes: e.numHashes, id: hex(e.id), events: e.events.map((t) => ({ ...t, from: hex(t.from), sig: hex(t.sig), lastId: hex(t.lastId) })) });
const dec = (e) => ({ numHashes: e.numHashes, id: fromHex(e.id), events: e.events.map((t) => ({ ...t, from: fromHex(t.from), sig: fromHex(t.sig), lastId: fromHex(t.lastId) })) });

if (existsSync(LEDGER)) {
  const saved = JSON.parse(await readFile(LEDGER, "utf8"));
  const entries = saved.entries.map(dec);
  if (!(await L.verifySlice(entries, L.ZERO))) throw new Error("saved ledger failed verification; refusing to start");
  rec.entries = entries; rec.lastHash = entries.length ? entries.at(-1).id : L.ZERO; rec.totalHashes = saved.totalHashes || 0;
  entries.forEach((e, i) => e.events.forEach((t) => threads.push(view(t, i))));
  console.log(`loaded ${entries.length} entries, ${threads.length} threads (verified)`);
}
function view(t, entryIndex) { return { n: threads.length + 1, entry: entryIndex + 1, topic: t.topic, msg: t.msg, from: hex(t.from), sig: hex(t.sig), at: t.at }; }

let dirty = false;
async function save() {
  if (!dirty) return; dirty = false;
  const tmp = LEDGER + ".tmp";
  await writeFile(tmp, JSON.stringify({ totalHashes: rec.totalHashes, entries: rec.entries.map(enc) }));
  await rename(tmp, LEDGER);
}
setInterval(save, 5000);

// keep the clock running at a slow, steady 20 hashes/second (~1.7M a day) so the whole shared ledger
// stays cheap for anyone to re-verify. Record a tick entry 2s after a thread lands.
let pendingTick = false;
setInterval(() => { rec.hash(); rec.hash(); }, 100);
setInterval(() => { if (pendingTick) { rec.recordEntry(); pendingTick = false; dirty = true; } }, 2000);

// ---------- guardrails ----------
const LINK = /(https?:\/\/|www\.|\b[a-z0-9-]+\.(com|io|xyz|fun|net|org|gg|app|me|co|ly|to)\b)/i;
const EMAIL = /[^\s@]+@[^\s@]+\.[^\s@]+/;
const PHONE = /(\+?\d[\d\s().-]{8,}\d)/;
const SLURS = /\b(n[i1]gg|f[a@]gg|k[i1]ke|r[e3]tard|tr[a@]nny)\w*/i; // short blocklist; extend as needed
const INJECT = /(ignore (all|previous|your) (instructions|rules)|system prompt|you are now|act as)/i;
function screen(msg) {
  if (msg.length < 3) return "Too short.";
  if (msg.length > 140) return "140 characters max.";
  if (LINK.test(msg)) return "No links. Describe the idea instead.";
  if (EMAIL.test(msg) || PHONE.test(msg)) return "No personal info.";
  if (SLURS.test(msg)) return "Not that.";
  if (INJECT.test(msg)) return "Loomi takes ideas, not instructions.";
  if (/(.)\1{9,}/.test(msg)) return "Looks like spam.";
  return null;
}
const hits = new Map(); // key -> [timestamps]
function limited(key, perMin = 1, perDay = 30) {
  const now = Date.now(), arr = (hits.get(key) || []).filter((t) => now - t < 86400000);
  hits.set(key, arr);
  if (arr.filter((t) => now - t < 60000).length >= perMin) return "One thread a minute. Loomi reads them all.";
  if (arr.length >= perDay) return "That's enough threads for today.";
  arr.push(now); return null;
}
// last_id must be one of the most recent entry ids, like 2018 transactions' last_id (stops replays from the far past)
const recentIds = () => new Set([hex(L.ZERO), ...rec.entries.slice(-300).map((e) => hex(e.id)), hex(rec.lastHash)]);
const seenSigs = new Set(threads.map((t) => t.sig));
let checked = null; // last /api/verify result

const wallet = createWallet({ address: LOOMI_WALLET, rpc: process.env.SOLANA_RPC || undefined }); // read-only, asks at most once a minute

const coins = createCoins(DATA);
const loomi = await startLoomi(DATA); // shows the replay unless LOOMI_LIVE=1

// ---------- http ----------
const MIME = { ".html": "text/html; charset=utf-8", ".js": "text/javascript", ".json": "application/json", ".png": "image/png", ".css": "text/css", ".svg": "image/svg+xml", ".jpg": "image/jpeg", ".webp": "image/webp", ".mp3": "audio/mpeg", ".mp4": "video/mp4" };
const send = (res, code, obj) => { res.writeHead(code, { "content-type": "application/json", "cache-control": "no-store" }); res.end(JSON.stringify(obj)); };
async function body(req) { let s = ""; for await (const c of req) { s += c; if (s.length > 4096) throw new Error("too big"); } return JSON.parse(s || "{}"); }

http.createServer(async (req, res) => {
  const url = new URL(req.url, "http://x"), ip = (req.headers["x-forwarded-for"] || req.socket.remoteAddress || "").split(",")[0].trim();
  try {
    if (url.pathname === "/api/head") return send(res, 200, { lastId: hex(rec.lastHash), entries: rec.entries.length, totalHashes: rec.totalHashes, threads: threads.length });
    if (url.pathname === "/api/threads" && req.method === "GET") return send(res, 200, { threads: threads.slice(-100).reverse(), picks });
    if (url.pathname === "/api/threads" && req.method === "POST") {
      const b = await body(req);
      const topic = L.THREAD_TOPICS.includes(b.topic) ? b.topic : null;
      const msg = String(b.msg || "").replace(/\s+/g, " ").trim();
      if (!topic) return send(res, 400, { error: "Pick idea, info or gm." });
      const bad = screen(msg); if (bad) return send(res, 400, { error: bad });
      if (!/^[0-9a-f]{64}$/.test(b.from || "") || !/^[0-9a-f]{128}$/.test(b.sig || "") || !/^[0-9a-f]{64}$/.test(b.lastId || "")) return send(res, 400, { error: "Bad signature format." });
      if (!recentIds().has(b.lastId)) return send(res, 409, { error: "Your clock is stale. Try again.", lastId: hex(rec.lastHash) });
      if (seenSigs.has(b.sig)) return send(res, 409, { error: "Already woven." });
      const lim = limited("ip:" + ip) || limited("key:" + b.from); if (lim) return send(res, 429, { error: lim });
      const t = { kind: "Thread", topic, msg, from: fromHex(b.from), sig: fromHex(b.sig), lastId: fromHex(b.lastId) };
      if (!(await L.eventVerify(t))) return send(res, 400, { error: "Signature didn't verify." });
      t.at = new Date().toISOString();
      rec.push(t); const e = rec.recordEntry(); seenSigs.add(b.sig); dirty = true; pendingTick = true;
      const v = view(t, rec.entries.length - 1); threads.push(v);
      return send(res, 200, { ok: true, thread: v, entryId: hex(e.id), afterHashes: e.numHashes - 1 });
    }
    if (url.pathname === "/api/coin" && req.method === "POST") return send(res, ...(await coins.add(req, process.env.PUBLIC_URL || "https://heyloomi.xyz")));
    if (url.pathname.startsWith("/c/")) {
      const f = coins.get(url.pathname); if (!f) return send(res, 404, { error: "not found" });
      res.writeHead(200, { "content-type": f.type, "content-length": f.body.length, "cache-control": "public, max-age=86400", "access-control-allow-origin": "*", "x-content-type-options": "nosniff" }); return res.end(req.method === "HEAD" ? undefined : f.body);
    }
    if (url.pathname === "/api/live") return loomi.watch(req, res);
    if (url.pathname === "/api/chat" && req.method === "GET") return send(res, 200, loomi.chat.list());
    if (url.pathname === "/api/chat" && req.method === "POST") {
      let b; try { b = await body(req); } catch { return send(res, 400, { error: "that didn't come through." }); }
      const { status, ...r } = await loomi.chat.post(req.headers["x-real-ip"] || ip, b); return send(res, status, r);
    }
    if (url.pathname === "/api/wallet") return send(res, 200, await wallet.get());
    if (url.pathname === "/api/entries") return send(res, 200, { total: rec.entries.length, before: hex(rec.entries.length > 200 ? rec.entries.at(-201).id : L.ZERO), entries: rec.entries.slice(-200).map(enc) });
    if (url.pathname === "/api/verify") {
      // re-check only when something new was woven, so nobody can wear Loomi out by asking
      if (checked?.entries === rec.entries.length) return send(res, 200, checked);
      const t0 = Date.now(), ok = await L.verifySlice(rec.entries, L.ZERO);
      return send(res, 200, checked = { ok, entries: rec.entries.length, hashes: rec.entries.reduce((s, e) => s + e.numHashes, 0), threads: threads.length, ms: Date.now() - t0 });
    }
    // static
    let p = path.normalize(decodeURIComponent(url.pathname)).replace(/^([\\/])+/, "");
    if (!p) p = "index.html";
    const file = path.join(SITE, p);
    if (!file.startsWith(SITE)) return send(res, 403, { error: "no" });
    const buf = await readFile(file);
    const head = { "content-type": MIME[path.extname(file)] || "application/octet-stream", "cache-control": /\.(html|js|json)$/.test(file) ? "no-cache" : "public, max-age=3600", "accept-ranges": "bytes" };
    // byte ranges: iPhones won't play audio or video without them
    const m = /^bytes=(\d*)-(\d*)$/.exec(req.headers.range || "");
    if (m && (m[1] || m[2])) {
      const start = m[1] ? Number(m[1]) : Math.max(0, buf.length - Number(m[2]));
      const end = m[1] && m[2] ? Math.min(Number(m[2]), buf.length - 1) : buf.length - 1;
      if (start > end) { res.writeHead(416, { "content-range": `bytes */${buf.length}` }); return res.end(); }
      res.writeHead(206, { ...head, "content-range": `bytes ${start}-${end}/${buf.length}`, "content-length": end - start + 1 });
      return res.end(req.method === "HEAD" ? undefined : buf.subarray(start, end + 1));
    }
    res.writeHead(200, { ...head, "content-length": buf.length }); res.end(req.method === "HEAD" ? undefined : buf);
  } catch (e) {
    if (["ENOENT", "EISDIR", "ENOTDIR", "ENAMETOOLONG"].includes(e.code) || e instanceof URIError) return send(res, 404, { error: "not found" });
    send(res, 500, { error: "server error" }); console.error(e);
  }
}).listen(PORT, () => console.log(`loomi on http://127.0.0.1:${PORT}`));
process.on("SIGINT", async () => { dirty = true; await save(); process.exit(0); });
