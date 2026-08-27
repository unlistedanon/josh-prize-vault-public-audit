import fs from "node:fs";
import path from "node:path";
import {
  Connection,
  Keypair,
  PublicKey,
  SystemProgram,
} from "@solana/web3.js";

const ROOT = process.cwd();
const FIXTURE_ROOT = path.join(ROOT, ".local-only", "validator-fixtures");
const COMMON_DIR = path.join(FIXTURE_ROOT, "common");
const SWITCHBOARD_DIR = path.join(FIXTURE_ROOT, "switchboard");
const FAKE_SWITCHBOARD_DIR = path.join(FIXTURE_ROOT, "fake-switchboard");
const JOSH_PROGRAM_DIR = path.join(FIXTURE_ROOT, "josh-program");
const STATE_PATH = path.join(FIXTURE_ROOT, "test-state.json");

const VAULT_PROGRAM = new PublicKey("32dLra2QCP8y82zBg8aC94NdYj21B4AYyL8dShqPZHtu");
const SWITCHBOARD_PROGRAM = new PublicKey("SBondMDrcV3K4kxZR1HNVT7osZxAHVHgYXL5Ze1oMUv");
const CORE_PROGRAM = new PublicKey("CoREENxT6tW1HoK8ypY1SxRMZTcVPm7R94rH4PZNhX7d");
const QUEUE = new PublicKey("A43DyUGA7s8eXPxqEjJY6EBu1KKbNgfxF8h17VAHn13w");
const ORACLE = new PublicKey("8ev3ovH86XmD45JU6YhPy6B3ZVZonixLMVGEcw1B6gwC");
const MAINNET_RPC = "https://api.mainnet-beta.solana.com";
const ASSET_COUNT = 420;
const UPGRADEABLE_LOADER = new PublicKey("BPFLoaderUpgradeab1e11111111111111111111111");

function resetDirectory(directory) {
  fs.rmSync(directory, { recursive: true, force: true });
  fs.mkdirSync(directory, { recursive: true });
}

function u32(value) {
  const data = Buffer.alloc(4);
  data.writeUInt32LE(value);
  return data;
}

function borshString(value) {
  const bytes = Buffer.from(value, "utf8");
  return Buffer.concat([u32(bytes.length), bytes]);
}

function collectionData(authority) {
  return Buffer.concat([
    Buffer.from([5]), // mpl-core Key::CollectionV1
    authority.toBuffer(),
    borshString("JOSH validator collection"),
    borshString("local-validator://josh/collection"),
    u32(ASSET_COUNT),
    u32(ASSET_COUNT),
  ]);
}

function assetData(owner, collection, index) {
  return Buffer.concat([
    Buffer.from([1]), // mpl-core Key::AssetV1
    owner.toBuffer(),
    Buffer.from([2]), // UpdateAuthority::Collection
    collection.toBuffer(),
    borshString(`JOSH #${index + 1}`),
    borshString(`local-validator://josh/${index + 1}`),
    Buffer.from([0]), // Option<u64>::None
  ]);
}

function fixture(pubkey, account) {
  return {
    pubkey: pubkey.toBase58(),
    account: {
      lamports: account.lamports,
      data: [Buffer.from(account.data).toString("base64"), "base64"],
      owner: account.owner.toBase58(),
      executable: Boolean(account.executable),
      rentEpoch: 0,
      space: account.data.length,
    },
  };
}

function writeFixture(directory, label, value) {
  fs.writeFileSync(
    path.join(directory, `${label}.json`),
    `${JSON.stringify(value, null, 2)}\n`,
    { encoding: "utf8", mode: 0o600 },
  );
}

async function main() {
  resetDirectory(COMMON_DIR);
  resetDirectory(SWITCHBOARD_DIR);
  resetDirectory(FAKE_SWITCHBOARD_DIR);
  resetDirectory(JOSH_PROGRAM_DIR);

  const collectionAuthority = Keypair.generate();
  const treasury = Keypair.generate();
  const attacker = Keypair.generate();
  const priorOwner = Keypair.generate();
  const currentOwner = Keypair.generate();
  const collection = Keypair.generate().publicKey;
  const fakeCollection = Keypair.generate().publicKey;
  const assetKeys = Array.from({ length: ASSET_COUNT }, () => Keypair.generate().publicKey);

  const fundedTestAccounts = [
    ["collection-authority", collectionAuthority.publicKey, 20_000_000_000],
    ["treasury", treasury.publicKey, 14_999_999_999],
    ["attacker", attacker.publicKey, 5_000_000_000],
    ["prior-owner", priorOwner.publicKey, 1_000_000_000],
    ["current-owner", currentOwner.publicKey, 1_000_000_000],
  ];
  for (const [label, publicKey, lamports] of fundedTestAccounts) {
    writeFixture(COMMON_DIR, label, fixture(publicKey, {
      lamports,
      data: Buffer.alloc(0),
      owner: SystemProgram.programId,
      executable: false,
    }));
  }

  writeFixture(COMMON_DIR, "collection", fixture(collection, {
    lamports: 2_000_000,
    data: collectionData(collectionAuthority.publicKey),
    owner: CORE_PROGRAM,
    executable: false,
  }));

  for (let index = 0; index < assetKeys.length; index += 1) {
    writeFixture(COMMON_DIR, `asset-${String(index).padStart(3, "0")}`, fixture(assetKeys[index], {
      lamports: 2_000_000,
      data: assetData(currentOwner.publicKey, collection, index),
      owner: CORE_PROGRAM,
      executable: false,
    }));
  }

  writeFixture(COMMON_DIR, "fake-collection", fixture(fakeCollection, {
    lamports: 2_000_000,
    data: collectionData(collectionAuthority.publicKey),
    owner: SystemProgram.programId,
    executable: false,
  }));

  const [programState] = PublicKey.findProgramAddressSync(
    [Buffer.from("STATE")],
    SWITCHBOARD_PROGRAM,
  );
  const [stats] = PublicKey.findProgramAddressSync(
    [Buffer.from("OracleRandomnessStats"), ORACLE.toBuffer()],
    SWITCHBOARD_PROGRAM,
  );

  const connection = new Connection(MAINNET_RPC, "confirmed");
  const remoteKeys = [QUEUE, ORACLE, programState, stats];
  const remoteAccounts = await connection.getMultipleAccountsInfo(remoteKeys, "confirmed");
  for (let index = 0; index < remoteKeys.length; index += 1) {
    const account = remoteAccounts[index];
    if (!account) {
      throw new Error(`Missing mainnet Switchboard fixture ${remoteKeys[index].toBase58()}`);
    }
    writeFixture(SWITCHBOARD_DIR, `switchboard-${index}`, fixture(remoteKeys[index], account));
  }

  writeFixture(FAKE_SWITCHBOARD_DIR, "non-executable-switchboard", fixture(SWITCHBOARD_PROGRAM, {
    lamports: 2_000_000,
    data: Buffer.alloc(0),
    owner: SystemProgram.programId,
    executable: false,
  }));

  const [joshProgramData] = PublicKey.findProgramAddressSync(
    [VAULT_PROGRAM.toBuffer()],
    UPGRADEABLE_LOADER,
  );
  const joshElf = fs.readFileSync(path.join(ROOT, "target", "deploy", "josh_prize_vault.so"));
  const immutableProgramData = Buffer.concat([
    u32(3), // UpgradeableLoaderState::ProgramData
    Buffer.alloc(8), // deployment slot
    Buffer.from([0]), // Option<Pubkey>::None: genuinely immutable
    Buffer.alloc(32), // fixed loader metadata padding through byte 45
    joshElf,
  ]);
  writeFixture(JOSH_PROGRAM_DIR, "josh-program", fixture(VAULT_PROGRAM, {
    lamports: 2_000_000,
    data: Buffer.concat([u32(2), joshProgramData.toBuffer()]),
    owner: UPGRADEABLE_LOADER,
    executable: true,
  }));
  writeFixture(JOSH_PROGRAM_DIR, "josh-program-data", fixture(joshProgramData, {
    lamports: 10_000_000_000,
    data: immutableProgramData,
    owner: UPGRADEABLE_LOADER,
    executable: false,
  }));

  const [vault] = PublicKey.findProgramAddressSync(
    [Buffer.from("josh-prize-vault-v1"), collection.toBuffer()],
    VAULT_PROGRAM,
  );
  const [randomness] = PublicKey.findProgramAddressSync(
    [Buffer.from("josh-draw-randomness-v1"), vault.toBuffer()],
    VAULT_PROGRAM,
  );

  const state = {
    generatedAt: new Date().toISOString(),
    mainnetRpcReadOnly: MAINNET_RPC,
    vaultProgram: VAULT_PROGRAM.toBase58(),
    switchboardProgram: SWITCHBOARD_PROGRAM.toBase58(),
    coreProgram: CORE_PROGRAM.toBase58(),
    queue: QUEUE.toBase58(),
    oracle: ORACLE.toBase58(),
    programState: programState.toBase58(),
    stats: stats.toBase58(),
    collection: collection.toBase58(),
    fakeCollection: fakeCollection.toBase58(),
    vault: vault.toBase58(),
    randomness: randomness.toBase58(),
    joshProgramData: joshProgramData.toBase58(),
    assets: assetKeys.map((key) => key.toBase58()),
    keypairs: {
      collectionAuthority: Array.from(collectionAuthority.secretKey),
      treasury: Array.from(treasury.secretKey),
      attacker: Array.from(attacker.secretKey),
      priorOwner: Array.from(priorOwner.secretKey),
      currentOwner: Array.from(currentOwner.secretKey),
    },
  };
  fs.writeFileSync(STATE_PATH, `${JSON.stringify(state, null, 2)}\n`, {
    encoding: "utf8",
    mode: 0o600,
  });

  console.log(JSON.stringify({
    fixtureRoot: FIXTURE_ROOT,
    statePath: STATE_PATH,
    collection: state.collection,
    assets: state.assets.length,
    queue: state.queue,
    oracle: state.oracle,
  }));
}

await main();
