# JOSH Prize Vault v1 architecture

## Lifecycle

```text
Funding --begin_drawing (commit + 15 SOL atomically)--> RandomnessBound
RandomnessBound --reveal + finalize atomically--------> WinnersFinalized
RandomnessBound --7-day no-reveal timeout-------------> Aborted
WinnersFinalized --claim/recover positions------------> Claiming
WinnersFinalized/Claiming --all positions terminal----> Complete
Funding --immutable unfunded deadline-----------------> Aborted
Complete/Aborted --oracle cleanup when available------> oracle/escrow closed
Complete/Aborted --terminal vault close---------------> vault closed
```

- `Funding` has zero protocol prize liability. Assets may be registered and a
  dedicated randomness PDA may be initialized, but no program instruction can
  transfer prize SOL into the vault.
- `RandomnessBound` begins only when the program-controlled authority commits
  the dedicated randomness account and the fixed treasury transfers exactly
  15 SOL in the same instruction. Registration freezes.
- `WinnersFinalized` stores three immutable winner asset addresses and one
  shared deadline exactly 180 days after finalization.
- `Claiming` means at least one prize is terminal and at least one remains due.
- `Complete` means every prize is claimed or recovered after expiry.
- `Aborted` is terminal. It cannot bind another oracle, draw, or resurrect.

There is no instruction to pre-fund prize SOL, replace randomness, change a
winner, change treasury or collection, redraw, or reopen registration.

## Eligibility snapshot

Registration accepts only unique Metaplex Core `AssetV1` accounts owned by the
official Core program and belonging to the configured collection. At binding,
the registered count must equal the collection's on-chain `current_size`. A
domain-separated registry hash freezes order and membership before the outcome.

The draw may begin at 420 active assets. Otherwise it may begin only at or after
`mint_start_at + 2592000 seconds`, so the approved no-sellout path is exactly 30
days and cannot be shortened by choosing an arbitrary draw timestamp.

## One-shot randomness custody

The randomness account and its authority are deterministic JOSH program PDAs:

```text
randomness = PDA("josh-draw-randomness-v1", vault)
authority  = PDA("josh-draw-authority-v1", vault, fixed treasury)
```

Switchboard initialization requires both PDAs to sign through the JOSH program.
No private key exists for either PDA. The vault stores the exact randomness
account, queue, selected oracle, seed slot, and seed slothash after commit. It
checks the randomness account's owner against the official executable
Switchboard program before parsing.

`begin_drawing` performs the Switchboard commit CPI and exact 15 SOL treasury
transfer in one instruction. If any validation or CPI fails, Solana atomicity
rolls back both. `reveal_and_finalize` performs the Switchboard reveal CPI,
reads that same exact commitment in the reveal slot, derives winners, and stores
them in one instruction. Because only the controller PDA can authorize either
CPI, no operator can reveal a disliked result outside finalization or recommit.

If the exact commitment remains unrevealed through `bound_at + 604800 seconds`,
any caller can invoke `abort_oracle_failure`; its only destination is the fixed
treasury. A matching commitment with a nonzero reveal slot is rejected from the
abort branch. Malformed/mutated oracle data after timeout is treated as terminal
oracle failure, preventing corruption from creating an infinite vault lock.

## Winner selection

Winner indexes use domain-separated SHA-256 and unbiased u64 rejection
sampling. Duplicate indexes are skipped until exactly three distinct registered
assets are selected. Winner asset addresses are stored once and have no update
instruction.

## Custody and accounting

```text
PRIZE_COUNT           = 3
PRIZE_EACH            = 5_000_000_000 lamports
REQUIRED_RESERVE      = 15_000_000_000 lamports
MINT_WINDOW           = 2_592_000 seconds (30 days)
ORACLE_FAILURE_WINDOW = 604_800 seconds (7 days)
CLAIM_WINDOW          = 15_552_000 seconds (180 days)
```

The on-chain surplus invariant is:

```text
withdrawable = vault balance - current rent minimum - active unpaid liability
```

`Funding`, `Complete`, and `Aborted` have zero prize liability.
`RandomnessBound` has exactly 15 SOL liability. After finalization, liability is
5 SOL times the number of positions in neither terminal bitmap.

Claims require `now < claim_deadline`, the exact winning Core asset, continued
membership in the JOSH collection, and the asset's current owner as signer.
Recovery requires `now >= claim_deadline`; it is permissionless and always pays
the fixed treasury. Claimed and recovered bitmaps are disjoint.

## Finite exit table

| SOL-bearing state | Latest protocol eligibility for release | Destination |
| --- | --- | --- |
| Funding rent/forced donation | `draw_eligible_at + 7 days` | Fixed treasury on terminal close |
| RandomnessBound | `bound_at + 7 days` if no reveal | Exact 15 SOL to fixed treasury |
| WinnersFinalized/Claiming | `finalized_at + 180 days` per unclaimed prize | Current owner before deadline; fixed treasury after |
| Complete/Aborted | Immediate; oracle cleanup is attempted first but cannot block vault closure | Remaining vault rent/donations to fixed treasury |

Solana programs do not self-execute, so these are permissionless eligibility
bounds; any transaction payer may trigger them. No founder or treasury signature
is required after the atomic bind/fund instruction.

## External lookup-table blocker

Switchboard randomness initialization creates a separate address lookup table.
The currently deployed mainnet IDL's `randomness_close` deactivates it while
closing the randomness account and reward escrow. The mainnet IDL does not expose
the SDK's newer second-stage LUT-close instruction, so LUT rent recovery after
the cooldown is not yet verifiable. JOSH vault liability and vault-account rent
have finite exits, but the stronger ecosystem-level "every campaign lamport"
invariant remains blocked until Switchboard's deployed lifecycle is confirmed.
The JOSH vault itself may still close in a terminal state if external cleanup
fails, so a malformed oracle account cannot entomb the reserve or vault rent.
