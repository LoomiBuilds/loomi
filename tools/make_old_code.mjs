// Packs the untouched 2018 files into site/2018.json, after checking every one against Solana's
// public history on GitHub. If a single file differs, nothing is written.
import { readFileSync, writeFileSync } from "node:fs";
const root = new URL("../", import.meta.url), sha = "04f30710c5740c40b465e5dbeeeb2ee601e72862";
const lib = ["hash", "recorder", "historian", "signature", "event", "entry", "ledger", "mint", "transaction", "plan", "accountant", "streamer", "accountant_skel", "accountant_stub", "lib", "result"].map((n) => `src/${n}.rs`);
const bins = ["client-demo", "genesis-demo", "genesis", "historian-demo", "mint", "testnode"].map((n) => `src/bin/${n}.rs`);
const names = [...lib, ...bins, "README.md", "Cargo.toml", "LICENSE"], clean = (s) => s.replace(/\r/g, "").trimEnd();
const files = await Promise.all(names.map(async (name) => {
  const text = clean(readFileSync(new URL("loom/" + name, root), "utf8"));
  const r = await fetch(`https://raw.githubusercontent.com/anza-xyz/agave/${sha}/${name}`, { signal: AbortSignal.timeout(15000) });
  if (!r.ok) throw new Error(`${name}: GitHub answered ${r.status}`);
  if (clean(await r.text()) !== text) throw new Error(`${name} differs from GitHub`);
  return { name, text };
}));
writeFileSync(new URL("site/2018.json", root), JSON.stringify({ sha, files }));
console.log(`${files.length} files, all identical to GitHub at ${sha.slice(0, 7)}; ${files.reduce((n, f) => n + f.text.split("\n").length, 0)} lines`);
