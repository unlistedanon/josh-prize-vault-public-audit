import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import * as anchor from "@coral-xyz/anchor";
import {
  AddressLookupTableProgram,
  ComputeBudgetProgram,
  Connection,
  Keypair,
  LAMPORTS_PER_SOL,
  PublicKey,
  SYSVAR_SLOT_HASHES_PUBKEY,
  SystemProgram,
  Transaction,
} from "@solana/web3.js";

const ROOT = process.cwd();
const FIXTURE_ROOT = path.join(ROOT, ".local-only", "validator-fixtures");
const TEST_STATE_PATH = path.join(FIXTURE_ROOT, "test-state.json");
const RUNTIME_STATE_PATH = path.join(FIXTURE_ROOT, "runtime-state.json");
const IDL_PATH = path.join(ROOT, "target", "idl", "josh_prize_vault.json");

const TOKEN_PROGRAM = new PublicKey("TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA");
const ASSOCIATED_TOKEN_PROGRAM = new PublicKey("ATokenGPvbdGVxr1b2hvZbsiqW5xWH25efTNsLJA8knL");
const WRAPPED_SOL_MINT = new PublicKey("So11111111111111111111111111111111111111112");
const ORACLE_GATEWAY = "https://92.222.100.185.xip.switchboard-oracles.xyz/mainnet";
const REQUIRED_RESERVE = 15_000_000_000;
const SWITCHBOARD_RANDOMNESS_SIZE = 184;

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
      assert.match(text, pattern, `${label} failed for an unexpected reason:\n${text}`);
    }
    console.log(`PASS reject: ${label}`);
    return text;
  }
  assert.fail(`${label} unexpectedly succeeded`);
}

async function deriveProgramData(connection, programId) {
  const account = await connection.getAccountInfo(programId, "confirmed");
  assert(account, "JOSH program account is missing");
  assert(account.executable, "JOSH program must be executable");
  assert(account.data.length >= 36, "JOSH program account is not upgradeable-loader format");
  return new PublicKey(account.data.subarray(4, 36));
}

function randomnessSupport(state, recentSlot, switchboardProgram) {
  const randomness = new PublicKey(state.randomness);
  const vault = new PublicKey(state.vault);
  const treasury = keypair(state.keypairs.treasury).publicKey;
  const [randomnessAuthority] = PublicKey.findProgramAddressSync(
    [Buffer.from("josh-draw-authority-v1"), vault.toBuffer(), treasury.toBuffer()],
    new PublicKey(state.vaultProgram),
  );
  const [programState] = PublicKey.findProgramAddressSync(
    [Buffer.from("STATE")],
    switchboardProgram,
  );
  const [lutSigner] = PublicKey.findProgramAddressSync(
    [Buffer.from("LutSigner"), randomness.toBuffer()],
    switchboardProgram,
  );
  const slotBytes = Buffer.alloc(8);
  slotBytes.writeBigUInt64LE(BigInt(recentSlot));
  const [lut] = PublicKey.findProgramAddressSync(
    [lutSigner.toBuffer(), slotBytes],
    AddressLookupTableProgram.programId,
  );
  const [rewardEscrow] = PublicKey.findProgramAddressSync(
    [randomness.toBuffer(), TOKEN_PROGRAM.toBuffer(), WRAPPED_SOL_MINT.toBuffer()],
    ASSOCIATED_TOKEN_PROGRAM,
  );
  return { randomness, randomnessAuthority, programState, lutSigner, lut, rewardEscrow };
}

function parseRandomness(data) {
  assert(data.length >= SWITCHBOARD_RANDOMNESS_SIZE, "randomness account is too small");
  return {
    authority: new PublicKey(data.subarray(8, 40)),
    queue: new PublicKey(data.subarray(40, 72)),
    seedSlothash: Buffer.from(data.subarray(72, 104)),
    seedSlot: data.readBigUInt64LE(104),
    oracle: new PublicKey(data.subarray(112, 144)),
    revealSlot: data.readBigUInt64LE(144),
    value: Buffer.from(data.subarray(152, 184)),
  };
}

async function context() {
  const modeArg = process.argv.find((value) => value.startsWith("--mode="));
  const rpcArg = process.argv.find((value) => value.startsWith("--rpc="));
  const mode = modeArg?.slice("--mode=".length) ?? "real-setup";
  const endpoint = rpcArg?.slice("--rpc=".length) ?? "http://127.0.0.1:8899";
  const state = JSON.parse(fs.readFileSync(TEST_STATE_PATH, "utf8"));
  const idl = JSON.parse(fs.readFileSync(IDL_PATH, "utf8"));
  const connection = new Connection(endpoint, "confirmed");
  const collectionAuthority = keypair(state.keypairs.collectionAuthority);
  const wallet = new anchor.Wallet(collectionAuthority);
  const provider = new anchor.AnchorProvider(connection, wallet, {
    commitment: "confirmed",
    preflightCommitment: "confirmed",
  });
  const program = new anchor.Program(idl, provider);
  return {
    mode,
    endpoint,
    state,
    connection,
    provider,
    program,
    collectionAuthority,
    treasury: keypair(state.keypairs.treasury),
    attacker: keypair(state.keypairs.attacker),
    priorOwner: keypair(state.keypairs.priorOwner),
    currentOwner: keypair(state.keypairs.currentOwner),
    collection: new PublicKey(state.collection),
    fakeCollection: new PublicKey(state.fakeCollection),
    vault: new PublicKey(state.vault),
    switchboardProgram: new PublicKey(state.switchboardProgram),
    queue: new PublicKey(state.queue),
    oracle: new PublicKey(state.oracle),
    stats: new PublicKey(state.stats),
    assets: state.assets.map((value) => new PublicKey(value)),
  };
}

async function initializeBase(ctx) {
  const {
    connection,
    program,
    collectionAuthority,
    treasury,
    collection,
    fakeCollection,
    vault,
    switchboardProgram,
    queue,
  } = ctx;
  const programData = await deriveProgramData(connection, program.programId);
  const now = Math.floor(Date.now() / 1000);
  const [fakeVault] = PublicKey.findProgramAddressSync(
    [Buffer.from("josh-prize-vault-v1"), fakeCollection.toBuffer()],
    program.programId,
  );

  await expectReject(
    "System-owned fake collection",
    () => program.methods.initialize(
      treasury.publicKey,
      queue,
      new anchor.BN(now),
    ).accountsStrict({
      vault: fakeVault,
      collectionAuthority: collectionAuthority.publicKey,
      collection: fakeCollection,
      prizeVaultProgram: program.programId,
      programData,
      systemProgram: SystemProgram.programId,
    }).rpc(),
    /InvalidCollectionOwner|collection account is not owned by Metaplex Core/i,
  );

  await program.methods.initialize(
    treasury.publicKey,
    queue,
    new anchor.BN(now),
  ).accountsStrict({
    vault,
    collectionAuthority: collectionAuthority.publicKey,
    collection,
    prizeVaultProgram: program.programId,
    programData,
    systemProgram: SystemProgram.programId,
  }).rpc();
  const vaultData = await program.account.prizeVault.fetch(vault);
  assert.equal(statusName(vaultData.status), "funding");
  assert.equal(vaultData.registeredAssets.length, 0);
  console.log("PASS initialize: immutable JOSH program and real Core-owned collection");
}

async function initializeRandomness(ctx, switchboardProgram) {
  const recentSlot = await ctx.connection.getSlot("finalized");
  const support = randomnessSupport(ctx.state, recentSlot, switchboardProgram);
  await ctx.program.methods.initializeRandomness(new anchor.BN(recentSlot)).accountsStrict({
    vault: ctx.vault,
    payer: ctx.collectionAuthority.publicKey,
    randomnessAccount: support.randomness,
    randomnessAuthority: support.randomnessAuthority,
    queue: ctx.queue,
    rewardEscrow: support.rewardEscrow,
    programState: support.programState,
    lutSigner: support.lutSigner,
    lut: support.lut,
    switchboardProgram,
    tokenProgram: TOKEN_PROGRAM,
    associatedTokenProgram: ASSOCIATED_TOKEN_PROGRAM,
    wrappedSolMint: WRAPPED_SOL_MINT,
    addressLookupTableProgram: AddressLookupTableProgram.programId,
    systemProgram: SystemProgram.programId,
  }).preInstructions([
    ComputeBudgetProgram.setComputeUnitLimit({ units: 1_000_000 }),
  ]).rpc();
  return { recentSlot, ...support };
}

async function fakeProgramChecks(ctx) {
  await initializeBase(ctx);
  const recentSlot = await ctx.connection.getSlot("finalized");
  const wrongSupport = randomnessSupport(ctx.state, recentSlot, SystemProgram.programId);
  await expectReject(
    "executable wrong program ID",
    () => ctx.program.methods.initializeRandomness(new anchor.BN(recentSlot)).accountsStrict({
      vault: ctx.vault,
      payer: ctx.collectionAuthority.publicKey,
      randomnessAccount: wrongSupport.randomness,
      randomnessAuthority: wrongSupport.randomnessAuthority,
      queue: ctx.queue,
      rewardEscrow: wrongSupport.rewardEscrow,
      programState: wrongSupport.programState,
      lutSigner: wrongSupport.lutSigner,
      lut: wrongSupport.lut,
      switchboardProgram: SystemProgram.programId,
      tokenProgram: TOKEN_PROGRAM,
      associatedTokenProgram: ASSOCIATED_TOKEN_PROGRAM,
      wrappedSolMint: WRAPPED_SOL_MINT,
      addressLookupTableProgram: AddressLookupTableProgram.programId,
      systemProgram: SystemProgram.programId,
    }).rpc(),
    /InvalidSwitchboardProgram|official Switchboard program account is invalid/i,
  );

  await expectReject(
    "exact Switchboard ID but non-executable fake account",
    () => initializeRandomness(ctx, ctx.switchboardProgram),
    /InvalidSwitchboardProgram|official Switchboard program account is invalid/i,
  );
  console.log("PASS fake-program suite");
}

async function registerAllAssets(ctx) {
  const firstIx = await ctx.program.methods.registerAsset().accountsStrict({
    vault: ctx.vault,
    payer: ctx.collectionAuthority.publicKey,
    asset: ctx.assets[0],
    systemProgram: SystemProgram.programId,
  }).instruction();
  await ctx.provider.sendAndConfirm(new Transaction().add(firstIx), []);
  await expectReject(
    "duplicate registry asset",
    () => ctx.program.methods.registerAsset().accountsStrict({
      vault: ctx.vault,
      payer: ctx.collectionAuthority.publicKey,
      asset: ctx.assets[0],
      systemProgram: SystemProgram.programId,
    }).rpc(),
    /DuplicateAsset|already registered/i,
  );

  const batchSize = 5;
  for (let offset = 1; offset < ctx.assets.length; offset += batchSize) {
    const transaction = new Transaction().add(
      ComputeBudgetProgram.setComputeUnitLimit({ units: 1_200_000 }),
    );
    for (const asset of ctx.assets.slice(offset, offset + batchSize)) {
      transaction.add(await ctx.program.methods.registerAsset().accountsStrict({
        vault: ctx.vault,
        payer: ctx.collectionAuthority.publicKey,
        asset,
        systemProgram: SystemProgram.programId,
      }).instruction());
    }
    await ctx.provider.sendAndConfirm(transaction, []);
  }
  const vaultData = await ctx.program.account.prizeVault.fetch(ctx.vault);
  assert.equal(vaultData.registeredAssets.length, 420);
  console.log("PASS registry: 420 unique Core assets, duplicate rejected");
}

function beginAccounts(ctx, support) {
  return {
    vault: ctx.vault,
    treasury: ctx.treasury.publicKey,
    collection: ctx.collection,
    randomnessAccount: support.randomness,
    randomnessAuthority: support.randomnessAuthority,
    queue: ctx.queue,
    oracle: ctx.oracle,
    recentSlothashes: SYSVAR_SLOT_HASHES_PUBKEY,
    switchboardProgram: ctx.switchboardProgram,
    systemProgram: SystemProgram.programId,
  };
}

async function attemptGatewayReveal(ctx, support, randomnessData) {
  const response = await fetch(`${ORACLE_GATEWAY}/gateway/api/v1/randomness_reveal`, {
    method: "POST",
    headers: { "content-type": "application/json" },
    body: JSON.stringify({
      slothash: [...randomnessData.seedSlothash],
      randomness_key: support.randomness.toBuffer().toString("hex"),
      slot: Number(randomnessData.seedSlot),
      rpc: ctx.endpoint,
    }),
    signal: AbortSignal.timeout(20_000),
  });
  const text = await response.text();
  if (!response.ok) {
    throw new Error(`gateway HTTP ${response.status}: ${text.slice(0, 1000)}`);
  }
  const parsed = JSON.parse(text);
  return {
    signature: [...Buffer.from(parsed.signature, "base64")],
    recoveryId: parsed.recovery_id,
    value: [...Buffer.from(parsed.value)],
  };
}

async function realSetup(ctx) {
  await initializeBase(ctx);
  const support = await initializeRandomness(ctx, ctx.switchboardProgram);
  const initializedAccount = await ctx.connection.getAccountInfo(support.randomness, "confirmed");
  assert(initializedAccount, "Switchboard did not initialize the dedicated randomness PDA");
  assert(initializedAccount.owner.equals(ctx.switchboardProgram));
  let randomnessData = parseRandomness(initializedAccount.data);
  assert.equal(randomnessData.seedSlot, 0n);
  assert(randomnessData.authority.equals(support.randomnessAuthority));
  assert(randomnessData.queue.equals(ctx.queue));
  console.log("PASS Switchboard CPI: dedicated PDA initialized under exact executable program");

  await registerAllAssets(ctx);
  assert.equal(
    await ctx.connection.getBalance(ctx.treasury.publicKey, "confirmed"),
    REQUIRED_RESERVE - 1,
    "local fixture treasury must begin one lamport below the reserve",
  );
  await expectReject(
    "atomic bind/fund with treasury one lamport short",
    () => ctx.program.methods.beginDrawing().accountsStrict(beginAccounts(ctx, support))
      .signers([ctx.treasury])
      .preInstructions([ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 })])
      .rpc(),
    /insufficient|VaultInsolvent|custom program error|failed/i,
  );
  let vaultData = await ctx.program.account.prizeVault.fetch(ctx.vault);
  assert.equal(statusName(vaultData.status), "funding");
  randomnessData = parseRandomness((await ctx.connection.getAccountInfo(support.randomness)).data);
  assert.equal(randomnessData.seedSlot, 0n, "failed atomic transition left a commitment behind");
  assert.equal(await ctx.connection.getBalance(ctx.treasury.publicKey), REQUIRED_RESERVE - 1);
  console.log("PASS atomic rollback: no commitment and no reserve when funding is one lamport short");

  await ctx.provider.sendAndConfirm(new Transaction().add(SystemProgram.transfer({
    fromPubkey: ctx.attacker.publicKey,
    toPubkey: ctx.treasury.publicKey,
    lamports: 1,
  })), [ctx.attacker]);
  await ctx.program.methods.beginDrawing().accountsStrict(beginAccounts(ctx, support))
    .signers([ctx.treasury])
    .preInstructions([ComputeBudgetProgram.setComputeUnitLimit({ units: 1_400_000 })])
    .rpc();
  vaultData = await ctx.program.account.prizeVault.fetch(ctx.vault);
  assert.equal(statusName(vaultData.status), "randomnessBound");
  randomnessData = parseRandomness((await ctx.connection.getAccountInfo(support.randomness)).data);
  assert(randomnessData.seedSlot > 0n);
  assert(!randomnessData.seedSlothash.equals(Buffer.alloc(32)));
  assert(randomnessData.oracle.equals(ctx.oracle));
  assert.equal(vaultData.randomnessSeedSlot.toString(), randomnessData.seedSlot.toString());
  assert(Buffer.from(vaultData.randomnessSeedSlothash).equals(randomnessData.seedSlothash));
  console.log("PASS atomic bind/fund: exact commitment and 15 SOL liability stored together");

  await expectReject(
    "second commit/rebind",
    () => ctx.program.methods.beginDrawing().accountsStrict(beginAccounts(ctx, support))
      .signers([ctx.treasury])
      .rpc(),
    /InvalidStatus|required lifecycle status/i,
  );
  await expectReject(
    "oracle abort before seven-day deadline",
    () => ctx.program.methods.abortOracleFailure().accountsStrict({
      vault: ctx.vault,
      randomnessAccount: support.randomness,
      treasury: ctx.treasury.publicKey,
    }).rpc(),
    /OracleTimeoutNotReached|seven-day oracle failure window/i,
  );

  const vaultInfo = await ctx.connection.getAccountInfo(ctx.vault, "confirmed");
  const rent = await ctx.connection.getMinimumBalanceForRentExemption(vaultInfo.data.length, "confirmed");
  const preDonationSurplus = vaultInfo.lamports - rent - REQUIRED_RESERVE;
  assert.equal(preDonationSurplus, 0, "vault had unexplained surplus before forced donation");
  const forcedDonation = LAMPORTS_PER_SOL;
  await ctx.provider.sendAndConfirm(new Transaction().add(SystemProgram.transfer({
    fromPubkey: ctx.attacker.publicKey,
    toPubkey: ctx.vault,
    lamports: forcedDonation,
  })), [ctx.attacker]);
  await expectReject(
    "surplus withdrawal one lamport too high",
    () => ctx.program.methods.withdrawSurplus(new anchor.BN(forcedDonation + 1)).accountsStrict({
      vault: ctx.vault,
      treasury: ctx.treasury.publicKey,
    }).rpc(),
    /WithdrawalExceedsSurplus|consume rent or an unresolved prize liability/i,
  );
  await ctx.program.methods.withdrawSurplus(new anchor.BN(forcedDonation)).accountsStrict({
    vault: ctx.vault,
    treasury: ctx.treasury.publicKey,
  }).rpc();
  const protectedBalance = await ctx.connection.getBalance(ctx.vault, "confirmed");
  assert.equal(protectedBalance, rent + REQUIRED_RESERVE);
  console.log("PASS withdrawal law: forced surplus exits, reserve plus rent remains exact");

  let revealResult = { status: "blocked" };
  try {
    const gateway = await attemptGatewayReveal(ctx, support, randomnessData);
    revealResult = { status: "available", gateway };
    console.log("PASS gateway returned a reveal for the exact local commitment");
  } catch (error) {
    revealResult = { status: "blocked", error: errorText(error).slice(0, 2000) };
    console.log(`BLOCKED exact reveal: ${revealResult.error}`);
  }

  const currentSlot = await ctx.connection.getSlot("confirmed");
  const runtimeState = {
    createdAt: new Date().toISOString(),
    currentSlot,
    warpSlot: currentSlot + 2_000_000,
    support: Object.fromEntries(
      Object.entries(support).map(([name, value]) => [name, value instanceof PublicKey ? value.toBase58() : value]),
    ),
    bound: {
      seedSlot: randomnessData.seedSlot.toString(),
      seedSlothash: randomnessData.seedSlothash.toString("hex"),
      oracle: randomnessData.oracle.toBase58(),
    },
    revealResult,
  };
  fs.writeFileSync(RUNTIME_STATE_PATH, `${JSON.stringify(runtimeState, null, 2)}\n`, {
    encoding: "utf8",
    mode: 0o600,
  });
  console.log(JSON.stringify({ phase: "real-setup", runtimeState: RUNTIME_STATE_PATH, ...runtimeState }));
}

async function realAbort(ctx) {
  const runtime = JSON.parse(fs.readFileSync(RUNTIME_STATE_PATH, "utf8"));
  const vaultBefore = await ctx.program.account.prizeVault.fetch(ctx.vault);
  assert.equal(statusName(vaultBefore.status), "randomnessBound");
  const treasuryBefore = await ctx.connection.getBalance(ctx.treasury.publicKey, "confirmed");
  await ctx.program.methods.abortOracleFailure().accountsStrict({
    vault: ctx.vault,
    randomnessAccount: new PublicKey(runtime.support.randomness),
    treasury: ctx.treasury.publicKey,
  }).rpc();
  const vaultAfter = await ctx.program.account.prizeVault.fetch(ctx.vault);
  assert.equal(statusName(vaultAfter.status), "aborted");
  const treasuryAfter = await ctx.connection.getBalance(ctx.treasury.publicKey, "confirmed");
  assert.equal(treasuryAfter - treasuryBefore, REQUIRED_RESERVE);
  const vaultInfo = await ctx.connection.getAccountInfo(ctx.vault, "confirmed");
  const rent = await ctx.connection.getMinimumBalanceForRentExemption(vaultInfo.data.length, "confirmed");
  assert.equal(vaultInfo.lamports, rent);
  console.log("PASS seven-day permissionless abort: exact 15 SOL returned only to fixed treasury");

  const treasuryPreClose = await ctx.connection.getBalance(ctx.treasury.publicKey, "confirmed");
  await ctx.program.methods.closeVault().accountsStrict({
    vault: ctx.vault,
    treasury: ctx.treasury.publicKey,
    caller: ctx.attacker.publicKey,
  }).signers([ctx.attacker]).rpc();
  assert.equal(await ctx.connection.getAccountInfo(ctx.vault, "confirmed"), null);
  assert.equal(
    (await ctx.connection.getBalance(ctx.treasury.publicKey, "confirmed")) - treasuryPreClose,
    rent,
  );
  console.log("PASS permissionless terminal close: all vault rent returned to fixed treasury");
}

const ctx = await context();
if (ctx.mode === "fake") {
  await fakeProgramChecks(ctx);
} else if (ctx.mode === "real-setup") {
  await realSetup(ctx);
} else if (ctx.mode === "real-abort") {
  await realAbort(ctx);
} else {
  throw new Error(`Unknown --mode ${ctx.mode}`);
}
