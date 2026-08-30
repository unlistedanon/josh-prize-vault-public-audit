# JOSH Prize Vault v1 threat model

## Enforced by this prototype

- No prize SOL can enter through a protocol instruction before randomness is
  bound. The only reserve transfer is coupled to the one-shot commit.
- The exact randomness account is a dedicated PDA and must be owned by the real,
  executable Switchboard program before its data is parsed.
- The stored commitment binds randomness account, controller authority, queue,
  selected oracle, seed slot, and seed slothash.
- The controller authority is a JOSH PDA bound to the vault and fixed treasury;
  no operator private key can recommit or reveal.
- Reveal and winner finalization are atomic. A disliked revealed outcome cannot
  be diverted into the timeout-abort branch.
- Timeout abort is terminal, becomes available after seven days, returns exactly
  the reserve to the fixed treasury, and cannot draw afterward.
- Without sellout, binding cannot begin until exactly 30 days after the stored
  immutable mint-start timestamp.
- A fabricated winner list cannot be supplied to the program. Three winner asset
  addresses are derived from the frozen registry and stored once.
- A claim cannot be redirected to a wallet that is not the winning Core asset's
  current owner, and the asset must still belong to the configured collection.
- A prize cannot be claimed or recovered twice. Claimed liability never becomes
  treasury-withdrawable.
- Unclaimed recovery cannot occur before the shared 180-day deadline.
- Surplus withdrawal cannot consume current rent or an active prize liability,
  including a one-lamport-over request.
- Finalization, timeout abort, expiry recovery, surplus sweep, oracle cleanup,
  and terminal vault closure are permissionless with hard-pinned destinations.
- Failed external oracle cleanup cannot block terminal closure of the JOSH vault
  or recovery of its remaining rent and forced donations.
- Initialization requires the JOSH prize program's upgrade authority to have
  already been revoked.

## Failure-path analysis

| Failure | On-chain outcome |
| --- | --- |
| Draw never becomes eligible/bound | Terminal unfunded abort after immutable deadline; no prize reserve exists |
| Oracle does not reveal | Terminal `Aborted` after seven days; 15 SOL returns to treasury |
| Exact commitment revealed | Must finalize in that same instruction; abort becomes unreachable |
| Oracle account unexpectedly mutates/corrupts | After seven days, treated as terminal oracle failure rather than infinite lock |
| One or more winners never claim | Each unclaimed 5 SOL becomes recoverable after 180 days |
| All winners claim | Liability becomes zero and campaign becomes `Complete` |
| Authority/founder wallet disappears | Permissionless transitions remain callable; destinations cannot change |
| Treasury key is lost | Protocol can still send to the fixed address, but humans may be unable to spend it; this is key custody, not vault lockup |

## Remaining mainnet gates

- This candidate has not been deployed to mainnet, and its review receipt
  represents no SOL movement, wallet access, or funded campaign.
- The candidate has passed 19 host tests, source-policy verification, and the
  tracked real-validator suite, including init, commit, reveal/finalize, timeout
  abort, claims/recovery, surplus handling, and terminal vault closure. Those
  results are evidence for the frozen candidate and tracked fixtures; they do not
  replace fresh deployment-time verification against the exact mainnet programs,
  accounts, client versions, and toolchain.
- The strict literal `every lamport exits` invariant remains unproven only for
  unavoidable rent held by the external Switchboard lookup table. The tracked
  validator suite proved finite release paths for material JOSH-controlled prize
  SOL and terminal vault rent. External LUT rent is therefore an accepted
  infrastructure cost, not by itself a material JOSH custody blocker.
- The exact mainnet Switchboard program, queue, IDL, client, account layouts, and
  external LUT assumptions must be pinned and independently rechecked at
  deployment time.
- The production program ID is
  `32dLra2QCP8y82zBg8aC94NdYj21B4AYyL8dShqPZHtu`; before initialization, verify
  the deployed program and artifact identity and confirm the upgrade authority
  has been revoked as required by the contract.
- Official giveaway and legal rules must match the frozen on-chain timing,
  one-entry-per-asset eligibility, current-owner claim policy, no-redraw rule,
  and 180-day recovery terms.
- Public review is not a formal third-party smart-contract security audit.

The mainnet release rule is deliberately simple: if any SOL-bearing campaign
account still has an infinite or unverified exit time, do not deploy or fund it.
