import { readFileSync } from "node:fs";
import { tick, verify, Clock } from "../site/poh.js";
const ref = JSON.parse(readFileSync(new URL("./poh_ref.json", import.meta.url)));
let ok = true;
for (const [n, want] of Object.entries(ref)) {
  const got = tick(0, Number(n)).hash.toString(16).padStart(16, "0");
  const c = new Clock(0n).step(Number(n)).hex();
  const pass = got === want && c === want;
  ok &&= pass;
  console.log(`n=${n.padStart(4)} js=${got} clock=${c} python=${want} ${pass ? "OK" : "MISMATCH"}`);
}
// original doc-tests
const t = (a, b) => { if (!a) { ok = false; console.log("doc-test FAIL", b); } };
t(tick(0, 0).hash === 0n, "base"); t(verify(tick(0, 0), 0), "verify base"); t(!verify(tick(0, 0), 1), "verify base bad");
t(verify(tick(0, 1), 0), "inductive"); t(!verify(tick(0, 1), 1), "inductive bad");
console.log(ok ? "ALL MATCH" : "FAILED");
process.exit(ok ? 0 : 1);
