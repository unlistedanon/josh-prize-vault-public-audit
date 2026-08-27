# JOSH Prize Vault v1

## Public review status

This repository is a public review snapshot of JOSH Prize Vault v1.
It has not been deployed to mainnet.

Production program ID:
`32dLra2QCP8y82zBg8aC94NdYj21B4AYyL8dShqPZHtu`

Frozen review snapshot:
`d41b3477c29ea610d00675cba9d9229ed997af2c`

The contract has passed host tests, source-policy checks, and the tracked
real-validator suite.

Independent review is invited. This repository is not claiming a formal
third-party audit.

A smaller binary candidate is currently undergoing final review. Any candidate
intended for deployment will be published with its exact diff and hashes before
deployment.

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

## Local verification

```powershell
npm run verify:source
cargo fmt --all -- --check
cargo test --workspace --all-targets
```

See `docs/ARCHITECTURE.md` and `docs/THREAT-MODEL.md` for the lifecycle,
maximum lock eligibility, enforced invariants, and remaining gates.
