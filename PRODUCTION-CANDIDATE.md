# JOSH Prize Vault v1 - Production Candidate

Frozen: 2026-08-27

## Base proven candidate

Base commit:
9963d5962842b16bb62b7eb1ce5ebd26e02a74af

The base candidate remains preserved separately.

## Production program identity

Program ID:
32dLra2QCP8y82zBg8aC94NdYj21B4AYyL8dShqPZHtu

The production program keypair is stored outside this repository and is not tracked here.

## Production candidate artifacts

Source SHA256:
E5D443D0EFA8A5F5D482542400B92707D7855DC5F780FF8347A34A001B4472D0

SBF SHA256:
0BA970123CA620CA13399E3CA76ADAE3C1AA0858193073A96D12F53CCDF4BE7F

SBF size:
473080 bytes

IDL SHA256:
0F7CCC4D4F0B9B872E9F4CCA7F7488E01A27AF52CBD633E4D6F335B9352ECCB4

## Toolchain

Anchor: 0.31.1
cargo-build-sbf: 4.1.0
platform-tools: 1.54
Validator runtime: Agave 2.1.0

## Proof results

Host tests:
19 passed, 0 failed

Source policy:
PASS

REAL VALIDATOR FULL SUITE:
PASS

Validated behavior includes:

- immutable JOSH program enforcement
- real Metaplex Core collection enforcement
- exact executable Switchboard validation
- 420 unique asset registry
- duplicate asset rejection
- one-lamport-short atomic funding rejection and rollback
- exact 15 SOL prize liability
- second commitment/rebind rejection
- pre-seven-day abort rejection
- withdrawal reserve protection
- real Switchboard reveal
- permissionless reveal and finalization
- three distinct immutable winners
- exact 180-day claim deadline
- prior/non-owner claim rejection
- three exact 5 SOL current-owner claims
- duplicate claim rejection
- Complete terminal state
- wrong-treasury close rejection
- fixed-treasury terminal close
- seven-day no-reveal timeout proof
- exact 15 SOL abort recovery to fixed treasury
- terminal rent recovery

## Production-ID conversion scope

The proven vault logic was unchanged.

Only the program identity was changed from the Anchor placeholder to the deliberate production ID in:

- Anchor.toml
- programs/josh-prize-vault/src/lib.rs
- scripts/prepare-validator-fixtures.mjs
- scripts/run-validator-tests.ps1
- scripts/verify-source.mjs

The source verifier wording was also updated from placeholder identity to deliberate production identity.

## Core invariant

No material JOSH-controlled SOL may remain permanently locked.

Both terminal universes passed the real-validator suite:

1. Reveal -> winners -> claims -> Complete -> fixed-treasury close.
2. No reveal for seven days -> exact 15 SOL recovery -> fixed-treasury close.

## Deployment status

This is a tested production-identity candidate.

No mainnet deployment has occurred.
No SOL has moved.
No production payer or treasury wallet has been used.
No website has been armed.
No production publication has occurred.