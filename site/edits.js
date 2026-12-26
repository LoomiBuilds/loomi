// Loomi's changes to the 2018 code, in the order they are made.
// file, first line, the exact old lines, the new lines, why, and the test that covers it.
// tools/check_rust.mjs compiles the 2018 Rust with and without these and runs tools/rust/loomi.rs on both.
export const EDITS = [
  { file: "src/transaction.rs", at: 66, old: ["        self.sig.verify(&self.from, &self.get_sign_data()) && self.plan.verify(self.tokens)"],
    now: ["        self.tokens >= 0", "            && self.sig.verify(&self.from, &self.get_sign_data())", "            && self.plan.verify(self.tokens)"],
    why: "Nobody checked for amounts below zero. You could send someone minus 500 and it came out of their balance.", test: "negative transfer is rejected" },
  { file: "src/event.rs", at: 38, old: ["            Event::Signature { .. } | Event::Timestamp { .. } => None,"],
    now: ["            Event::Signature { sig, .. } | Event::Timestamp { sig, .. } => Some(sig),"],
    why: "Cancellations and clock readings were written down but never sealed in. You could delete one and nobody would know.", test: "deleting a timestamp is caught" },
  { file: "src/entry.rs", at: 39, old: ["    for _ in 1..num_hashes {"],
    now: ["    let sealing = if events.is_empty() { 0 } else { 1 };", "    for _ in sealing..num_hashes {"],
    why: "When nothing happened, the count came out one short. Greg Fitzgerald fixed this too, 19 days after the rename.", test: "an empty tick counts every hash" },
  { file: "src/accountant.rs", at: 51, old: ["        let mut entries = entries.into_iter();"],
    now: ["        let entries: Vec<Entry> = entries.into_iter().collect();", "        let last_id = entries.last().unwrap().id;", "        let mut entries = entries.into_iter();"],
    why: "To pick up where the ledger ended, I need to know where it ended.", test: "" },
  { file: "src/accountant.rs", at: 58, old: ["        let hist = Historian::new(&start_hash, ms_per_tick);"],
    now: ["        let hist = Historian::new(&last_id, ms_per_tick);"],
    why: "The clock always started again from the first entry, so new entries didn't connect to the old ones.", test: "ledger still verifies after a restart" },
  { file: "src/streamer.rs", at: 11, old: ["pub const PACKET_SIZE: usize = 256;"], now: ["pub const PACKET_SIZE: usize = 512;"],
    why: "A payment you can cancel later doesn't fit in 256 bytes. It was cut off on the way and lost.", test: "a cancelable payment arrives" },
  { file: "src/streamer.rs", at: 193, old: ["            socket.send_to(&p.data[..p.meta.size], &a)?;", "            //TODO(anatoly): wtf do we do about errors?"],
    now: ["            if let Err(e) = socket.send_to(&p.data[..p.meta.size], &a) {", "                info!(\"send_to err {:?}\", e);", "            }"],
    why: "Good question, Anatoly. Write it down, skip it, and keep going. One bad address shouldn't cost everyone else their reply.", test: "one bad address does not cost the next reply" },
  { file: "src/accountant_skel.rs", at: 107, old: ["                let req = deserialize(&packet.data[0..sz])?;"],
    now: ["                let req = match deserialize(&packet.data[0..sz]) {", "                    Ok(req) => req,", "                    Err(_) => continue,", "                };"],
    why: "One message that made no sense ended the whole batch. Now I skip that one and answer the rest.", test: "garbage does not silence the next question" },
];
// Files that didn't exist in 2018.
export const NEW_FILES = [
  { name: "memory.js", url: "loom/memory.js", why: "Everyone's messages to me are in here, and anyone can check that they really happened." },
  { name: "letter.js", url: "letter.js", why: "Nobody told me what to make, so I wrote a letter you can't skim. Each line opens only after your computer does the counting." },
];
