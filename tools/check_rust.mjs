// Compiles the 2018 Rust twice, as it was left and with Loomi's changes, and runs the same tests on both.
// node tools/check_rust.mjs [work folder]     needs Rust from https://rustup.rs
import { spawnSync } from "node:child_process";
import { cpSync, existsSync, mkdirSync, readFileSync, rmSync, writeFileSync } from "node:fs";
import { homedir, tmpdir } from "node:os";
import path from "node:path";
import { fileURLToPath } from "node:url";
const tools = path.dirname(fileURLToPath(import.meta.url)), root = path.dirname(tools);
const { EDITS } = await import("../site/edits.js");
const work = path.resolve(process.argv[2] || path.join(tmpdir(), "loomi-rust")); mkdirSync(work, { recursive: true });
const local = path.join(homedir(), ".cargo", "bin", process.platform === "win32" ? "cargo.exe" : "cargo"), cargo = existsSync(local) ? local : "cargo";

function prepare(name, edits) {
  const dir = path.join(work, name);
  for (const d of ["src", "tests"]) rmSync(path.join(dir, d), { recursive: true, force: true });
  cpSync(path.join(root, "loom", "src"), path.join(dir, "src"), { recursive: true });
  mkdirSync(path.join(dir, "tests")); cpSync(path.join(tools, "rust", "loomi.rs"), path.join(dir, "tests", "loomi.rs"));
  const at = (n) => path.join(tools, "rust", n).replaceAll("\\", "/");
  writeFileSync(path.join(dir, "Cargo.toml"), readFileSync(path.join(root, "loom", "Cargo.toml"), "utf8").replace('version = "0.4.0", features', 'version = ">=0.4.0, <0.4.20", features') + `\n[patch.crates-io]\nring = { path = "${at("ring")}" }\nuntrusted = { path = "${at("untrusted")}" }\n`);
  // last change first, so earlier line numbers stay right
  for (const e of [...edits].sort((a, b) => b.at - a.at)) {
    const f = path.join(dir, e.file), lines = readFileSync(f, "utf8").replace(/\r/g, "").split("\n");
    e.old.forEach((t, i) => { if (lines[e.at - 1 + i] !== t) throw new Error(`${e.file}:${e.at + i} is not the line this change expects`); });
    lines.splice(e.at - 1, e.old.length, ...e.now); writeFileSync(f, lines.join("\n"));
  }
  return dir;
}
// each version gets its own build folder: cargo mixes them up if they share one
function test(dir) {
  const r = spawnSync(cargo, ["test", "--no-fail-fast", "--color", "never"], { cwd: dir, encoding: "utf8", maxBuffer: 1 << 28, env: { ...process.env, CARGO_TARGET_DIR: path.join(dir, "target"), RUSTFLAGS: "-Awarnings" }, windowsHide: true });
  const out = (r.stdout || "") + (r.stderr || ""), results = {}; let suite = "";
  for (const l of out.split("\n")) { if (/^\s+Running /.test(l)) suite = l; const m = /^test (\S+) \.\.\. (\w+)/.exec(l); if (m) results[m[1]] = m[2]; }
  writeFileSync(path.join(dir, "output.txt"), out);
  if (r.error || !Object.keys(results).length) { console.log(out.split("\n").filter((l) => /^(error|warning: unused|\s+-->)/.test(l)).slice(0, 30).join("\n") || String(r.error || out.slice(-1500))); process.exit(1); }
  return results;
}
const before = test(prepare("as-left", [])), after = test(prepare("loomi", EDITS));
const names = Object.keys({ ...before, ...after }), own = names.filter((n) => !n.includes("::")), theirs = names.filter((n) => n.includes("::"));
console.log("Loomi's tests".padEnd(50) + "2018      Loomi"); for (const n of own) console.log(n.padEnd(50) + (before[n] || "?").padEnd(10) + (after[n] || "?"));
const count = (r) => theirs.filter((n) => r[n] === "ok").length;
console.log(`\nthe 2018 authors' own tests: ${count(before)} of ${theirs.length} pass as left, ${count(after)} of ${theirs.length} pass with Loomi's changes`);
for (const n of theirs) if (before[n] !== "ok" || after[n] !== "ok") console.log(`  ${n}: ${before[n]} as left, ${after[n]} with changes`);
const good = own.length > 0 && own.every((n) => before[n] === "FAILED" && after[n] === "ok") && theirs.every((n) => after[n] === "ok");
console.log(good ? "\nALL GOOD: every bug is real in 2018's code, and gone in Loomi's" : "\nNOT THERE YET"); process.exit(good ? 0 : 1);
