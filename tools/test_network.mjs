// Its nerves, ears and speech, tested over real UDP and TCP sockets on this computer.
import dgram from "node:dgram"; import net from "node:net"; import { once } from "node:events";
import * as L from "../site/loom/loom.js";
import { Mint, Accountant } from "../site/loom/accountant.js";
import { Reader, requestBytes, responseBytes, entryBytes } from "../site/loom/wire.js";
import { receiver, responder, allocate, recycle, PACKET_SIZE, PACKET_SIZE_2018 } from "../site/loom/streamer.js";
import { AccountantSkel } from "../site/loom/skel.js";
import { AccountantStub } from "../site/loom/stub.js";
let fails = 0, n = 0;
const ok = (c, name) => { n++; console.log((c ? "PASS " : "FAIL ") + name); if (!c) fails++; };
const wait = (ms) => new Promise((r) => setTimeout(r, ms));
const hex = (o) => JSON.stringify(o, (k, v) => {
  if (v instanceof Uint8Array) return L.toHex(v);
  // compare what's inside, not the order the fields were written in
  return v && typeof v === "object" && !Array.isArray(v) ? Object.fromEntries(Object.entries(v).sort(([a], [b]) => (a < b ? -1 : 1))) : v;
});
async function udp(host = "127.0.0.1") {
  const s = dgram.createSocket(host.includes(":") ? "udp6" : "udp4"); s.bind(0, host); await once(s, "listening");
  const me = { onmessage: null, addr: s.address(), send: (d, to) => s.send(d, to.port, to.address), close: () => s.close() };
  s.on("message", (d, from) => me.onmessage?.(new Uint8Array(d), from)); return me;
}
const alice = await Mint.new(10_000), bob = await L.newKeyPair(), day = new Date(Date.now() + 86400000);

// wire format
const pay = await L.newTransaction(alice.keypair, bob.pubkey, 500, alice.seed());
const promise = await L.newTransactionOnDate(alice.keypair, bob.pubkey, day, 500, alice.seed());
const reqs = [{ kind: "Transaction", tr: pay }, { kind: "Transaction", tr: promise }, { kind: "GetBalance", key: bob.pubkey }, { kind: "GetId", isLast: true }];
ok(reqs.every((r) => hex(new Reader(requestBytes(r)).request()) === hex(r)), "wire: every request survives the round trip");
const events = [pay, promise, await L.newTimestamp(alice.keypair, day), await L.newSignature(alice.keypair, pay.sig), await L.newThread(bob, "gm from 2018", alice.seed(), "gm")];
const entry = L.createEntry(alice.seed(), 0, events), read = new Reader(entryBytes(entry)).entry();
ok(hex(read) === hex(entry) && await L.entryVerify(read, alice.seed()), "wire: an entry with every kind of event survives and still verifies");
const rs = [{ kind: "Balance", key: bob.pubkey, val: 5 }, { kind: "Balance", key: bob.pubkey, val: undefined }, { kind: "Id", id: alice.seed(), isLast: false }, { kind: "Entries", entries: [entry] }];
ok(rs.every((r) => hex(new Reader(responseBytes(r)).response()) === hex(r)), "wire: every response survives the round trip");

// streamer.rs
async function sendTest(host) {
  const read = await udp(host), send = await udp(host), exit = { done: false }, packets = [], responses = [], seen = [];
  receiver(read, exit, packets, (m) => { seen.push(...m.packets.map((p) => [p.data[0], p.meta.size])); recycle(packets, m); });
  const msgs = allocate(responses);
  for (let i = 0; i < 10; i++) { const data = new Uint8Array(PACKET_SIZE); data[0] = i; msgs.packets.push({ data, meta: { size: PACKET_SIZE, addr: read.addr } }); }
  responder(send, exit, responses)(msgs);
  for (let i = 0; i < 50 && seen.length < 10; i++) await wait(20);
  exit.done = true; read.close(); send.close();
  return seen.length === 10 && seen.every(([, s]) => s === PACKET_SIZE) && new Set(seen.map(([i]) => i)).size === 10 && responses.length === 1;
}
ok(await sendTest("127.0.0.1"), "streamer: streamer_send_test (UDP)");
ok(await sendTest("::1").catch(() => false), "streamer: streamer_send_test_ipv6 (UDP)");

// accountant_skel.rs + accountant_stub.rs, two sockets talking
async function node(packetSize) {
  const acc = await Accountant.new(alice), skel = new AccountantSkel(acc), sock = await udp(), exit = skel.serve(sock, { done: false }, packetSize);
  const tcp = net.createServer((c) => { const off = skel.subscribe((b) => c.write(b)); c.on("close", off); c.on("error", off); }); tcp.listen(0, "127.0.0.1"); await once(tcp, "listening");
  const mine = await udp(), stub = new AccountantStub(sock.addr, mine), stream = net.connect(tcp.address().port, "127.0.0.1"); stream.on("data", (d) => stub.hear(new Uint8Array(d))); await once(stream, "connect"); await wait(30);
  return { acc, skel, stub, sock, mine, close() { exit.done = true; stream.destroy(); tcp.close(); sock.close(); mine.close(); } };
}
{ const x = await node(), last = await x.stub.getLastId(), sig = await x.stub.transfer(500, alice.keypair, bob.pubkey, last);
  const id = await x.stub.waitOnSignature(sig, last); // the line 2018 had commented out
  ok(await x.stub.getBalance(bob.pubkey) === 500, "stub: test_accountant_stub");
  ok(L.eq(id, x.acc.historian.recorder.lastHash), "stub: wait_on_signature, which 2018 left commented out");
  ok(await x.stub.getBalance((await L.newKeyPair()).pubkey) === undefined, "stub: asking about a stranger gets no balance");
  await x.stub.transfer(999_999, alice.keypair, bob.pubkey, last); await wait(60);
  ok(await x.stub.getBalance(bob.pubkey) === 500 && x.skel.errors.includes("InsufficientFunds"), "skel: overspending over the network is refused");
  ok(await L.verifySlice(x.acc.ledger, x.acc.ledger[0].id), "skel: the ledger built over the network verifies");
  x.close(); }

// [LOOMI] the two gaps
const size = requestBytes(reqs[1]).length;
ok(size > PACKET_SIZE_2018 && size <= PACKET_SIZE, `loomi: a promise is ${size} bytes, too big for 2018's 256`);
{ const old = await node(PACKET_SIZE_2018); old.stub.transferSigned(promise); await wait(80); const lost = old.acc.pending.size === 0 && old.skel.errors.includes("Unreadable"); old.close();
  const now = await node(); now.stub.transferSigned(promise); await wait(80); const got = now.acc.pending.size === 1; now.close();
  ok(lost && got, "loomi: promises were lost in 2018-size packets and arrive in mine"); }
{ const x = await node(); x.mine.send(new Uint8Array([9, 9, 9, 9, 9]), x.sock.addr);
  ok(await x.stub.getBalance(alice.pubkey) === 10_000, "loomi: garbage from one sender doesn't silence the next"); x.close(); }
{ const x = await node(), mute = x.mine.send; let dropped = 0; x.mine.send = (d, to) => { if (!dropped++) return; mute(d, to); };
  ok(await x.stub.getBalance(alice.pubkey) === 10_000 && dropped === 2, "loomi: a lost question gets asked again"); x.close(); }
console.log(fails ? `${fails} FAILED` : `ALL ${n} PASS`);
process.exit(fails ? 1 : 0);
