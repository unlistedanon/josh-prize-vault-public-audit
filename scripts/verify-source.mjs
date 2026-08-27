import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { resolve } from "node:path";

const root = resolve(import.meta.dirname, "..");
const source = readFileSync(resolve(root, "programs/josh-prize-vault/src/lib.rs"), "utf8");
const anchor = readFileSync(resolve(root, "Anchor.toml"), "utf8");
const readme = readFileSync(resolve(root, "README.md"), "utf8");

for (const required of [
  "pub const PRIZE_COUNT: usize = 3;",
  "pub const PRIZE_EACH_LAMPORTS: u64 = 5_000_000_000;",
  "pub const REQUIRED_RESERVE_LAMPORTS: u64 = 15_000_000_000;",
  "pub const MINT_WINDOW_SECONDS: i64 = 30 * 24 * 60 * 60;",
  "pub const ORACLE_FAILURE_WINDOW_SECONDS: i64 = 7 * 24 * 60 * 60;",
  "pub const CLAIM_WINDOW_SECONDS: i64 = 180 * 24 * 60 * 60;",
  "pub fn initialize_randomness",
  "pub fn begin_drawing",
  "RandomnessCommit::invoke",
  "pub fn reveal_and_finalize",
  "invoke_randomness_reveal",
  "pub fn abort_oracle_failure",
  "RevealedRandomnessCannotAbort",
  "pub fn claim_prize",
  "pub fn recover_expired",
  "pub fn withdraw_surplus",
  "pub fn close_randomness",
  "pub fn close_vault",
  "upgrade_authority_address.is_none()",
  "expected_switchboard_program_id()",
  "program.executable",
]) {
  assert(source.includes(required), `Missing source invariant: ${required}`);
}

const beginBody = source.slice(
  source.indexOf("pub fn begin_drawing"),
  source.indexOf("pub fn reveal_and_finalize"),
);
assert(beginBody.includes("RandomnessCommit::invoke"), "begin_drawing must commit randomness");
assert(
  beginBody.includes("REQUIRED_RESERVE_LAMPORTS"),
  "begin_drawing must fund exactly the reserve",
);
assert(
  beginBody.includes("vault.status = VaultStatus::RandomnessBound"),
  "begin_drawing must enter RandomnessBound only after commit and funding",
);

for (const forbidden of [
  "pub fn fund_vault",
  "pub fn redraw",
  "pub fn replace_winner",
  "pub fn bind_second_randomness",
  "pub fn set_treasury",
  "pub fn set_collection",
  'cluster = "mainnet"',
  'cluster = "mainnet-beta"',
]) {
  assert(
    !source.includes(forbidden) && !anchor.includes(forbidden),
    `Forbidden launch surface found: ${forbidden}`,
  );
}

assert(anchor.includes('cluster = "localnet"'), "Anchor provider must remain localnet-only.");
assert(
  anchor.includes("32dLra2QCP8y82zBg8aC94NdYj21B4AYyL8dShqPZHtu"),
  "Expected deliberate production program ID.",
);
assert(
  readme.includes("\"every lamport exits\" invariant is unproven"),
  "README must disclose the Switchboard LUT-rent blocker.",
);

console.log(
  "SOURCE_POLICY_OK: localnet-only; atomic commit+15 SOL; 7-day abort; 180-day claims; no redraw/admin replacement",
);
