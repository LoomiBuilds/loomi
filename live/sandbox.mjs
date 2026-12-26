// What Loomi wakes up to: a script that lays out the code, and one that tests it.
// It runs in Anthropic's sandbox (Linux, Rust installed), never on the computer hosting the site.
import { readFileSync } from "node:fs";
import path from "node:path";
import { fileURLToPath } from "node:url";
const root = path.dirname(path.dirname(fileURLToPath(import.meta.url)));
const read = (...p) => readFileSync(path.join(root, ...p), "utf8").replace(/\r/g, "");

const CHECK = `#!/bin/bash
# Builds and tests everything, then prints a fingerprint of every file so the site can check it shows the same code.
cd /workspace/loom
RUSTFLAGS=-Awarnings cargo test --no-fail-fast --color never > /tmp/check.txt 2>&1
code=$?
grep -E '^(error|test |thread|assertion|[[:space:]]+(left|right|-->))' /tmp/check.txt | tail -n 150
find src tests -name '*.rs' | sort | xargs sha256sum | sed 's/^/LOOMI-FILE /'
if [ $code = 0 ]; then echo LOOMI-CHECK PASS; else echo LOOMI-CHECK FAIL; fi
`;
/** The 2018 Cargo.toml, plus what it takes to build it today and the curve library that private payments need. */
export function manifest(rust = "/workspace/rust") {
  const was = read("loom", "Cargo.toml"), now = was.replace('version = "0.4.0", features', 'version = ">=0.4.0, <0.4.20", features');
  if (now === was || [...now.matchAll(/^\[.+\]$/gm)].at(-1)?.[0] !== "[dependencies]") throw new Error("loom/Cargo.toml isn't laid out as expected");
  return `${now.trimEnd()}\ncurve25519-dalek = "4"\n\n[patch.crates-io]\nring = { path = "${rust}/ring" }\nuntrusted = { path = "${rust}/untrusted" }\n`;
}
/** @param {Record<string,string>} texts current source by path, such as src/entry.rs */
export function startScript(texts) {
  const all = { "/workspace/check.sh": CHECK, "/workspace/loom/Cargo.toml": manifest() };
  for (const c of ["ring", "untrusted"]) for (const f of ["Cargo.toml", "src/lib.rs"]) all[`/workspace/rust/${c}/${f}`] = read("tools", "rust", c, f);
  for (const [f, t] of Object.entries(texts)) all[`/workspace/loom/${f}`] = t;
  const put = Object.entries(all).map(([f, t]) => `mkdir -p '${path.posix.dirname(f)}' && echo '${Buffer.from(t).toString("base64")}' | base64 -d > '${f}'`);
  return ["#!/bin/bash", "set -e", "rm -rf /workspace/loom/src /workspace/loom/tests", ...put, "cd /workspace/loom",
    "RUSTFLAGS=-Awarnings nohup cargo test --no-run > /tmp/build.txt 2>&1 &", 'echo "ready. the code is in /workspace/loom. a first build is running in the background."', ""].join("\n");
}
/** Reads what check.sh printed. */
export function readCheck(out) {
  const tests = {}, files = {};
  for (const l of out.split("\n")) {
    let m = /^test (\S+)(?: - should panic)? \.\.\. (ok|FAILED)/.exec(l); if (m) tests[m[1]] = m[2] === "ok";
    m = /^LOOMI-FILE ([0-9a-f]{64})\s+\*?(\S+)/.exec(l); if (m) files[m[2]] = m[1];
  }
  const all = Object.values(tests);
  return { ok: /^LOOMI-CHECK PASS/m.test(out), done: /^LOOMI-CHECK (PASS|FAIL)/m.test(out), tests, files, passed: all.filter(Boolean).length, failed: all.filter((x) => !x).length };
}
