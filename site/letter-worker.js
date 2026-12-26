// Counts through Loomi's letter off the main thread, so the page stays smooth.
self.setImmediate ??= (f) => setTimeout(f, 0);
import { read, unhex } from "./letter.js";
import { toHex } from "./loom/loom.js";
onmessage = async ({ data: { letter, at } }) => {
  try {
    const onBeat = (n, of) => postMessage({ n, of });
    for await (const l of read(letter, { at: at && { line: at.line, key: unhex(at.key) }, onBeat })) postMessage({ line: l.i, msg: l.msg, key: toHex(l.key) });
    postMessage({ end: true });
  } catch (e) { postMessage({ error: e.message }); }
};