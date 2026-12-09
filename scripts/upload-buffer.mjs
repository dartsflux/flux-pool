// Throttled uploader for a BPF Upgradeable Loader buffer account (testnet only).
// Use when `solana program deploy` is blocked by an RPC's burst limits: this writes the buffer at a
// steady rate, after which the CLI deploy with --buffer only has to send the final transaction.
// Usage: PAYER=<keypair.json> BUFFER=<buffer address> [SO=<program.so>] node scripts/upload-buffer.mjs
import fs from "node:fs";
import crypto from "node:crypto";

const SO = process.env.SO || new URL("../target/deploy/flux_pool.so", import.meta.url).pathname;
const PAYER_FILE = process.env.PAYER;
const BUFFER = process.env.BUFFER;
if (!PAYER_FILE || !BUFFER) { console.error("set PAYER and BUFFER"); process.exit(1); }
const LOADER = "BPFLoaderUpgradeab1e11111111111111111111111";
const GENESIS = "4uhcVJyU9pJkvQyS88uRDiswHXSCkY3zQawwpjk2NsNY";
const ENDPOINTS = ["https://solana-testnet-rpc.publicnode.com", "https://api.testnet.solana.com"];
const CHUNK = 900;
const HEADER = 37;
const CONC = Number(process.env.CONC || 4);
const GAP_MS = Number(process.env.GAP_MS || 250); // min gap between sends

const A = "123456789ABCDEFGHJKLMNPQRSTUVWXYZabcdefghijkmnopqrstuvwxyz";
const b58enc = (buf) => {
  let n = BigInt("0x" + (Buffer.from(buf).toString("hex") || "0"));
  let s = "";
  while (n > 0n) { s = A[Number(n % 58n)] + s; n /= 58n; }
  for (const b of buf) { if (b === 0) s = "1" + s; else break; }
  return s;
};
const b58dec = (s) => {
  let n = 0n;
  for (const c of s) n = n * 58n + BigInt(A.indexOf(c));
  let hex = n.toString(16); if (hex.length % 2) hex = "0" + hex;
  let out = n === 0n ? Buffer.alloc(0) : Buffer.from(hex, "hex");
  let z = 0; for (const c of s) { if (c === "1") z++; else break; }
  return Buffer.concat([Buffer.alloc(z), out]);
};

// key (read at runtime only, never printed)
const kp = JSON.parse(fs.readFileSync(PAYER_FILE, "utf8"));
const seed = Buffer.from(kp.slice(0, 32));
const pubBytes = Buffer.from(kp.slice(32, 64));
const privKey = crypto.createPrivateKey({
  key: Buffer.concat([Buffer.from("302e020100300506032b657004220420", "hex"), seed]),
  format: "der", type: "pkcs8",
});
const payerAddr = b58enc(pubBytes);
console.log("payer", payerAddr);
const bufferKey = b58dec(BUFFER), loaderKey = b58dec(LOADER);

const so = fs.readFileSync(SO);
const sha = (b) => crypto.createHash("sha256").update(b).digest("hex");
console.log("file bytes", so.length, "sha256", sha(so));

let ep = 0;
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
let penalty = 0; // extra ms between sends after throttling
let lastSend = 0;

async function rpc(method, params, { retries = 8 } = {}) {
  for (let a = 0; ; a++) {
    try {
      const r = await fetch(ENDPOINTS[ep], {
        method: "POST", headers: { "content-type": "application/json" }, signal: AbortSignal.timeout(20000),
        body: JSON.stringify({ jsonrpc: "2.0", id: 1, method, params }),
      });
      if (r.status === 403 || r.status === 429) {
        penalty = Math.min(penalty ? penalty * 2 : 500, 8000);
        const wait = Math.min(2000 * 2 ** a, 60000);
        console.log(`  ${r.status} from ${ENDPOINTS[ep]}; sleeping ${wait}ms`);
        if (a >= 3 && ep === 0) { ep = 1; console.log("  switching to", ENDPOINTS[ep]); }
        else if (a >= 3 && ep === 1) { ep = 0; }
        await sleep(wait);
        if (a >= retries) throw new Error("throttled");
        continue;
      }
      const j = await r.json();
      if (j.error) throw new Error(JSON.stringify(j.error));
      penalty = Math.max(0, penalty / 2 - 50);
      return j.result;
    } catch (e) {
      if (String(e.message).startsWith("{")) throw e;
      if (a >= retries) throw e;
      await sleep(Math.min(1000 * 2 ** a, 30000));
    }
  }
}

const cu16 = (n) => { const o = []; while (true) { let b = n & 0x7f; n >>= 7; if (n) o.push(b | 0x80); else { o.push(b); break; } } return Buffer.from(o); };

let blockhash = null, bhAt = 0;
async function getBlockhash() {
  if (!blockhash || Date.now() - bhAt > 30000) {
    const r = await rpc("getLatestBlockhash", [{ commitment: "confirmed" }]);
    blockhash = b58dec(r.value.blockhash); bhAt = Date.now();
  }
  return blockhash;
}

function buildTx(offset, data, bh) {
  const ix = Buffer.alloc(16 + data.length);
  ix.writeUInt32LE(1, 0); ix.writeUInt32LE(offset, 4); ix.writeBigUInt64LE(BigInt(data.length), 8);
  data.copy(ix, 16);
  const msg = Buffer.concat([
    Buffer.from([1, 0, 1]),
    cu16(3), pubBytes, bufferKey, loaderKey,
    bh,
    cu16(1), Buffer.from([2]), cu16(2), Buffer.from([1, 0]), cu16(ix.length), ix,
  ]);
  const sig = crypto.sign(null, msg, privKey);
  return Buffer.concat([cu16(1), sig, msg]);
}

async function fetchBuffer() {
  const r = await rpc("getAccountInfo", [BUFFER, { encoding: "base64", commitment: "confirmed" }]);
  if (!r.value) throw new Error("buffer account missing");
  const data = Buffer.from(r.value.data[0], "base64");
  if (r.value.owner !== LOADER) throw new Error("buffer owner mismatch");
  if (data.readUInt32LE(0) !== 1 || data[4] !== 1 || !data.subarray(5, 37).equals(pubBytes)) throw new Error("buffer authority mismatch");
  if (data.length - HEADER < so.length) throw new Error(`buffer too small: ${data.length - HEADER} < ${so.length}`);
  return data.subarray(HEADER);
}

// genesis check
const gh = await rpc("getGenesisHash", []);
if (gh !== GENESIS) { console.log("GENESIS MISMATCH", gh); process.exit(1); }

const t0 = Date.now();
for (let pass = 1; pass <= 30; pass++) {
  const onchain = await fetchBuffer();
  const todo = [];
  for (let off = 0; off < so.length; off += CHUNK) {
    const want = so.subarray(off, Math.min(off + CHUNK, so.length));
    if (!onchain.subarray(off, off + want.length).equals(want)) todo.push(off);
  }
  console.log(`pass ${pass}: ${todo.length} chunks to write (${Math.round((Date.now() - t0) / 1000)}s)`);
  if (todo.length === 0) break;
  let idx = 0, done = 0;
  const worker = async () => {
    while (idx < todo.length) {
      const off = todo[idx++];
      const slot = Math.max(Date.now(), lastSend + GAP_MS + penalty); lastSend = slot;
      const wait = slot - Date.now();
      if (wait > 0) await sleep(wait);
      const data = so.subarray(off, Math.min(off + CHUNK, so.length));
      try {
        const bh = await getBlockhash();
        const tx = buildTx(off, data, bh);
        await rpc("sendTransaction", [tx.toString("base64"), { encoding: "base64", skipPreflight: true, maxRetries: 3 }], { retries: 6 });
      } catch (e) { console.log("  send failed", off, String(e.message).slice(0, 120)); }
      if (++done % 10 === 0) console.log(`  sent ${done}/${todo.length}`);
    }
  };
  await Promise.all(Array.from({ length: CONC }, worker));
  console.log("  waiting for confirmations");
  await sleep(15000);
}

const fin = await fetchBuffer();
const finSha = sha(Buffer.from(fin.subarray(0, so.length)));
console.log("on-chain sha256", finSha, finSha === sha(so) ? "MATCH" : "MISMATCH");
process.exit(finSha === sha(so) ? 0 : 2);
