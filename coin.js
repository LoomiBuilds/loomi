// Holds a coin's picture and details at /c/<id>, where pump.fun can read them. Only the private launch page can add one:
// it sends a key, and only that key's SHA-256 is written here. Nothing already added can be changed.
import { createHash, randomBytes, timingSafeEqual } from "node:crypto";
import { existsSync, mkdirSync, readFileSync, readdirSync, writeFileSync } from "node:fs";
import path from "node:path";
const KEY = "9070dea79c6440d5d5d08381123642384ac0a5d9e0d30679e959fa4b29897390", TYPES = { png: "image/png", jpg: "image/jpeg", gif: "image/gif", webp: "image/webp" };
const kind = (b) => (b.subarray(0, 4).toString("hex") === "89504e47" ? "png" : b.subarray(0, 3).toString("hex") === "ffd8ff" ? "jpg" : b.subarray(0, 4).toString() === "GIF8" ? "gif" : b.subarray(0, 4).toString() === "RIFF" && b.subarray(8, 12).toString() === "WEBP" ? "webp" : "");
const link = (v) => { if (!v) return ""; const u = new URL(v); if (u.protocol !== "https:" || String(v).length > 200) throw new Error("links have to start with https://"); return u.href; };
export function createCoins(data, keyHash = KEY) {
  const dir = path.join(data, "coins"); mkdirSync(dir, { recursive: true });
  const known = (k) => timingSafeEqual(createHash("sha256").update(String(k || "")).digest(), Buffer.from(keyHash, "hex"));
  async function add(req, base) {
    if (!known(req.headers["x-key"])) return [403, { error: "no" }];
    if (readdirSync(dir).length > 400) return [400, { error: "too many coins saved" }];
    const parts = []; let size = 0; for await (const c of req) { if ((size += c.length) > 6e6) return [400, { error: "the picture has to be under 4 MB" }]; parts.push(c); }
    try {
      const b = JSON.parse(Buffer.concat(parts)), img = Buffer.from(String(b.image || ""), "base64"), ext = kind(img), text = (v, n) => String(v ?? "").trim().slice(0, n);
      if (!ext || img.length > 4 * 1024 * 1024) return [400, { error: "the picture has to be a PNG, JPG, GIF or WebP under 4 MB" }];
      const name = text(b.name, 32), symbol = text(b.symbol, 10); if (!name || !symbol) return [400, { error: "a name and ticker are needed" }];
      const links = Object.fromEntries(["website", "twitter", "telegram"].map((k) => [k, link(text(b[k], 201))]).filter(([, v]) => v)), id = randomBytes(8).toString("base64url").replace(/[-_]/g, "x").slice(0, 6);
      if (existsSync(path.join(dir, id))) return [500, { error: "try again" }];
      writeFileSync(path.join(dir, `${id}.${ext}`), img); writeFileSync(path.join(dir, id), JSON.stringify({ name, symbol, description: text(b.description, 500), image: `${base}/c/${id}.${ext}`, showName: true, createdOn: "https://pump.fun", ...links }));
      return [200, { uri: `${base}/c/${id}` }];
    } catch (e) { return [400, { error: /https/.test(e.message) ? e.message : "those details didn't work. links have to start with https://" }]; }
  }
  /** The file for /c/<id> or /c/<id>.png, or null. */
  function get(p) { const m = /^\/c\/(\w{6})(?:\.(png|jpg|gif|webp))?$/.exec(p), f = m && path.join(dir, m[1] + (m[2] ? "." + m[2] : "")); return f && existsSync(f) ? { type: m[2] ? TYPES[m[2]] : "application/json", body: readFileSync(f) } : null; }
  return { add, get };
}