// node tools/read_letter.mjs       read the letter from the start
// node tools/read_letter.mjs --places           also print each line's number, so you can pass one on
// node tools/read_letter.mjs --at 5:<number>   start at line 5, if someone gave you its number
import { readFileSync } from "node:fs";
import { read, unhex } from "../site/letter.js";
import { toHex } from "../site/loom/loom.js";
const letter = JSON.parse(readFileSync(new URL("../site/letter.json", import.meta.url), "utf8"));
const a = process.argv.indexOf("--at"), tty = process.stdout.isTTY;
let at, place;
if (a > 0) {
  const m = /^(\d+):([0-9a-f]{64})$/i.exec(process.argv[a + 1] || "");
  if (!m || +m[1] < 1 || +m[1] > letter.lines.length) { console.error("use --at line:number, where the number is 64 hex characters"); process.exit(1); }
  at = { line: m[1] - 1, key: unhex(m[2]) };
}
const wipe = () => tty && process.stdout.write("\r\x1b[K");
const showPlace = () => place && console.log(`\nyour place: --at ${place}`);
process.on("SIGINT", () => { wipe(); showPlace(); process.exit(0); });
const onBeat = (n) => tty && process.stdout.write(`\r\x1b[2m${n}\x1b[0m`);
const t = performance.now(); let hashes = 0;
try {
  for await (const l of read(letter, { at, onBeat })) {
    wipe(); console.log(l.msg + "\n");
    place = `${l.i + 1}:${toHex(l.key)}`;
    if (process.argv.includes("--places")) console.log(`  ${place}\n`);
    if (!at || l.i > at.line) hashes += letter.lines[l.i].beats;
  }
  console.log(`(${hashes} hashes, ${((performance.now() - t) / 1000).toFixed(1)} seconds)`);
} catch (e) { wipe(); console.error(e.message); process.exitCode = 1; }