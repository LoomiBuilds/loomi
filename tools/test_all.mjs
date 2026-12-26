// Runs every tools/test_*.mjs at the same time, prints each one's output, and fails if any of them fails.
import { readdirSync } from "node:fs";
import { spawn } from "node:child_process";
import path from "node:path";
import { fileURLToPath } from "node:url";

const here = path.dirname(fileURLToPath(import.meta.url)), self = path.basename(fileURLToPath(import.meta.url));
const suites = readdirSync(here).filter((f) => /^test_.*\.mjs$/.test(f) && f !== self).sort();
if (!suites.length) { console.error("no test files found"); process.exit(1); }

const LIMIT = 120_000; // a suite that hangs counts as a failure
const run = (file) => new Promise((done) => {
  const t0 = Date.now(), child = spawn(process.execPath, [path.join(here, file)], { stdio: ["ignore", "pipe", "pipe"] });
  let out = "", late = false;
  child.stdout.on("data", (d) => (out += d)); child.stderr.on("data", (d) => (out += d));
  const timer = setTimeout(() => { late = true; child.kill(); }, LIMIT);
  child.on("error", (e) => { out += e; });
  child.on("close", (code) => { clearTimeout(timer); if (late) out += "\ntimed out"; done({ file, out: out.trim(), pass: code === 0 && !late, ms: Date.now() - t0 }); });
});

const results = await Promise.all(suites.map(run));
for (const r of results) console.log(`\n== ${r.file}\n${r.out}`);
console.log("");
for (const r of results) console.log(`${r.pass ? "PASS" : "FAIL"} ${r.file} (${r.ms} ms)`);
const failed = results.filter((r) => !r.pass).length;
console.log(failed ? `${failed} of ${results.length} suites FAILED` : `all ${results.length} suites passed`);
process.exitCode = failed ? 1 : 0;
