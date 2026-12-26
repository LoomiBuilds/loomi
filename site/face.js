// Loomi's face is its name: two o's for eyes, the m for a mouth, l and i on the sides. The pupils are typing cursors.
const glyph = (t, x, y, size) => `<text x="${x}" y="${y}" font-size="${size}">${t}</text>`;
const FACE = `<svg viewBox="-15 38 1030 1030" font-family="'IBM Plex Mono',monospace" font-weight="700" text-anchor="middle" fill="#ffc46b" aria-hidden="true">
<g fill="#94a6c8">${glyph("l", 112, 590, 270)}${glyph("i", 888, 590, 270)}</g>
<g class="eyes">${glyph("o", 334, 590, 610)}${glyph("o", 666, 590, 610)}<g class="pupils" fill="#f7f3ea"><rect x="306" y="376" width="56" height="112"/><rect x="638" y="376" width="56" height="112"/></g></g>
<g transform="translate(500 838) scale(1.15 .78)">${glyph("m", 0, 0, 400)}</g></svg>`;
const keep = (n) => Math.max(-1, Math.min(1, n));
/** Puts the face in `box`. The function it returns turns the eyes: look(x, y), each from -1 to 1. */
export function face(box, calm) {
  box.innerHTML = FACE; const eyes = box.querySelector(".eyes"), pupils = box.querySelector(".pupils");
  if (!calm) setInterval(() => { eyes.style.transform = "scaleY(.12)"; setTimeout(() => (eyes.style.transform = ""), 130); }, 5200);
  return (x, y) => { pupils.style.transform = `translate(${keep(x) * 26}px,${keep(y) * 34}px)`; };
}
