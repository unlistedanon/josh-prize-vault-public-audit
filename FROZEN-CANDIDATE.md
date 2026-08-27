# JOSH Prize Vault v1 - Frozen Candidate

Frozen: 2026-08-27

## Candidate artifacts

Source SHA256:
7303724EE2C8729C2E19364BD04F76ECFAC5098422BD2F0614D99688EC8B971E

SBF SHA256:
09B301C7CA265443CD735B480073C5137FE2850D8F247C1E07437EABC7F19951

SBF size:
473080 bytes

IDL SHA256:
2ADAEFFE0BF7D824731C90EF65C0076AD71C5BC40449C7283C5732947600ABAE

Switchboard validator/mainnet binary SHA256:
2705AF9E532904B6F15139E08FB3AFBA4D3D8D183D3F9C98BD2C8D1E1C88D163

## Toolchain

Anchor: 0.31.1
Build tool: cargo-build-sbf 4.1.0
Agave build bundle: 4.2.1
Validator runtime: Agave 2.1.0
Switchboard on-demand JS: 3.10.6
Switchboard on-demand Rust: 0.13.0

## Proof results

cargo test --lib:
19 passed, 0 failed

npm run verify:source:
PASS
SOURCE_POLICY_OK: localnet-only; atomic commit+15 SOL; 7-day abort; 180-day claims; no redraw/admin replacement

npm run test:validator:
PASS
REAL VALIDATOR FULL SUITE PASSED

Validated behaviors include:

- Reject System-owned fake collection
- Require immutable JOSH program and real Metaplex Core collection
- Reject wrong executable program and non-executable Switchboard impersonation
- Register exactly 420 unique Core assets
- Reject duplicate registry asset
- Reject atomic bind/fund when treasury is one lamport short
- Prove failed bind/fund rolls back commitment and reserve atomically
- Bind exact Switchboard commitment with exact 15 SOL liability
- Reject second commitment/rebind
- Reject oracle abort before seven-day deadline
- Reject surplus withdrawal one lamport above legal amount
- Preserve exact reserve plus rent after surplus withdrawal
- Obtain reveal for exact local Switchboard commitment
- Permissionless reveal/finalize by unrelated payer
- Finalize three distinct immutable winners
- Set claim deadline exactly 180 days after finalization
- Reject prior/non-owner winner claim
- Pay each of three valid claims exactly 5 SOL
- Reject duplicate prize claim
- Reach Complete with zero prize liabilities
- Reject terminal rent redirection to wrong treasury
- Permissionlessly close completed vault only to fixed treasury
- Preserve exact 604800-second oracle failure window
- After timeout, permissionlessly return exact 15 SOL only to fixed treasury
- Permissionlessly close aborted vault rent only to fixed treasury

## Switchboard reveal repair

Pre-reveal commitment identity remains strict:
authority + queue + oracle + seed_slot + seed_slothash

Post-reveal immutable identity is:
authority + queue + seed_slot + seed_slothash

The commit-time oracle is intentionally excluded only from the post-reveal identity because the current Switchboard implementation legitimately changes the oracle field during reveal.

The same revealed-identity rule protects the abort path so legitimately revealed randomness cannot be treated as unrevealed after that oracle transition.

## Core invariant

No material JOSH-controlled SOL may remain permanently locked.

Both terminal universes were validator-proven:

1. Successful reveal -> three 5 SOL claims -> Complete -> fixed-treasury close.
2. No reveal for seven days -> exact 15 SOL abort recovery -> fixed-treasury close.

## Deployment status

This manifest freezes a tested candidate.

No mainnet deployment, production wallet mutation, website arming, or production publication is represented by this freeze.