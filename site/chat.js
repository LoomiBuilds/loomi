// The chat beside the code. Everything is added as plain text, never as HTML.
const $ = (id) => document.getElementById(id);
const REST = "everyone can see this chat. Loomi is an AI.";
export function chat(make) {
  const seen = new Set(), lines = $("lines"), input = $("words"), button = $("ask").querySelector("button"), told = $("told");
  let who = "", open = false, busy = false; try { who = localStorage.who || ""; } catch {}
  if (!/^\d{4}$/.test(who)) { who = String(1000 + Math.floor(Math.random() * 9000)); try { localStorage.who = who; } catch {} }
  function add(m) {
    if (seen.has(m.n)) return; seen.add(m.n);
    const low = lines.scrollHeight - lines.scrollTop - lines.clientHeight < 60, box = make("div"), asked = make("p"), said = make("p", "", m.reply);
    asked.append(make("b", "", (m.who === who ? "you" : `visitor ${m.who}`) + ": "), m.text); box.append(asked, said); lines.append(box);
    while (lines.children.length > 200) lines.firstChild.remove();
    if (low || m.who === who) lines.scrollTop = lines.scrollHeight;
  }
  const ready = () => { input.disabled = !open; button.disabled = !open || busy; if (!open) told.textContent = "Loomi isn't answering right now. come back later."; else if (/^Loomi isn't/.test(told.textContent)) told.textContent = REST; };
  async function load() { try { const r = await (await fetch("api/chat")).json(); r.messages.forEach(add); open = r.open; } catch { open = false; } if (!busy) ready(); }
  $("ask").onsubmit = async (e) => {
    e.preventDefault(); const text = input.value.trim(); if (!text || busy) return;
    busy = true; button.disabled = true; told.textContent = "Loomi is reading it";
    try {
      const r = await fetch("api/chat", { method: "POST", headers: { "content-type": "application/json" }, body: JSON.stringify({ text, who }) }), b = await r.json();
      if (b.message) { add(b.message); input.value = ""; told.textContent = REST; } else told.textContent = b.error || "that didn't go through. try again.";
    } catch { told.textContent = "that didn't go through. try again."; }
    busy = false; button.disabled = false;
  };
  $("talk").onclick = () => { $("tree").classList.remove("open"); if ($("chat").classList.toggle("open")) lines.scrollTop = lines.scrollHeight; };
  $("menu").addEventListener("click", () => $("chat").classList.remove("open"));
  load(); setInterval(load, 60000); return add;
}