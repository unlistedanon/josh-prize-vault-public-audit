# JOSH Prize Vault v1

Start with [STATUS.md](STATUS.md) to distinguish the current candidate from historical artifacts.

## Public review status

This repository is a public review snapshot of JOSH Prize Vault v1.
It has not been deployed to mainnet.

Production program ID:
`32dLra2QCP8y82zBg8aC94NdYj21B4AYyL8dShqPZHtu`

Original frozen review snapshot:
`d41b3477c29ea610d00675cba9d9229ed997af2c`

The contract has passed host tests, source-policy checks, and the tracked
real-validator suite.

Independent review is invited. This repository is not claiming a formal
third-party audit.

## Optimized production candidate

The original reviewed snapshot remains preserved in this repository's history.
The current update changes only build and dependency configuration; contract
logic, instruction ABI, IDL, program ID, economics, randomness behavior,
ownership rules, treasury rules, claim rules, and timing are unchanged.

- Core source SHA256: `E5D443D0EFA8A5F5D482542400B92707D7855DC5F780FF8347A34A001B4472D0`
- SBF SHA256: `0E3136613F0385CC97733D384E86DA2AB542FDA2560B30766CDAF44045A82FB4`
- SBF size: `317176` bytes
- IDL SHA256: `0F7CCC4D4F0B9B872E9F4CCA7F7488E01A27AF52CBD633E4D6F335B9352ECCB4`
- Host tests: `19/19 PASS`
- Source-policy verification: `PASS`
- Complete tracked real-validator gauntlet: `REAL VALIDATOR FULL SUITE PASSED`

See `OPTIMIZED-PRODUCTION-CANDIDATE.md` for the exact configuration diff,
provenance, hashes, launch sequencing, and explicit non-actions. This remains a
public review snapshot, not a claim of a formal third-party audit.

### Switchboard infrastructure disclosure

The strict literal `"every lamport exits" invariant is unproven` only for the
tiny unavoidable rent held by the external Switchboard lookup table. That LUT
rent is an accepted infrastructure cost, not a material JOSH-controlled SOL
custody blocker. The validator suite proved finite release paths for all
material prize-vault SOL and terminal vault rent.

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
