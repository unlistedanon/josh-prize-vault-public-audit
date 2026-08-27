# JOSH Prize Vault v1

An isolated, local-only Anchor prototype for the JOSH 15 SOL giveaway. It does
not modify or deploy the frozen JOSH website, Candy Machine, collection assets,
production wallets, RPC configuration, or Netlify state.

## Frozen v1 policy

- Three distinct winning Metaplex Core asset addresses.
- Exactly 5 SOL per prize; exactly 15 SOL total prize liability.
- The no-sellout draw path opens exactly 30 days after the immutable mint start.
- One dedicated Switchboard randomness account and one program-controlled PDA
  authority. There is no operator key that can recommit or reveal it directly.
- Randomness commit and the 15 SOL treasury transfer happen in the same Anchor
  instruction. There is no public `fund_vault` instruction.
- Reveal and immutable winner finalization happen in the same instruction.
- If the exact commitment does not reveal, a permissionless terminal abort
  returns the reserve to the fixed treasury after exactly seven days.
- A revealed exact commitment can never take the abort branch. There is no
  redraw, second randomness account, winner replacement, or resurrection.
- Claim rights follow the current owner recorded in the winning Core asset.
- One immutable deadline exactly 180 days after winner finalization. Each
  position is then either claimed or recovered once to the fixed treasury.
- Surplus withdrawals preserve current rent plus every unresolved liability.
- Terminal vault closure sends remaining vault rent and forced donations to the
  fixed treasury.

## Current verdict

This is a compiling, host-tested prototype, not a mainnet candidate. The Anchor
program ID is the public placeholder and `Anchor.toml` is localnet-only.

There is also a known external liveness gate: current Switchboard randomness
initialization creates an address lookup table. The deployed mainnet IDL exposes
`randomness_close`, which deactivates that table, but does not currently expose
the SDK's newer post-cooldown `randomness_close_lut` instruction. Until the LUT
rent can be recovered on the exact deployed Switchboard version, the strict
"every lamport exits" invariant is unproven and this program stays off mainnet.

Host unit tests prove state/accounting helpers and source-policy checks prove the
intended instruction surface. They do not replace validator-backed CPI tests or
an independent security review.

## Local verification

```powershell
npm run verify:source
cargo fmt --all -- --check
cargo test --workspace --all-targets
```

See `docs/ARCHITECTURE.md` and `docs/THREAT-MODEL.md` for the lifecycle,
maximum lock eligibility, enforced invariants, and remaining gates.
