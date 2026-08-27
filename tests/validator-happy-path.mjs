import fs from "node:fs";
import path from "node:path";
import assert from "node:assert/strict";
import * as anchor from "@coral-xyz/anchor";
import {
  ComputeBudgetProgram,
  Connection,
  Keypair,
  LAMPORTS_PER_SOL,
  PublicKey,
  SYSVAR_SLOT_HASHES_PUBKEY,
  SystemProgram,
} from "@solana/web3.js";

const ROOT = process.cwd();
const STATE_PATH = path.join(ROOT, ".local-only", "validator-fixtures", "test-state.json");
const RUNTIME_PATH = path.join(ROOT, ".local-only", "validator-fixtures", "runtime-state.json");
const IDL_PATH = path.join(ROOT, "target", "idl", "josh_prize_vault.json");

const TOKEN_PROGRAM =
  new PublicKey("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const ASSOCIATED_TOKEN_PROGRAM =
  new PublicKey("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
const WRAPPED_SOL_MINT =
  new PublicKey("So11111111111111111111111111111111111111112");

const PRIZE = 5 * LAMPORTS_PER_SOL;
const CLAIM_WINDOW_SECONDS = 180 * 24 * 60 * 60;

function keypair(bytes) {
  return Keypair.fromSecretKey(Uint8Array.from(bytes));
}

function statusName(status) {
  return Object.keys(status)[0];
}

function errorText(error) {
  const logs = Array.isArray(error?.logs) ? error.logs.join("\n") : "";
  return `${error?.message ?? error}\n${logs}`;
}

async function expectReject(label, action, pattern) {
  try {
    await action();
  } catch (error) {
    const text = errorText(error);
    if (pattern) {
      assert.match(text, pattern, `${label} failed unexpectedly:\n${text}`);
    }
    console.log(`PASS reject: ${label}`);
    return;
  }
  assert.fail(`${label} unexpectedly succeeded`);
}

const state = JSON.parse(fs.readFileSync(STATE_PATH, "utf8"));
const runtime = JSON.parse(fs.readFileSync(RUNTIME_PATH, "utf8"));
const idl = JSON.parse(fs.readFileSync(IDL_PATH, "utf8"));

assert.equal(
  runtime.revealResult?.status,
  "available",
  "Exact Switchboard reveal payload is unavailable; infrastructure blocked"
);

const endpoint =
  process.argv.find((v) => v.startsWith("--rpc="))?.slice(6) ??
  "http://127.0.0.1:8899";

const connection = new Connection(endpoint, "confirmed");

const collectionAuthority = keypair(state.keypairs.collectionAuthority);
const treasury = keypair(state.keypairs.treasury);
const attacker = keypair(state.keypairs.attacker);
const priorOwner = keypair(state.keypairs.priorOwner);
const currentOwner = keypair(state.keypairs.currentOwner);

const wallet = new anchor.Wallet(collectionAuthority);
const provider = new anchor.AnchorProvider(connection, wallet, {
  commitment: "confirmed",
  preflightCommitment: "confirmed",
});
const program = new anchor.Program(idl, provider);

const vault = new PublicKey(state.vault);
const randomness = new PublicKey(runtime.support.randomness);
const switchboardProgram = new PublicKey(state.switchboardProgram);
const queue = new PublicKey(state.queue);
const oracle = new PublicKey(state.oracle);
const stats = new PublicKey(state.stats);

assert(randomness.equals(new PublicKey(state.randomness)));

const [randomnessAuthority] = PublicKey.findProgramAddressSync(
  [
    Buffer.from("josh-draw-authority-v1"),
    vault.toBuffer(),
    treasury.publicKey.toBuffer(),
  ],
  new PublicKey(state.vaultProgram),
);

const [programState] = PublicKey.findProgramAddressSync(
  [Buffer.from("STATE")],
  switchboardProgram,
);

const [rewardEscrow] = PublicKey.findProgramAddressSync(
  [
    randomness.toBuffer(),
    TOKEN_PROGRAM.toBuffer(),
    WRAPPED_SOL_MINT.toBuffer(),
  ],
  ASSOCIATED_TOKEN_PROGRAM,
);

let vaultData = await program.account.prizeVault.fetch(vault);
assert.equal(statusName(vaultData.status), "randomnessBound");

console.log("PASS pre-reveal: exact 15 SOL vault is RandomnessBound");

const gateway = runtime.revealResult.gateway;

await program.methods
  .revealAndFinalize(
    Array.from(gateway.signature),
    gateway.recoveryId,
    Array.from(gateway.value),
  )
  .accountsStrict({
    vault,
    randomnessAccount: randomness,
    oracle,
    queue,
    stats,
    randomnessAuthority,
    payer: attacker.publicKey,
    recentSlothashes: SYSVAR_SLOT_HASHES_PUBKEY,
    rewardEscrow,
    tokenProgram: TOKEN_PROGRAM,
    wrappedSolMint: WRAPPED_SOL_MINT,
    programState,
    switchboardProgram,
    systemProgram: SystemProgram.programId,
  })
  .signers([attacker])
  .preInstructions([
    ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 }),
  ])
  .rpc();

vaultData = await program.account.prizeVault.fetch(vault);

assert.equal(statusName(vaultData.status), "winnersFinalized");

const winners = vaultData.winners.map((x) => new PublicKey(x));
assert.equal(new Set(winners.map((x) => x.toBase58())).size, 3);

const finalizedAt = Number(vaultData.winnersFinalizedAt.toString());
const deadline = Number(vaultData.claimDeadline.toString());
assert.equal(deadline - finalizedAt, CLAIM_WINDOW_SECONDS);

console.log("PASS permissionless reveal/finalize: unrelated attacker payer finalized 3 immutable winners");
console.log("WINNERS:");
winners.forEach((winner, i) => console.log(`  ${i}: ${winner.toBase58()}`));
console.log("PASS claim deadline: exactly 180 days from finalization");

await expectReject(
  "prior/non-owner cannot claim winning JOSH",
  () =>
    program.methods
      .claimPrize(0)
      .accountsStrict({
        vault,
        claimant: priorOwner.publicKey,
        winningAsset: winners[0],
      })
      .signers([priorOwner])
      .rpc(),
  /WrongAssetOwner|current owner|custom program error/i,
);

for (let position = 0; position < 3; position += 1) {
  const ownerBefore = await connection.getBalance(
    currentOwner.publicKey,
    "confirmed",
  );
  const vaultBefore = await connection.getBalance(vault, "confirmed");

  await program.methods
    .claimPrize(position)
    .accountsStrict({
      vault,
      claimant: currentOwner.publicKey,
      winningAsset: winners[position],
    })
    .signers([currentOwner])
    .rpc();

  const ownerAfter = await connection.getBalance(
    currentOwner.publicKey,
    "confirmed",
  );
  const vaultAfter = await connection.getBalance(vault, "confirmed");

  assert.equal(ownerAfter - ownerBefore, PRIZE);
  assert.equal(vaultBefore - vaultAfter, PRIZE);

  const info = await connection.getAccountInfo(vault, "confirmed");
  assert(info);

  const rent = await connection.getMinimumBalanceForRentExemption(
    info.data.length,
    "confirmed",
  );

  const remaining = 2 - position;
  assert.equal(info.lamports, rent + remaining * PRIZE);

  console.log(
    `PASS claim ${position}: current owner received exactly 5 SOL; ${remaining} prize liabilities remain`,
  );

  if (position === 0) {
    await expectReject(
      "duplicate claim of prize 0",
      () =>
        program.methods
          .claimPrize(0)
          .accountsStrict({
            vault,
            claimant: currentOwner.publicKey,
            winningAsset: winners[0],
          })
          .signers([currentOwner])
          .rpc(),
      /PrizeAlreadyClaimed|already claimed|PrizeAlreadyTerminal|custom program error/i,
    );
  }
}

vaultData = await program.account.prizeVault.fetch(vault);
assert.equal(statusName(vaultData.status), "complete");

console.log("PASS terminal state: all three prizes resolved, vault is Complete");

await expectReject(
  "terminal close cannot redirect rent to wrong treasury",
  () =>
    program.methods
      .closeVault()
      .accountsStrict({
        vault,
        treasury: priorOwner.publicKey,
        caller: attacker.publicKey,
      })
      .signers([attacker])
      .rpc(),
  /Unauthorized|custom program error/i,
);

const vaultInfo = await connection.getAccountInfo(vault, "confirmed");
assert(vaultInfo);

const remainingRent = vaultInfo.lamports;
const treasuryBeforeClose = await connection.getBalance(
  treasury.publicKey,
  "confirmed",
);

await program.methods
  .closeVault()
  .accountsStrict({
    vault,
    treasury: treasury.publicKey,
    caller: attacker.publicKey,
  })
  .signers([attacker])
  .rpc();

assert.equal(await connection.getAccountInfo(vault, "confirmed"), null);

const treasuryAfterClose = await connection.getBalance(
  treasury.publicKey,
  "confirmed",
);

assert.equal(treasuryAfterClose - treasuryBeforeClose, remainingRent);

console.log("PASS permissionless close: remaining vault rent returned only to fixed treasury");
console.log("REAL REVEAL + CLAIM HAPPY PATH PASSED");
