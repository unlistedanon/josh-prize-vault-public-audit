import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import * as anchor from "@coral-xyz/anchor";
import { Connection, PublicKey } from "@solana/web3.js";

const ROOT = process.cwd();
const fixtureRoot = path.join(ROOT, ".local-only", "validator-fixtures");
const outDir = path.join(ROOT, ".local-only", "timeout-fixtures");
fs.mkdirSync(outDir, { recursive: true });

const state = JSON.parse(
  fs.readFileSync(path.join(fixtureRoot, "test-state.json"), "utf8")
);

const idl = JSON.parse(
  fs.readFileSync(path.join(ROOT, "target", "idl", "josh_prize_vault.json"), "utf8")
);

const connection = new Connection("http://127.0.0.1:8899", "confirmed");

const vaultKey = new PublicKey(state.vault);
const randomnessKey = new PublicKey(state.randomness);

const vaultInfo = await connection.getAccountInfo(vaultKey, "confirmed");
const randomnessInfo = await connection.getAccountInfo(randomnessKey, "confirmed");

assert(vaultInfo, "Live vault account missing");
assert(randomnessInfo, "Live randomness account missing");

const coder = new anchor.BorshAccountsCoder(idl);
const decoded = coder.decode("PrizeVault", vaultInfo.data);

assert.equal(
  Object.keys(decoded.status)[0],
  "RandomnessBound",
  "Vault is not RandomnessBound"
);

const oldBound = BigInt(decoded.randomness_bound_at.toString());
const oldTimeout = BigInt(decoded.oracle_timeout_at.toString());

const now = BigInt(Math.floor(Date.now() / 1000));
const sevenDays = 7n * 24n * 60n * 60n;

const newTimeout = now - 60n;
const newBound = newTimeout - sevenDays;

function i64le(value) {
  const out = Buffer.alloc(8);
  out.writeBigInt64LE(value);
  return out;
}

function findAll(buffer, needle) {
  const hits = [];
  let offset = 0;

  while (offset <= buffer.length - needle.length) {
    const hit = buffer.indexOf(needle, offset);
    if (hit === -1) break;
    hits.push(hit);
    offset = hit + 1;
  }

  return hits;
}

const patched = Buffer.from(vaultInfo.data);

const boundHits = findAll(patched, i64le(oldBound));
const timeoutHits = findAll(patched, i64le(oldTimeout));

assert.equal(
  boundHits.length,
  1,
  `Expected exactly one randomness_bound_at byte match, found ${boundHits.length}`
);

assert.equal(
  timeoutHits.length,
  1,
  `Expected exactly one oracle_timeout_at byte match, found ${timeoutHits.length}`
);

i64le(newBound).copy(patched, boundHits[0]);
i64le(newTimeout).copy(patched, timeoutHits[0]);

assert.equal(
  patched.length,
  vaultInfo.data.length,
  "Vault account length changed"
);

const verified = coder.decode("PrizeVault", patched);

assert.equal(Object.keys(verified.status)[0], "RandomnessBound");
assert.equal(
  BigInt(verified.randomness_bound_at.toString()),
  newBound
);
assert.equal(
  BigInt(verified.oracle_timeout_at.toString()),
  newTimeout
);
assert.equal(
  BigInt(verified.oracle_timeout_at.toString()) -
    BigInt(verified.randomness_bound_at.toString()),
  sevenDays
);

function fixture(pubkey, account, dataOverride = null) {
  const data = dataOverride ?? account.data;

  return {
    pubkey: pubkey.toBase58(),
    account: {
      lamports: account.lamports,
      data: [Buffer.from(data).toString("base64"), "base64"],
      owner: account.owner.toBase58(),
      executable: Boolean(account.executable),
      rentEpoch: 0,
      space: data.length,
    },
  };
}

fs.writeFileSync(
  path.join(outDir, "expired-vault.json"),
  JSON.stringify(fixture(vaultKey, vaultInfo, patched), null, 2) + "\n"
);

fs.writeFileSync(
  path.join(outDir, "unrevealed-randomness.json"),
  JSON.stringify(fixture(randomnessKey, randomnessInfo), null, 2) + "\n"
);

fs.writeFileSync(
  path.join(ROOT, ".local-only", "timeout-meta.json"),
  JSON.stringify({
    vault: vaultKey.toBase58(),
    randomness: randomnessKey.toBase58(),
    status: "RandomnessBound",
    originalRandomnessBoundAt: oldBound.toString(),
    originalOracleTimeoutAt: oldTimeout.toString(),
    testRandomnessBoundAt: newBound.toString(),
    testOracleTimeoutAt: newTimeout.toString(),
    windowSeconds: sevenDays.toString(),
    randomnessBoundOffset: boundHits[0],
    oracleTimeoutOffset: timeoutHits[0],
    vaultLamports: vaultInfo.lamports,
    vaultBytes: patched.length,
  }, null, 2) + "\n"
);

console.log("TIMEOUT FIXTURE CREATED");
console.log("status: RandomnessBound");
console.log("7-day window:", sevenDays.toString(), "seconds");
console.log("randomness_bound_at offset:", boundHits[0]);
console.log("oracle_timeout_at offset:", timeoutHits[0]);
console.log("oracleTimeoutAt:", newTimeout.toString());
console.log("vaultLamports:", vaultInfo.lamports);
console.log("vaultBytes:", patched.length);