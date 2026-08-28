# JOSH Prize Vault v1 - Optimized Production Candidate

Frozen for review: 2026-08-28

## Provenance

- Base commit: `9aba6c22aa3dcb93c2b19e19b2bc462f4754c28c`
- Frozen production-candidate commit: `87f1df87c6ffafa2189c2329a875ba2b5aafc40d`
- Original public review snapshot: `d41b3477c29ea610d00675cba9d9229ed997af2c`
- Production program ID: `32dLra2QCP8y82zBg8aC94NdYj21B4AYyL8dShqPZHtu`
- Core source: `programs/josh-prize-vault/src/lib.rs`
- Core source SHA256: `E5D443D0EFA8A5F5D482542400B92707D7855DC5F780FF8347A34A001B4472D0`
- SBF artifact name: `josh_prize_vault.so`
- SBF SHA256: `0E3136613F0385CC97733D384E86DA2AB542FDA2560B30766CDAF44045A82FB4`
- SBF size: `317176` bytes
- IDL artifact name: `josh_prize_vault.json`
- IDL SHA256: `0F7CCC4D4F0B9B872E9F4CCA7F7488E01A27AF52CBD633E4D6F335B9352ECCB4`

## Exact optimized configuration changes

No contract logic, instruction ABI, IDL, program ID, economics, randomness behavior, ownership rules, treasury rules, claim rules, or timing changed.

`Cargo.toml`:

- `[profile.release] opt-level = 3` changed to `opt-level = "z"`.

`programs/josh-prize-vault/Cargo.toml`:

- Library crate type changed from `["cdylib", "lib"]` to `["cdylib"]`.
- Default program features changed from `[]` to `["no-idl", "no-log-ix-name"]`.
- `switchboard-on-demand` remains version `0.13.0`, with default features disabled and the explicit features `["cpi", "solana-v2"]`.

## Proof results

- Host tests: `19/19 PASS`
- Source-policy verification: `PASS`
- Complete tracked real-validator gauntlet: `REAL VALIDATOR FULL SUITE PASSED`

## Cost and launch status

- Estimated persistent program deployment rent: `2.20989048 SOL`.
- This candidate is intended for the approximately `1 SOL` upfront launch sequence.
- The prize vault is frozen and fully proven before mint opens, but its program deployment occurs later and is funded from mint proceeds.
- The `15 SOL` prize liability is not founder startup capital; it is funded later from paid mint proceeds according to the fixed vault design.

## Explicit non-actions

This receipt represents no deployment, no mainnet transaction, no SOL movement, no wallet or private-key access, and no website modification.

This is a frozen production candidate published for public review. It is not a claim of a formal third-party audit.
