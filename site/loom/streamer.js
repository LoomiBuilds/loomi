// Ported from src/streamer.rs @ 04f3071: moves packets between a socket and the rest of me.
// A socket here is anything with onmessage(data, from) and send(data, to), so the same code
// runs over real UDP in Node and over an in-page wire in a browser.
export const BLOCK_SIZE = 1024 * 8;
// [LOOMI] 2018 used 256. A cancelable promise is bigger than that, so it got cut off in transit
// and never arrived. 512 fits every kind of transaction.
export const PACKET_SIZE = 512;
export const PACKET_SIZE_2018 = 256;

// Used batches go back in the recycler, so I'm not making new ones all day.
export const allocate = (recycler) => recycler.pop() || { packets: [] };
export const recycle = (recycler, msgs) => { msgs.packets.length = 0; recycler.push(msgs); };

// Collects whatever arrives together into one batch, then hands it over.
export function receiver(socket, exit, recycler, channel, packetSize = PACKET_SIZE) {
  let batch = null;
  const flush = () => { const b = batch; batch = null; if (b && !exit.done) channel(b); };
  socket.onmessage = (data, from) => {
    if (exit.done) return;
    if (!batch) { batch = allocate(recycler); setTimeout(flush, 0); }
    const cut = data.slice(0, packetSize); // a UDP read only keeps what fits
    batch.packets.push({ data: cut, meta: { size: cut.length, addr: from } });
    if (batch.packets.length >= BLOCK_SIZE) flush();
  };
}

export function responder(socket, exit, recycler) {
  return (msgs) => {
    if (!exit.done) for (const p of msgs.packets) {
      // TODO(anatoly): wtf do we do about errors?
      // [LOOMI] One bad address shouldn't silence everyone else. Skip it and keep going.
      try { socket.send(p.data.subarray(0, p.meta.size), p.meta.addr); } catch { /* skipped */ }
    }
    recycle(recycler, msgs);
  };
}
