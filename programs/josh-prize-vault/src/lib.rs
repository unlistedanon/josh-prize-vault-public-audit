#![allow(unexpected_cfgs)]

use anchor_lang::prelude::*;
use anchor_lang::solana_program::{
    hash::hashv,
    instruction::{AccountMeta, Instruction},
    program::invoke_signed,
    sysvar::slot_hashes,
};
use anchor_lang::system_program::{self, Transfer};
use mpl_core::{
    accounts::{BaseAssetV1, BaseCollectionV1},
    types::{Key as CoreKey, UpdateAuthority},
};
use switchboard_on_demand::{accounts::RandomnessAccountData, instructions::RandomnessCommit};

declare_id!("32dLra2QCP8y82zBg8aC94NdYj21B4AYyL8dShqPZHtu");

pub const VAULT_VERSION: u8 = 1;
pub const PRIZE_COUNT: usize = 3;
pub const MAX_REGISTERED_ASSETS: usize = 420;
pub const PRIZE_EACH_LAMPORTS: u64 = 5_000_000_000;
pub const REQUIRED_RESERVE_LAMPORTS: u64 = 15_000_000_000;
pub const MINT_WINDOW_SECONDS: i64 = 30 * 24 * 60 * 60;
pub const ORACLE_FAILURE_WINDOW_SECONDS: i64 = 7 * 24 * 60 * 60;
pub const UNFUNDED_ABORT_GRACE_SECONDS: i64 = 7 * 24 * 60 * 60;
pub const CLAIM_WINDOW_SECONDS: i64 = 180 * 24 * 60 * 60;
pub const ALL_PRIZES_BITMAP: u8 = (1 << PRIZE_COUNT) - 1;

const VAULT_SEED: &[u8] = b"josh-prize-vault-v1";
const RANDOMNESS_SEED: &[u8] = b"josh-draw-randomness-v1";
const RANDOMNESS_AUTHORITY_SEED: &[u8] = b"josh-draw-authority-v1";
const SWITCHBOARD_STATE_SEED: &[u8] = b"STATE";
const SWITCHBOARD_LUT_SIGNER_SEED: &[u8] = b"LutSigner";
const SWITCHBOARD_RANDOMNESS_STATS_SEED: &[u8] = b"OracleRandomnessStats";
const REGISTRY_HASH_DOMAIN: &[u8] = b"JOSH_PRIZE_VAULT_REGISTRY_V1";
const DRAW_HASH_DOMAIN: &[u8] = b"JOSH_PRIZE_VAULT_DRAW_V1";

const RANDOMNESS_INIT_DISCRIMINATOR: [u8; 8] = [9, 9, 204, 33, 50, 116, 113, 15];
const RANDOMNESS_REVEAL_DISCRIMINATOR: [u8; 8] = [197, 181, 187, 10, 30, 58, 20, 73];
const RANDOMNESS_CLOSE_DISCRIMINATOR: [u8; 8] = [146, 101, 14, 74, 225, 246, 0, 156];

#[program]
pub mod josh_prize_vault {
    use super::*;

    pub fn initialize(
        ctx: Context<Initialize>,
        treasury: Pubkey,
        switchboard_queue: Pubkey,
        mint_start_at: i64,
    ) -> Result<()> {
        require_keys_neq!(treasury, Pubkey::default(), VaultError::InvalidTreasury);
        require_keys_neq!(
            switchboard_queue,
            Pubkey::default(),
            VaultError::InvalidSwitchboardQueue
        );
        let now = Clock::get()?.unix_timestamp;
        require!(mint_start_at > 0, VaultError::InvalidMintStartTimestamp);
        let draw_eligible_at = mint_start_at
            .checked_add(MINT_WINDOW_SECONDS)
            .ok_or(VaultError::ArithmeticOverflow)?;
        require!(draw_eligible_at >= now, VaultError::InvalidDrawTimestamp);

        let collection = parse_core_collection(&ctx.accounts.collection.to_account_info())?;
        require!(
            collection.key == CoreKey::CollectionV1,
            VaultError::InvalidCollection
        );
        require_keys_eq!(
            collection.update_authority,
            ctx.accounts.collection_authority.key(),
            VaultError::Unauthorized
        );

        let vault = &mut ctx.accounts.vault;
        vault.version = VAULT_VERSION;
        vault.bump = ctx.bumps.vault;
        vault.status = VaultStatus::Funding;
        vault.authority = ctx.accounts.collection_authority.key();
        vault.treasury = treasury;
        vault.collection = ctx.accounts.collection.key();
        vault.switchboard_queue = switchboard_queue;
        vault.randomness_account = Pubkey::default();
        vault.randomness_authority = Pubkey::default();
        vault.randomness_oracle = Pubkey::default();
        vault.randomness_seed_slothash = [0; 32];
        vault.randomness_seed_slot = 0;
        vault.randomness_lut_slot = 0;
        vault.registry_hash = initial_registry_hash();
        vault.winners = [Pubkey::default(); PRIZE_COUNT];
        vault.claimed_bitmap = 0;
        vault.recovered_bitmap = 0;
        vault.mint_start_at = mint_start_at;
        vault.draw_eligible_at = draw_eligible_at;
        vault.unfunded_abort_at = draw_eligible_at
            .checked_add(UNFUNDED_ABORT_GRACE_SECONDS)
            .ok_or(VaultError::ArithmeticOverflow)?;
        vault.randomness_bound_at = 0;
        vault.oracle_timeout_at = 0;
        vault.winners_finalized_at = 0;
        vault.claim_deadline = 0;
        vault.randomness_account_bump = 0;
        vault.randomness_authority_bump = 0;
        vault.oracle_initialized = false;
        vault.oracle_closed = false;
        vault.registered_assets = Vec::new();
        Ok(())
    }

    /// Initializes one dedicated Switchboard randomness PDA. This instruction never
    /// transfers prize SOL into the vault.
    pub fn initialize_randomness(
        ctx: Context<InitializeRandomness>,
        recent_slot: u64,
    ) -> Result<()> {
        validate_switchboard_program(&ctx.accounts.switchboard_program.to_account_info())?;

        let vault_key = ctx.accounts.vault.key();
        let treasury = ctx.accounts.vault.treasury;
        {
            let vault = &ctx.accounts.vault;
            vault.require_status(VaultStatus::Funding)?;
            require!(
                !vault.oracle_initialized,
                VaultError::RandomnessAlreadyInitialized
            );
            require_keys_eq!(
                ctx.accounts.queue.key(),
                vault.switchboard_queue,
                VaultError::InvalidSwitchboardQueue
            );
        }

        validate_randomness_init_support_accounts(ctx.accounts, recent_slot)?;

        let randomness_bump = [ctx.bumps.randomness_account];
        let randomness_signer: &[&[u8]] = &[RANDOMNESS_SEED, vault_key.as_ref(), &randomness_bump];
        let authority_bump = [ctx.bumps.randomness_authority];
        let authority_signer: &[&[u8]] = &[
            RANDOMNESS_AUTHORITY_SEED,
            vault_key.as_ref(),
            treasury.as_ref(),
            &authority_bump,
        ];
        invoke_randomness_init(
            ctx.accounts,
            recent_slot,
            randomness_signer,
            authority_signer,
        )?;

        let randomness_info = ctx.accounts.randomness_account.to_account_info();
        let initialized = parse_switchboard_randomness(&randomness_info)?;
        require_keys_eq!(
            sb_pubkey(initialized.authority),
            ctx.accounts.randomness_authority.key(),
            VaultError::WrongRandomnessAuthority
        );
        require_keys_eq!(
            sb_pubkey(initialized.queue),
            ctx.accounts.vault.switchboard_queue,
            VaultError::InvalidSwitchboardQueue
        );
        drop(initialized);

        let vault = &mut ctx.accounts.vault;
        vault.randomness_account = randomness_info.key();
        vault.randomness_authority = ctx.accounts.randomness_authority.key();
        vault.randomness_lut_slot = recent_slot;
        vault.randomness_account_bump = ctx.bumps.randomness_account;
        vault.randomness_authority_bump = ctx.bumps.randomness_authority;
        vault.oracle_initialized = true;
        Ok(())
    }

    pub fn register_asset(ctx: Context<RegisterAsset>) -> Result<()> {
        let asset_key = ctx.accounts.asset.key();
        let asset = parse_core_asset(&ctx.accounts.asset.to_account_info())?;
        require!(asset.key == CoreKey::AssetV1, VaultError::InvalidAsset);

        let vault = &mut ctx.accounts.vault;
        vault.require_status(VaultStatus::Funding)?;
        require!(
            vault.registered_assets.len() < MAX_REGISTERED_ASSETS,
            VaultError::RegistryFull
        );
        require!(
            asset.update_authority == UpdateAuthority::Collection(vault.collection),
            VaultError::WrongCollection
        );
        require!(
            !vault.registered_assets.contains(&asset_key),
            VaultError::DuplicateAsset
        );
        vault.registry_hash = extend_registry_hash(&vault.registry_hash, &asset_key);
        vault.registered_assets.push(asset_key);
        Ok(())
    }

    /// Commits the dedicated one-shot randomness account and transfers exactly
    /// 15 SOL from the immutable treasury to the vault in the same instruction.
    /// Solana transaction atomicity rolls both operations back if either fails.
    pub fn begin_drawing(ctx: Context<BeginDrawing>) -> Result<()> {
        let clock = Clock::get()?;
        validate_switchboard_program(&ctx.accounts.switchboard_program.to_account_info())?;
        require_keys_eq!(
            ctx.accounts.recent_slothashes.key(),
            slot_hashes::ID,
            VaultError::InvalidSlotHashes
        );

        let collection = parse_core_collection(&ctx.accounts.collection.to_account_info())?;
        require!(
            collection.key == CoreKey::CollectionV1,
            VaultError::InvalidCollection
        );

        let vault_key = ctx.accounts.vault.key();
        let treasury_key = ctx.accounts.vault.treasury;
        let authority_bump_value = ctx.accounts.vault.randomness_authority_bump;
        {
            let vault = &ctx.accounts.vault;
            vault.require_status(VaultStatus::Funding)?;
            require!(
                vault.oracle_initialized,
                VaultError::RandomnessNotInitialized
            );
            require_keys_eq!(
                ctx.accounts.treasury.key(),
                vault.treasury,
                VaultError::Unauthorized
            );
            require_keys_eq!(
                ctx.accounts.collection.key(),
                vault.collection,
                VaultError::WrongCollection
            );
            require_keys_eq!(
                ctx.accounts.randomness_account.key(),
                vault.randomness_account,
                VaultError::InvalidRandomnessAccount
            );
            require_keys_eq!(
                ctx.accounts.randomness_authority.key(),
                vault.randomness_authority,
                VaultError::WrongRandomnessAuthority
            );
            require_keys_eq!(
                ctx.accounts.queue.key(),
                vault.switchboard_queue,
                VaultError::InvalidSwitchboardQueue
            );
            require!(
                vault.registered_assets.len() >= PRIZE_COUNT,
                VaultError::NotEnoughEligibleAssets
            );
            require!(
                collection.current_size as usize == vault.registered_assets.len(),
                VaultError::IncompleteRegistry
            );
            require!(
                collection.current_size as usize <= MAX_REGISTERED_ASSETS,
                VaultError::RegistryFull
            );
            require!(
                draw_is_eligible(
                    collection.current_size as usize,
                    clock.unix_timestamp,
                    vault.draw_eligible_at,
                ),
                VaultError::DrawNotEligible
            );
        }

        let randomness_info = ctx.accounts.randomness_account.to_account_info();
        let before = parse_switchboard_randomness(&randomness_info)?;
        require_keys_eq!(
            sb_pubkey(before.authority),
            ctx.accounts.randomness_authority.key(),
            VaultError::WrongRandomnessAuthority
        );
        require_keys_eq!(
            sb_pubkey(before.queue),
            ctx.accounts.queue.key(),
            VaultError::InvalidSwitchboardQueue
        );
        require!(
            before.seed_slot == 0 && before.reveal_slot == 0 && before.seed_slothash == [0; 32],
            VaultError::RandomnessAlreadyCommitted
        );
        drop(before);

        let authority_bump = [authority_bump_value];
        let authority_signer: &[&[u8]] = &[
            RANDOMNESS_AUTHORITY_SEED,
            vault_key.as_ref(),
            treasury_key.as_ref(),
            &authority_bump,
        ];
        RandomnessCommit::invoke(
            ctx.accounts.switchboard_program.to_account_info(),
            randomness_info.clone(),
            ctx.accounts.queue.to_account_info(),
            ctx.accounts.oracle.to_account_info(),
            ctx.accounts.randomness_authority.to_account_info(),
            ctx.accounts.recent_slothashes.to_account_info(),
            &[authority_signer],
        )?;

        let committed = parse_switchboard_randomness(&randomness_info)?;
        let seed_slot = committed.seed_slot;
        let seed_slothash = committed.seed_slothash;
        let committed_oracle = sb_pubkey(committed.oracle);
        require!(seed_slot > 0, VaultError::InvalidRandomnessSlot);
        require!(
            seed_slothash != [0; 32],
            VaultError::InvalidRandomnessCommitment
        );
        require!(
            committed.reveal_slot == 0,
            VaultError::RandomnessAlreadyRevealed
        );
        require_keys_eq!(
            sb_pubkey(committed.authority),
            ctx.accounts.randomness_authority.key(),
            VaultError::WrongRandomnessAuthority
        );
        require_keys_eq!(
            sb_pubkey(committed.queue),
            ctx.accounts.queue.key(),
            VaultError::InvalidSwitchboardQueue
        );
        require_keys_eq!(
            committed_oracle,
            ctx.accounts.oracle.key(),
            VaultError::WrongRandomnessOracle
        );
        drop(committed);

        let transfer_accounts = Transfer {
            from: ctx.accounts.treasury.to_account_info(),
            to: ctx.accounts.vault.to_account_info(),
        };
        system_program::transfer(
            CpiContext::new(
                ctx.accounts.system_program.to_account_info(),
                transfer_accounts,
            ),
            REQUIRED_RESERVE_LAMPORTS,
        )?;

        let vault = &mut ctx.accounts.vault;
        vault.randomness_oracle = committed_oracle;
        vault.randomness_seed_slot = seed_slot;
        vault.randomness_seed_slothash = seed_slothash;
        vault.randomness_bound_at = clock.unix_timestamp;
        vault.oracle_timeout_at = clock
            .unix_timestamp
            .checked_add(ORACLE_FAILURE_WINDOW_SECONDS)
            .ok_or(VaultError::ArithmeticOverflow)?;
        vault.status = VaultStatus::RandomnessBound;
        Ok(())
    }

    /// Reveals the exact stored commitment through Switchboard and finalizes all
    /// three immutable winners in the same instruction. The PDA authority makes
    /// an out-of-band reveal or recommit structurally unavailable to an operator.
    pub fn reveal_and_finalize(
        ctx: Context<RevealAndFinalize>,
        signature: [u8; 64],
        recovery_id: u8,
        value: [u8; 32],
    ) -> Result<()> {
        let clock = Clock::get()?;
        validate_switchboard_program(&ctx.accounts.switchboard_program.to_account_info())?;
        validate_reveal_support_accounts(ctx.accounts)?;

        let vault_key = ctx.accounts.vault.key();
        let treasury_key = ctx.accounts.vault.treasury;
        let authority_bump_value = ctx.accounts.vault.randomness_authority_bump;
        {
            let vault = &ctx.accounts.vault;
            vault.require_status(VaultStatus::RandomnessBound)?;
            validate_bound_randomness_accounts(
                vault,
                &ctx.accounts.randomness_account,
                &ctx.accounts.randomness_authority,
                &ctx.accounts.queue,
                &ctx.accounts.oracle,
            )?;
            let randomness_info = ctx.accounts.randomness_account.to_account_info();
            let committed = parse_switchboard_randomness(&randomness_info)?;
            require!(
                vault.commitment_matches(&committed),
                VaultError::RandomnessCommitmentChanged
            );
            require!(
                committed.reveal_slot == 0,
                VaultError::RandomnessAlreadyRevealed
            );
        }

        let authority_bump = [authority_bump_value];
        let authority_signer: &[&[u8]] = &[
            RANDOMNESS_AUTHORITY_SEED,
            vault_key.as_ref(),
            treasury_key.as_ref(),
            &authority_bump,
        ];
        invoke_randomness_reveal(
            ctx.accounts,
            signature,
            recovery_id,
            value,
            authority_signer,
        )?;

        let randomness_info = ctx.accounts.randomness_account.to_account_info();
        let revealed_data = parse_switchboard_randomness(&randomness_info)?;
        require!(
            ctx.accounts.vault.revealed_identity_matches(&revealed_data),
            VaultError::RandomnessCommitmentChanged
        );
        let revealed = revealed_data
            .get_value(clock.slot)
            .map_err(|_| error!(VaultError::RandomnessNotResolved))?;
        drop(revealed_data);

        let winner_indexes = derive_winner_indexes(
            &revealed,
            &vault_key,
            &ctx.accounts.vault.registry_hash,
            ctx.accounts.vault.randomness_seed_slot,
            ctx.accounts.vault.registered_assets.len(),
        )?;
        let winners = winner_indexes.map(|index| ctx.accounts.vault.registered_assets[index]);
        require!(
            winners[0] != winners[1] && winners[0] != winners[2] && winners[1] != winners[2],
            VaultError::DuplicateWinner
        );

        let deadline = clock
            .unix_timestamp
            .checked_add(CLAIM_WINDOW_SECONDS)
            .ok_or(VaultError::ArithmeticOverflow)?;
        let vault = &mut ctx.accounts.vault;
        vault.winners = winners;
        vault.winners_finalized_at = clock.unix_timestamp;
        vault.claim_deadline = deadline;
        vault.status = VaultStatus::WinnersFinalized;
        Ok(())
    }

    /// Permissionless dead-end for a campaign that never atomically bound and
    /// funded. Only account rent or forced donations can exist in this state.
    pub fn abort_unfunded(ctx: Context<AbortUnfunded>) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let vault = &mut ctx.accounts.vault;
        vault.require_status(VaultStatus::Funding)?;
        require!(
            now >= vault.unfunded_abort_at,
            VaultError::UnfundedAbortNotReady
        );
        vault.status = VaultStatus::Aborted;
        Ok(())
    }

    /// Permissionless seven-day oracle-failure exit. An exact commitment that
    /// has revealed can never use this branch; corrupted or mutated oracle data
    /// cannot convert the vault into an infinite-lock state.
    pub fn abort_oracle_failure(ctx: Context<AbortOracleFailure>) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let vault_info = ctx.accounts.vault.to_account_info();
        let treasury_info = ctx.accounts.treasury.to_account_info();
        let randomness_info = ctx.accounts.randomness_account.to_account_info();

        {
            let vault = &ctx.accounts.vault;
            vault.require_status(VaultStatus::RandomnessBound)?;
            require!(
                now >= vault.oracle_timeout_at,
                VaultError::OracleTimeoutNotReached
            );
            require_keys_eq!(
                treasury_info.key(),
                vault.treasury,
                VaultError::Unauthorized
            );
            require_keys_eq!(
                randomness_info.key(),
                vault.randomness_account,
                VaultError::InvalidRandomnessAccount
            );

            if randomness_info.owner == &expected_switchboard_program_id() {
                if let Ok(data) = RandomnessAccountData::parse(randomness_info.data.borrow()) {
                    require_oracle_abortable(vault, Some(&data))?;
                }
            }
        }

        assert_payout_solvent(&vault_info, REQUIRED_RESERVE_LAMPORTS, 0)?;
        ctx.accounts.vault.status = VaultStatus::Aborted;
        transfer_program_lamports(&vault_info, &treasury_info, REQUIRED_RESERVE_LAMPORTS)
    }

    pub fn claim_prize(ctx: Context<ClaimPrize>, position: u8) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let asset_info = ctx.accounts.winning_asset.to_account_info();
        let asset = parse_core_asset(&asset_info)?;
        require!(asset.key == CoreKey::AssetV1, VaultError::InvalidAsset);

        let vault_info = ctx.accounts.vault.to_account_info();
        let claimant_info = ctx.accounts.claimant.to_account_info();
        let vault = &mut ctx.accounts.vault;
        let index = vault.require_claimable(position, now)?;
        require_keys_eq!(
            asset_info.key(),
            vault.winners[index],
            VaultError::WrongWinningAsset
        );
        require!(
            asset.update_authority == UpdateAuthority::Collection(vault.collection),
            VaultError::WrongCollection
        );
        require_keys_eq!(
            asset.owner,
            claimant_info.key(),
            VaultError::WrongAssetOwner
        );

        let post_liability = vault.liability_after_terminal(position)?;
        assert_payout_solvent(&vault_info, PRIZE_EACH_LAMPORTS, post_liability)?;
        vault.mark_claimed(position)?;
        transfer_program_lamports(&vault_info, &claimant_info, PRIZE_EACH_LAMPORTS)
    }

    /// Permissionless expiry processing; the destination is the fixed treasury.
    pub fn recover_expired(ctx: Context<RecoverExpired>, position: u8) -> Result<()> {
        let now = Clock::get()?.unix_timestamp;
        let vault_info = ctx.accounts.vault.to_account_info();
        let treasury_info = ctx.accounts.treasury.to_account_info();
        let vault = &mut ctx.accounts.vault;
        require_keys_eq!(
            treasury_info.key(),
            vault.treasury,
            VaultError::Unauthorized
        );
        vault.require_recoverable(position, now)?;

        let post_liability = vault.liability_after_terminal(position)?;
        assert_payout_solvent(&vault_info, PRIZE_EACH_LAMPORTS, post_liability)?;
        vault.mark_recovered(position)?;
        transfer_program_lamports(&vault_info, &treasury_info, PRIZE_EACH_LAMPORTS)
    }

    /// Permissionless surplus sweep to the fixed treasury. Active prize liability
    /// and the vault's current rent-exempt minimum always remain protected.
    pub fn withdraw_surplus(ctx: Context<WithdrawSurplus>, lamports: u64) -> Result<()> {
        require!(lamports > 0, VaultError::InvalidAmount);
        let vault_info = ctx.accounts.vault.to_account_info();
        let treasury_info = ctx.accounts.treasury.to_account_info();
        let vault = &ctx.accounts.vault;
        require_keys_eq!(
            treasury_info.key(),
            vault.treasury,
            VaultError::Unauthorized
        );

        let rent_minimum = Rent::get()?.minimum_balance(vault_info.data_len());
        let available = vault.withdrawable_lamports(vault_info.lamports(), rent_minimum)?;
        require!(lamports <= available, VaultError::WithdrawalExceedsSurplus);
        transfer_program_lamports(&vault_info, &treasury_info, lamports)
    }

    /// Closes the Switchboard randomness and reward escrow after the draw is
    /// terminal or winners are immutable. Recovered rent is forwarded from the
    /// program-controlled authority PDA to the fixed treasury.
    pub fn close_randomness(ctx: Context<CloseRandomness>) -> Result<()> {
        validate_switchboard_program(&ctx.accounts.switchboard_program.to_account_info())?;
        validate_randomness_close_support_accounts(ctx.accounts)?;

        let vault_key = ctx.accounts.vault.key();
        let treasury_key = ctx.accounts.vault.treasury;
        let authority_bump_value = ctx.accounts.vault.randomness_authority_bump;
        {
            let vault = &ctx.accounts.vault;
            require!(
                vault.oracle_initialized,
                VaultError::RandomnessNotInitialized
            );
            require!(!vault.oracle_closed, VaultError::RandomnessAlreadyClosed);
            require!(
                vault.randomness_can_close(),
                VaultError::RandomnessStillRequired
            );
            require_keys_eq!(
                ctx.accounts.treasury.key(),
                vault.treasury,
                VaultError::Unauthorized
            );
            require_keys_eq!(
                ctx.accounts.randomness_account.key(),
                vault.randomness_account,
                VaultError::InvalidRandomnessAccount
            );
            require_keys_eq!(
                ctx.accounts.randomness_authority.key(),
                vault.randomness_authority,
                VaultError::WrongRandomnessAuthority
            );
        }

        let authority_bump = [authority_bump_value];
        let authority_signer: &[&[u8]] = &[
            RANDOMNESS_AUTHORITY_SEED,
            vault_key.as_ref(),
            treasury_key.as_ref(),
            &authority_bump,
        ];
        invoke_randomness_close(ctx.accounts, authority_signer)?;

        let authority_info = ctx.accounts.randomness_authority.to_account_info();
        let authority_balance = authority_info.lamports();
        if authority_balance > 0 {
            let transfer_accounts = Transfer {
                from: authority_info,
                to: ctx.accounts.treasury.to_account_info(),
            };
            let signer_seeds = [authority_signer];
            system_program::transfer(
                CpiContext::new_with_signer(
                    ctx.accounts.system_program.to_account_info(),
                    transfer_accounts,
                    &signer_seeds,
                ),
                authority_balance,
            )?;
        }
        ctx.accounts.vault.oracle_closed = true;
        Ok(())
    }

    /// Permissionless terminal close. Anchor sends every remaining vault lamport,
    /// including rent and forced donations, to the fixed treasury. Oracle cleanup
    /// should run first, but cannot become a new vault-rent sarcophagus if the
    /// external Switchboard account is malformed or its close CPI is unavailable.
    pub fn close_vault(ctx: Context<CloseVault>) -> Result<()> {
        let vault = &ctx.accounts.vault;
        require!(vault.is_terminal(), VaultError::CampaignNotTerminal);
        require_keys_eq!(
            ctx.accounts.treasury.key(),
            vault.treasury,
            VaultError::Unauthorized
        );
        Ok(())
    }
}

#[derive(Accounts)]
pub struct Initialize<'info> {
    #[account(
        init,
        payer = collection_authority,
        space = PrizeVault::space_for_asset_count(0),
        seeds = [VAULT_SEED, collection.key().as_ref()],
        bump
    )]
    pub vault: Account<'info, PrizeVault>,
    #[account(mut)]
    pub collection_authority: Signer<'info>,
    /// CHECK: Metaplex owner, discriminator, type, and update authority are checked.
    pub collection: UncheckedAccount<'info>,
    #[account(
        constraint = prize_vault_program.programdata_address()? == Some(program_data.key())
            @ VaultError::InvalidProgramData
    )]
    pub prize_vault_program: Program<'info, crate::program::JoshPrizeVault>,
    #[account(
        constraint = program_data.upgrade_authority_address.is_none()
            @ VaultError::ProgramStillUpgradeable
    )]
    pub program_data: Account<'info, ProgramData>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct InitializeRandomness<'info> {
    #[account(mut, seeds = [VAULT_SEED, vault.collection.as_ref()], bump = vault.bump)]
    pub vault: Account<'info, PrizeVault>,
    #[account(mut)]
    pub payer: Signer<'info>,
    /// CHECK: PDA key is constrained; Switchboard creates and owns it by CPI.
    #[account(
        mut,
        seeds = [RANDOMNESS_SEED, vault.key().as_ref()],
        bump
    )]
    pub randomness_account: UncheckedAccount<'info>,
    /// CHECK: Program-owned signing PDA; it intentionally has no stored data.
    #[account(
        seeds = [RANDOMNESS_AUTHORITY_SEED, vault.key().as_ref(), vault.treasury.as_ref()],
        bump
    )]
    pub randomness_authority: UncheckedAccount<'info>,
    /// CHECK: Must match the immutable queue stored during initialization.
    #[account(mut)]
    pub queue: UncheckedAccount<'info>,
    /// CHECK: Exact ATA derivation is checked before CPI.
    #[account(mut)]
    pub reward_escrow: UncheckedAccount<'info>,
    /// CHECK: Exact Switchboard state PDA is checked before CPI.
    pub program_state: UncheckedAccount<'info>,
    /// CHECK: Exact Switchboard LUT signer PDA is checked before CPI.
    pub lut_signer: UncheckedAccount<'info>,
    /// CHECK: Exact address-lookup-table derivation is checked before CPI.
    #[account(mut)]
    pub lut: UncheckedAccount<'info>,
    /// CHECK: Executable and exact official program ID are checked before CPI.
    pub switchboard_program: UncheckedAccount<'info>,
    /// CHECK: Switchboard validates the SPL Token program address.
    pub token_program: UncheckedAccount<'info>,
    /// CHECK: Switchboard validates the associated token program address.
    pub associated_token_program: UncheckedAccount<'info>,
    /// CHECK: Switchboard validates the native SOL mint address.
    pub wrapped_sol_mint: UncheckedAccount<'info>,
    /// CHECK: Switchboard validates the address lookup table program address.
    pub address_lookup_table_program: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct RegisterAsset<'info> {
    #[account(
        mut,
        seeds = [VAULT_SEED, vault.collection.as_ref()],
        bump = vault.bump,
        realloc = PrizeVault::space_for_asset_count(vault.registered_assets.len() + 1),
        realloc::payer = payer,
        realloc::zero = false
    )]
    pub vault: Account<'info, PrizeVault>,
    #[account(mut)]
    pub payer: Signer<'info>,
    /// CHECK: Metaplex owner, type, collection, and duplicate status are checked.
    pub asset: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct BeginDrawing<'info> {
    #[account(mut, seeds = [VAULT_SEED, vault.collection.as_ref()], bump = vault.bump)]
    pub vault: Account<'info, PrizeVault>,
    #[account(mut)]
    pub treasury: Signer<'info>,
    /// CHECK: Metaplex owner, discriminator, type, key, and size are checked.
    pub collection: UncheckedAccount<'info>,
    /// CHECK: Exact PDA, official owner, discriminator, authority, and commitment are checked.
    #[account(mut)]
    pub randomness_account: UncheckedAccount<'info>,
    /// CHECK: Exact program signing PDA is checked against immutable vault state.
    pub randomness_authority: UncheckedAccount<'info>,
    /// CHECK: Exact immutable Switchboard queue is checked.
    pub queue: UncheckedAccount<'info>,
    /// CHECK: Switchboard selects and writes the oracle; post-CPI identity is stored.
    #[account(mut)]
    pub oracle: UncheckedAccount<'info>,
    /// CHECK: Exact slot-hashes sysvar address is checked.
    pub recent_slothashes: UncheckedAccount<'info>,
    /// CHECK: Executable and exact official program ID are checked.
    pub switchboard_program: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct RevealAndFinalize<'info> {
    #[account(mut, seeds = [VAULT_SEED, vault.collection.as_ref()], bump = vault.bump)]
    pub vault: Account<'info, PrizeVault>,
    /// CHECK: Exact stored PDA and official Switchboard ownership are checked.
    #[account(mut)]
    pub randomness_account: UncheckedAccount<'info>,
    /// CHECK: Exact stored oracle is checked.
    pub oracle: UncheckedAccount<'info>,
    /// CHECK: Exact stored queue is checked.
    pub queue: UncheckedAccount<'info>,
    /// CHECK: Exact Switchboard stats PDA is checked.
    #[account(mut)]
    pub stats: UncheckedAccount<'info>,
    /// CHECK: Exact program-controlled signing PDA is checked.
    pub randomness_authority: UncheckedAccount<'info>,
    #[account(mut)]
    pub payer: Signer<'info>,
    /// CHECK: Exact slot-hashes sysvar address is checked.
    pub recent_slothashes: UncheckedAccount<'info>,
    /// CHECK: Exact reward escrow ATA is checked.
    #[account(mut)]
    pub reward_escrow: UncheckedAccount<'info>,
    /// CHECK: Switchboard validates the SPL Token program address.
    pub token_program: UncheckedAccount<'info>,
    /// CHECK: Switchboard validates the native SOL mint address.
    pub wrapped_sol_mint: UncheckedAccount<'info>,
    /// CHECK: Exact Switchboard state PDA is checked.
    pub program_state: UncheckedAccount<'info>,
    /// CHECK: Executable and exact official program ID are checked.
    pub switchboard_program: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct AbortUnfunded<'info> {
    #[account(mut, seeds = [VAULT_SEED, vault.collection.as_ref()], bump = vault.bump)]
    pub vault: Account<'info, PrizeVault>,
}

#[derive(Accounts)]
pub struct AbortOracleFailure<'info> {
    #[account(mut, seeds = [VAULT_SEED, vault.collection.as_ref()], bump = vault.bump)]
    pub vault: Account<'info, PrizeVault>,
    /// CHECK: Exact stored randomness key is checked; malformed data is a timeout failure path.
    pub randomness_account: UncheckedAccount<'info>,
    /// CHECK: Destination must be the immutable treasury.
    #[account(mut)]
    pub treasury: UncheckedAccount<'info>,
}

#[derive(Accounts)]
pub struct ClaimPrize<'info> {
    #[account(mut, seeds = [VAULT_SEED, vault.collection.as_ref()], bump = vault.bump)]
    pub vault: Account<'info, PrizeVault>,
    #[account(mut)]
    pub claimant: Signer<'info>,
    /// CHECK: Must be the immutable winning Core asset and name claimant as current owner.
    pub winning_asset: UncheckedAccount<'info>,
}

#[derive(Accounts)]
pub struct RecoverExpired<'info> {
    #[account(mut, seeds = [VAULT_SEED, vault.collection.as_ref()], bump = vault.bump)]
    pub vault: Account<'info, PrizeVault>,
    /// CHECK: Destination must be the immutable treasury; no treasury signature is required.
    #[account(mut)]
    pub treasury: UncheckedAccount<'info>,
}

#[derive(Accounts)]
pub struct WithdrawSurplus<'info> {
    #[account(mut, seeds = [VAULT_SEED, vault.collection.as_ref()], bump = vault.bump)]
    pub vault: Account<'info, PrizeVault>,
    /// CHECK: Destination must be the immutable treasury; no treasury signature is required.
    #[account(mut)]
    pub treasury: UncheckedAccount<'info>,
}

#[derive(Accounts)]
pub struct CloseRandomness<'info> {
    #[account(mut, seeds = [VAULT_SEED, vault.collection.as_ref()], bump = vault.bump)]
    pub vault: Account<'info, PrizeVault>,
    /// CHECK: Exact stored Switchboard account; Switchboard closes it by CPI.
    #[account(mut)]
    pub randomness_account: UncheckedAccount<'info>,
    /// CHECK: Exact reward escrow ATA is checked before CPI.
    #[account(mut)]
    pub reward_escrow: UncheckedAccount<'info>,
    /// CHECK: Exact program-controlled signing PDA; receives and forwards recovered rent.
    #[account(mut)]
    pub randomness_authority: UncheckedAccount<'info>,
    /// CHECK: Exact Switchboard state PDA is checked.
    pub program_state: UncheckedAccount<'info>,
    /// CHECK: Switchboard validates the SPL Token program address.
    pub token_program: UncheckedAccount<'info>,
    /// CHECK: Switchboard validates the native SOL mint address.
    pub wrapped_sol_mint: UncheckedAccount<'info>,
    /// CHECK: Exact lookup-table key is checked from stored initialization slot.
    #[account(mut)]
    pub lut: UncheckedAccount<'info>,
    /// CHECK: Exact Switchboard LUT signer PDA is checked.
    pub lut_signer: UncheckedAccount<'info>,
    /// CHECK: Switchboard validates the address lookup table program address.
    pub address_lookup_table_program: UncheckedAccount<'info>,
    /// CHECK: Executable and exact official program ID are checked.
    pub switchboard_program: UncheckedAccount<'info>,
    /// CHECK: Destination must be the immutable treasury.
    #[account(mut)]
    pub treasury: UncheckedAccount<'info>,
    pub system_program: Program<'info, System>,
}

#[derive(Accounts)]
pub struct CloseVault<'info> {
    #[account(
        mut,
        close = treasury,
        seeds = [VAULT_SEED, vault.collection.as_ref()],
        bump = vault.bump
    )]
    pub vault: Account<'info, PrizeVault>,
    /// CHECK: Destination must be the immutable treasury.
    #[account(mut)]
    pub treasury: UncheckedAccount<'info>,
    pub caller: Signer<'info>,
}

#[account]
#[derive(Debug)]
pub struct PrizeVault {
    pub version: u8,
    pub bump: u8,
    pub status: VaultStatus,
    pub authority: Pubkey,
    pub treasury: Pubkey,
    pub collection: Pubkey,
    pub switchboard_queue: Pubkey,
    pub randomness_account: Pubkey,
    pub randomness_authority: Pubkey,
    pub randomness_oracle: Pubkey,
    pub randomness_seed_slothash: [u8; 32],
    pub randomness_seed_slot: u64,
    pub randomness_lut_slot: u64,
    pub registry_hash: [u8; 32],
    pub winners: [Pubkey; PRIZE_COUNT],
    pub claimed_bitmap: u8,
    pub recovered_bitmap: u8,
    pub mint_start_at: i64,
    pub draw_eligible_at: i64,
    pub unfunded_abort_at: i64,
    pub randomness_bound_at: i64,
    pub oracle_timeout_at: i64,
    pub winners_finalized_at: i64,
    pub claim_deadline: i64,
    pub randomness_account_bump: u8,
    pub randomness_authority_bump: u8,
    pub oracle_initialized: bool,
    pub oracle_closed: bool,
    pub registered_assets: Vec<Pubkey>,
}

impl PrizeVault {
    pub const FIXED_SERIALIZED_SPACE: usize = 8 // Anchor discriminator
        + 1 // version
        + 1 // bump
        + 1 // status enum
        + (32 * 7) // authority, treasury, collection, queue, randomness, random authority, oracle
        + 32 // randomness seed slothash
        + 8 // randomness seed slot
        + 8 // randomness LUT initialization slot
        + 32 // registry hash
        + (32 * PRIZE_COUNT) // immutable winner asset addresses
        + 1 // claimed bitmap
        + 1 // recovered bitmap
        + (8 * 7) // mint start, draw, unfunded abort, bound, oracle timeout, finalized, claim deadline
        + 1 // randomness account bump
        + 1 // randomness authority bump
        + 1 // oracle initialized
        + 1 // oracle closed
        + 4; // Vec length prefix

    pub const fn space_for_asset_count(asset_count: usize) -> usize {
        Self::FIXED_SERIALIZED_SPACE + (32 * asset_count)
    }

    pub fn require_status(&self, expected: VaultStatus) -> Result<()> {
        require!(self.status == expected, VaultError::InvalidStatus);
        Ok(())
    }

    pub fn is_terminal(&self) -> bool {
        matches!(self.status, VaultStatus::Complete | VaultStatus::Aborted)
    }

    pub fn randomness_can_close(&self) -> bool {
        matches!(
            self.status,
            VaultStatus::WinnersFinalized
                | VaultStatus::Claiming
                | VaultStatus::Complete
                | VaultStatus::Aborted
        )
    }

    pub fn release_eligibility_at(&self) -> i64 {
        match self.status {
            VaultStatus::Funding => self.unfunded_abort_at,
            VaultStatus::RandomnessBound => self.oracle_timeout_at,
            VaultStatus::WinnersFinalized | VaultStatus::Claiming => self.claim_deadline,
            VaultStatus::Complete | VaultStatus::Aborted => 0,
        }
    }

    pub fn commitment_matches(&self, data: &RandomnessAccountData) -> bool {
        self.randomness_authority == sb_pubkey(data.authority)
            && self.switchboard_queue == sb_pubkey(data.queue)
            && self.randomness_oracle == sb_pubkey(data.oracle)
            && self.randomness_seed_slot == data.seed_slot
            && self.randomness_seed_slothash == data.seed_slothash
    }

    pub fn revealed_identity_matches(&self, data: &RandomnessAccountData) -> bool {
        self.randomness_authority == sb_pubkey(data.authority)
            && self.switchboard_queue == sb_pubkey(data.queue)
            && self.randomness_seed_slot == data.seed_slot
            && self.randomness_seed_slothash == data.seed_slothash
    }

    pub fn unresolved_bitmap(&self) -> u8 {
        ALL_PRIZES_BITMAP & !(self.claimed_bitmap | self.recovered_bitmap)
    }

    pub fn unresolved_prize_count(&self) -> u64 {
        self.unresolved_bitmap().count_ones() as u64
    }

    pub fn liability_lamports(&self) -> Result<u64> {
        let count = match self.status {
            VaultStatus::Funding | VaultStatus::Complete | VaultStatus::Aborted => 0,
            VaultStatus::RandomnessBound => PRIZE_COUNT as u64,
            VaultStatus::WinnersFinalized | VaultStatus::Claiming => self.unresolved_prize_count(),
        };
        count
            .checked_mul(PRIZE_EACH_LAMPORTS)
            .ok_or_else(|| error!(VaultError::ArithmeticOverflow))
    }

    pub fn withdrawable_lamports(&self, balance: u64, rent_minimum: u64) -> Result<u64> {
        let protected = rent_minimum
            .checked_add(self.liability_lamports()?)
            .ok_or_else(|| error!(VaultError::ArithmeticOverflow))?;
        Ok(balance.saturating_sub(protected))
    }

    pub fn require_claimable(&self, position: u8, now: i64) -> Result<usize> {
        require!(
            self.status == VaultStatus::WinnersFinalized || self.status == VaultStatus::Claiming,
            VaultError::InvalidStatus
        );
        require!(now < self.claim_deadline, VaultError::ClaimWindowExpired);
        let index = prize_index(position)?;
        let bit = prize_bit(position)?;
        require!(
            self.claimed_bitmap & bit == 0,
            VaultError::PrizeAlreadyClaimed
        );
        require!(
            self.recovered_bitmap & bit == 0,
            VaultError::PrizeAlreadyRecovered
        );
        Ok(index)
    }

    pub fn require_recoverable(&self, position: u8, now: i64) -> Result<()> {
        require!(
            self.status == VaultStatus::WinnersFinalized || self.status == VaultStatus::Claiming,
            VaultError::InvalidStatus
        );
        require!(now >= self.claim_deadline, VaultError::ClaimWindowActive);
        let bit = prize_bit(position)?;
        require!(
            self.claimed_bitmap & bit == 0,
            VaultError::PrizeAlreadyClaimed
        );
        require!(
            self.recovered_bitmap & bit == 0,
            VaultError::PrizeAlreadyRecovered
        );
        Ok(())
    }

    pub fn liability_after_terminal(&self, position: u8) -> Result<u64> {
        let bit = prize_bit(position)?;
        require!(
            self.unresolved_bitmap() & bit != 0,
            VaultError::PrizeAlreadyTerminal
        );
        self.unresolved_prize_count()
            .checked_sub(1)
            .and_then(|count| count.checked_mul(PRIZE_EACH_LAMPORTS))
            .ok_or_else(|| error!(VaultError::ArithmeticOverflow))
    }

    pub fn mark_claimed(&mut self, position: u8) -> Result<()> {
        let bit = prize_bit(position)?;
        require!(
            self.unresolved_bitmap() & bit != 0,
            VaultError::PrizeAlreadyTerminal
        );
        self.claimed_bitmap |= bit;
        self.refresh_terminal_status();
        Ok(())
    }

    pub fn mark_recovered(&mut self, position: u8) -> Result<()> {
        let bit = prize_bit(position)?;
        require!(
            self.unresolved_bitmap() & bit != 0,
            VaultError::PrizeAlreadyTerminal
        );
        self.recovered_bitmap |= bit;
        self.refresh_terminal_status();
        Ok(())
    }

    fn refresh_terminal_status(&mut self) {
        self.status = if self.unresolved_bitmap() == 0 {
            VaultStatus::Complete
        } else {
            VaultStatus::Claiming
        };
    }
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, Debug, Eq, PartialEq)]
pub enum VaultStatus {
    Funding,
    RandomnessBound,
    WinnersFinalized,
    Claiming,
    Complete,
    Aborted,
}

fn expected_switchboard_program_id() -> Pubkey {
    Pubkey::new_from_array(switchboard_on_demand::get_switchboard_on_demand_program_id().to_bytes())
}

fn sb_pubkey(value: switchboard_on_demand::Pubkey) -> Pubkey {
    Pubkey::new_from_array(value.to_bytes())
}

fn validate_switchboard_program(program: &AccountInfo<'_>) -> Result<()> {
    require_keys_eq!(
        program.key(),
        expected_switchboard_program_id(),
        VaultError::InvalidSwitchboardProgram
    );
    require!(program.executable, VaultError::InvalidSwitchboardProgram);
    Ok(())
}

fn parse_switchboard_randomness<'a, 'info>(
    account: &'a AccountInfo<'info>,
) -> Result<std::cell::Ref<'a, RandomnessAccountData>> {
    require_keys_eq!(
        *account.owner,
        expected_switchboard_program_id(),
        VaultError::InvalidRandomnessOwner
    );
    RandomnessAccountData::parse(account.data.borrow())
        .map_err(|_| error!(VaultError::InvalidRandomnessAccount))
}

fn parse_core_collection(account: &AccountInfo<'_>) -> Result<BaseCollectionV1> {
    require_keys_eq!(
        *account.owner,
        mpl_core::ID,
        VaultError::InvalidCollectionOwner
    );
    let data = account.try_borrow_data()?;
    BaseCollectionV1::from_bytes(&data).map_err(|_| error!(VaultError::InvalidCollection))
}

fn parse_core_asset(account: &AccountInfo<'_>) -> Result<BaseAssetV1> {
    require_keys_eq!(
        *account.owner,
        mpl_core::ID,
        VaultError::InvalidAssetOwnerProgram
    );
    let data = account.try_borrow_data()?;
    BaseAssetV1::from_bytes(&data).map_err(|_| error!(VaultError::InvalidAsset))
}

fn validate_randomness_init_support_accounts(
    accounts: &InitializeRandomness<'_>,
    recent_slot: u64,
) -> Result<()> {
    let switchboard = accounts.switchboard_program.key();
    let randomness = accounts.randomness_account.key();
    let (state, _) = Pubkey::find_program_address(&[SWITCHBOARD_STATE_SEED], &switchboard);
    let (lut_signer, _) = Pubkey::find_program_address(
        &[SWITCHBOARD_LUT_SIGNER_SEED, randomness.as_ref()],
        &switchboard,
    );
    let recent_slot_bytes = recent_slot.to_le_bytes();
    let (lut, _) = Pubkey::find_program_address(
        &[lut_signer.as_ref(), &recent_slot_bytes],
        &accounts.address_lookup_table_program.key(),
    );
    let (reward_escrow, _) = Pubkey::find_program_address(
        &[
            randomness.as_ref(),
            accounts.token_program.key().as_ref(),
            accounts.wrapped_sol_mint.key().as_ref(),
        ],
        &accounts.associated_token_program.key(),
    );
    require_keys_eq!(
        accounts.program_state.key(),
        state,
        VaultError::InvalidSwitchboardSupportAccount
    );
    require_keys_eq!(
        accounts.lut_signer.key(),
        lut_signer,
        VaultError::InvalidSwitchboardSupportAccount
    );
    require_keys_eq!(
        accounts.lut.key(),
        lut,
        VaultError::InvalidSwitchboardSupportAccount
    );
    require_keys_eq!(
        accounts.reward_escrow.key(),
        reward_escrow,
        VaultError::InvalidSwitchboardSupportAccount
    );
    Ok(())
}

fn validate_reveal_support_accounts(accounts: &RevealAndFinalize<'_>) -> Result<()> {
    require_keys_eq!(
        accounts.recent_slothashes.key(),
        slot_hashes::ID,
        VaultError::InvalidSlotHashes
    );
    let switchboard = accounts.switchboard_program.key();
    let (state, _) = Pubkey::find_program_address(&[SWITCHBOARD_STATE_SEED], &switchboard);
    let (stats, _) = Pubkey::find_program_address(
        &[
            SWITCHBOARD_RANDOMNESS_STATS_SEED,
            accounts.oracle.key().as_ref(),
        ],
        &switchboard,
    );
    require_keys_eq!(
        accounts.program_state.key(),
        state,
        VaultError::InvalidSwitchboardSupportAccount
    );
    require_keys_eq!(
        accounts.stats.key(),
        stats,
        VaultError::InvalidSwitchboardSupportAccount
    );
    Ok(())
}

fn validate_randomness_close_support_accounts(accounts: &CloseRandomness<'_>) -> Result<()> {
    let switchboard = accounts.switchboard_program.key();
    let randomness = accounts.randomness_account.key();
    let (state, _) = Pubkey::find_program_address(&[SWITCHBOARD_STATE_SEED], &switchboard);
    let (lut_signer, _) = Pubkey::find_program_address(
        &[SWITCHBOARD_LUT_SIGNER_SEED, randomness.as_ref()],
        &switchboard,
    );
    let lut_slot_bytes = accounts.vault.randomness_lut_slot.to_le_bytes();
    let (lut, _) = Pubkey::find_program_address(
        &[lut_signer.as_ref(), &lut_slot_bytes],
        &accounts.address_lookup_table_program.key(),
    );
    require_keys_eq!(
        accounts.program_state.key(),
        state,
        VaultError::InvalidSwitchboardSupportAccount
    );
    require_keys_eq!(
        accounts.lut_signer.key(),
        lut_signer,
        VaultError::InvalidSwitchboardSupportAccount
    );
    require_keys_eq!(
        accounts.lut.key(),
        lut,
        VaultError::InvalidSwitchboardSupportAccount
    );
    Ok(())
}

fn validate_bound_randomness_accounts(
    vault: &PrizeVault,
    randomness_account: &UncheckedAccount<'_>,
    randomness_authority: &UncheckedAccount<'_>,
    queue: &UncheckedAccount<'_>,
    oracle: &UncheckedAccount<'_>,
) -> Result<()> {
    require_keys_eq!(
        randomness_account.key(),
        vault.randomness_account,
        VaultError::InvalidRandomnessAccount
    );
    require_keys_eq!(
        randomness_authority.key(),
        vault.randomness_authority,
        VaultError::WrongRandomnessAuthority
    );
    require_keys_eq!(
        queue.key(),
        vault.switchboard_queue,
        VaultError::InvalidSwitchboardQueue
    );
    require_keys_eq!(
        oracle.key(),
        vault.randomness_oracle,
        VaultError::WrongRandomnessOracle
    );
    Ok(())
}

fn draw_is_eligible(collection_size: usize, now: i64, draw_eligible_at: i64) -> bool {
    collection_size == MAX_REGISTERED_ASSETS || now >= draw_eligible_at
}

fn require_oracle_abortable(
    vault: &PrizeVault,
    randomness: Option<&RandomnessAccountData>,
) -> Result<()> {
    if let Some(data) = randomness {
        if vault.revealed_identity_matches(data) {
            require!(
                data.reveal_slot == 0,
                VaultError::RevealedRandomnessCannotAbort
            );
        }
    }
    Ok(())
}

fn invoke_randomness_init<'info>(
    accounts: &InitializeRandomness<'info>,
    recent_slot: u64,
    randomness_signer: &[&[u8]],
    authority_signer: &[&[u8]],
) -> Result<()> {
    let mut data = RANDOMNESS_INIT_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&recent_slot.to_le_bytes());
    let ix = Instruction {
        program_id: accounts.switchboard_program.key(),
        accounts: vec![
            AccountMeta::new(accounts.randomness_account.key(), true),
            AccountMeta::new(accounts.reward_escrow.key(), false),
            AccountMeta::new_readonly(accounts.randomness_authority.key(), true),
            AccountMeta::new(accounts.queue.key(), false),
            AccountMeta::new(accounts.payer.key(), true),
            AccountMeta::new_readonly(accounts.system_program.key(), false),
            AccountMeta::new_readonly(accounts.token_program.key(), false),
            AccountMeta::new_readonly(accounts.associated_token_program.key(), false),
            AccountMeta::new_readonly(accounts.wrapped_sol_mint.key(), false),
            AccountMeta::new_readonly(accounts.program_state.key(), false),
            AccountMeta::new_readonly(accounts.lut_signer.key(), false),
            AccountMeta::new(accounts.lut.key(), false),
            AccountMeta::new_readonly(accounts.address_lookup_table_program.key(), false),
        ],
        data,
    };
    invoke_signed(
        &ix,
        &[
            accounts.randomness_account.to_account_info(),
            accounts.reward_escrow.to_account_info(),
            accounts.randomness_authority.to_account_info(),
            accounts.queue.to_account_info(),
            accounts.payer.to_account_info(),
            accounts.system_program.to_account_info(),
            accounts.token_program.to_account_info(),
            accounts.associated_token_program.to_account_info(),
            accounts.wrapped_sol_mint.to_account_info(),
            accounts.program_state.to_account_info(),
            accounts.lut_signer.to_account_info(),
            accounts.lut.to_account_info(),
            accounts.address_lookup_table_program.to_account_info(),
        ],
        &[randomness_signer, authority_signer],
    )?;
    Ok(())
}

fn invoke_randomness_reveal<'info>(
    accounts: &RevealAndFinalize<'info>,
    signature: [u8; 64],
    recovery_id: u8,
    value: [u8; 32],
    authority_signer: &[&[u8]],
) -> Result<()> {
    let mut data = RANDOMNESS_REVEAL_DISCRIMINATOR.to_vec();
    data.extend_from_slice(&signature);
    data.push(recovery_id);
    data.extend_from_slice(&value);
    let ix = Instruction {
        program_id: accounts.switchboard_program.key(),
        accounts: vec![
            AccountMeta::new(accounts.randomness_account.key(), false),
            AccountMeta::new_readonly(accounts.oracle.key(), false),
            AccountMeta::new_readonly(accounts.queue.key(), false),
            AccountMeta::new(accounts.stats.key(), false),
            AccountMeta::new_readonly(accounts.randomness_authority.key(), true),
            AccountMeta::new(accounts.payer.key(), true),
            AccountMeta::new_readonly(accounts.recent_slothashes.key(), false),
            AccountMeta::new_readonly(accounts.system_program.key(), false),
            AccountMeta::new(accounts.reward_escrow.key(), false),
            AccountMeta::new_readonly(accounts.token_program.key(), false),
            AccountMeta::new_readonly(accounts.wrapped_sol_mint.key(), false),
            AccountMeta::new_readonly(accounts.program_state.key(), false),
        ],
        data,
    };
    invoke_signed(
        &ix,
        &[
            accounts.randomness_account.to_account_info(),
            accounts.oracle.to_account_info(),
            accounts.queue.to_account_info(),
            accounts.stats.to_account_info(),
            accounts.randomness_authority.to_account_info(),
            accounts.payer.to_account_info(),
            accounts.recent_slothashes.to_account_info(),
            accounts.system_program.to_account_info(),
            accounts.reward_escrow.to_account_info(),
            accounts.token_program.to_account_info(),
            accounts.wrapped_sol_mint.to_account_info(),
            accounts.program_state.to_account_info(),
        ],
        &[authority_signer],
    )?;
    Ok(())
}

fn invoke_randomness_close<'info>(
    accounts: &CloseRandomness<'info>,
    authority_signer: &[&[u8]],
) -> Result<()> {
    let ix = Instruction {
        program_id: accounts.switchboard_program.key(),
        accounts: vec![
            AccountMeta::new(accounts.randomness_account.key(), false),
            AccountMeta::new(accounts.reward_escrow.key(), false),
            AccountMeta::new(accounts.randomness_authority.key(), true),
            AccountMeta::new_readonly(accounts.program_state.key(), false),
            AccountMeta::new_readonly(accounts.system_program.key(), false),
            AccountMeta::new_readonly(accounts.token_program.key(), false),
            AccountMeta::new_readonly(accounts.wrapped_sol_mint.key(), false),
            AccountMeta::new(accounts.lut.key(), false),
            AccountMeta::new_readonly(accounts.lut_signer.key(), false),
            AccountMeta::new_readonly(accounts.address_lookup_table_program.key(), false),
        ],
        data: RANDOMNESS_CLOSE_DISCRIMINATOR.to_vec(),
    };
    invoke_signed(
        &ix,
        &[
            accounts.randomness_account.to_account_info(),
            accounts.reward_escrow.to_account_info(),
            accounts.randomness_authority.to_account_info(),
            accounts.program_state.to_account_info(),
            accounts.system_program.to_account_info(),
            accounts.token_program.to_account_info(),
            accounts.wrapped_sol_mint.to_account_info(),
            accounts.lut.to_account_info(),
            accounts.lut_signer.to_account_info(),
            accounts.address_lookup_table_program.to_account_info(),
        ],
        &[authority_signer],
    )?;
    Ok(())
}

fn initial_registry_hash() -> [u8; 32] {
    hashv(&[REGISTRY_HASH_DOMAIN]).to_bytes()
}

fn extend_registry_hash(current: &[u8; 32], asset: &Pubkey) -> [u8; 32] {
    hashv(&[REGISTRY_HASH_DOMAIN, current, asset.as_ref()]).to_bytes()
}

#[cfg(test)]
fn hash_registry(assets: &[Pubkey]) -> [u8; 32] {
    let mut registry_hash = initial_registry_hash();
    for asset in assets {
        registry_hash = extend_registry_hash(&registry_hash, asset);
    }
    registry_hash
}

fn derive_winner_indexes(
    randomness: &[u8; 32],
    vault_key: &Pubkey,
    registry_hash: &[u8; 32],
    seed_slot: u64,
    eligible_count: usize,
) -> Result<[usize; PRIZE_COUNT]> {
    require!(
        eligible_count >= PRIZE_COUNT,
        VaultError::NotEnoughEligibleAssets
    );
    require!(
        eligible_count <= MAX_REGISTERED_ASSETS,
        VaultError::RegistryFull
    );

    let seed_slot_bytes = seed_slot.to_le_bytes();
    let root = hashv(&[
        DRAW_HASH_DOMAIN,
        vault_key.as_ref(),
        registry_hash,
        &seed_slot_bytes,
        randomness,
    ]);
    let mut winners = [usize::MAX; PRIZE_COUNT];
    let mut found = 0usize;

    for counter in 0u64..1_000_000 {
        let counter_bytes = counter.to_le_bytes();
        let digest = hashv(&[DRAW_HASH_DOMAIN, root.as_ref(), &counter_bytes]);
        let mut sample_bytes = [0u8; 8];
        sample_bytes.copy_from_slice(&digest.as_ref()[..8]);
        let sample = u64::from_le_bytes(sample_bytes);
        let sample_space = 1u128 << 64;
        let bound = eligible_count as u128;
        let unbiased_limit = sample_space - (sample_space % bound);
        if (sample as u128) >= unbiased_limit {
            continue;
        }
        let index = (sample % eligible_count as u64) as usize;
        if winners[..found].contains(&index) {
            continue;
        }
        winners[found] = index;
        found += 1;
        if found == PRIZE_COUNT {
            return Ok(winners);
        }
    }
    err!(VaultError::WinnerDerivationFailed)
}

fn prize_index(position: u8) -> Result<usize> {
    require!(
        position < PRIZE_COUNT as u8,
        VaultError::InvalidPrizePosition
    );
    Ok(position as usize)
}

fn prize_bit(position: u8) -> Result<u8> {
    let index = prize_index(position)?;
    Ok(1u8 << index)
}

fn assert_payout_solvent(
    vault: &AccountInfo<'_>,
    payout: u64,
    post_payout_liability: u64,
) -> Result<()> {
    let rent_minimum = Rent::get()?.minimum_balance(vault.data_len());
    let required = rent_minimum
        .checked_add(payout)
        .and_then(|value| value.checked_add(post_payout_liability))
        .ok_or(VaultError::ArithmeticOverflow)?;
    require!(vault.lamports() >= required, VaultError::VaultInsolvent);
    Ok(())
}

fn transfer_program_lamports(
    from: &AccountInfo<'_>,
    to: &AccountInfo<'_>,
    lamports: u64,
) -> Result<()> {
    let from_balance = from.lamports();
    let to_balance = to.lamports();
    **from.try_borrow_mut_lamports()? = from_balance
        .checked_sub(lamports)
        .ok_or(VaultError::VaultInsolvent)?;
    **to.try_borrow_mut_lamports()? = to_balance
        .checked_add(lamports)
        .ok_or(VaultError::ArithmeticOverflow)?;
    Ok(())
}

#[error_code]
pub enum VaultError {
    #[msg("The caller is not authorized for this operation.")]
    Unauthorized,
    #[msg("The treasury address is invalid.")]
    InvalidTreasury,
    #[msg("The draw timestamp is invalid.")]
    InvalidDrawTimestamp,
    #[msg("The mint start timestamp is invalid.")]
    InvalidMintStartTimestamp,
    #[msg("The program data account does not match this program.")]
    InvalidProgramData,
    #[msg("The prize program must be immutable before initialization.")]
    ProgramStillUpgradeable,
    #[msg("The vault is not in the required lifecycle status.")]
    InvalidStatus,
    #[msg("The campaign is not terminal.")]
    CampaignNotTerminal,
    #[msg("The Metaplex Core collection account is invalid.")]
    InvalidCollection,
    #[msg("The collection account is not owned by Metaplex Core.")]
    InvalidCollectionOwner,
    #[msg("The Metaplex Core asset account is invalid.")]
    InvalidAsset,
    #[msg("The asset account is not owned by Metaplex Core.")]
    InvalidAssetOwnerProgram,
    #[msg("The asset does not belong to the configured collection.")]
    WrongCollection,
    #[msg("The asset is already registered.")]
    DuplicateAsset,
    #[msg("The registry has reached its 420-asset limit.")]
    RegistryFull,
    #[msg("The registry does not contain at least three eligible assets.")]
    NotEnoughEligibleAssets,
    #[msg("The registry count does not match the collection's active size.")]
    IncompleteRegistry,
    #[msg("The mint is not sold out and the immutable draw timestamp has not arrived.")]
    DrawNotEligible,
    #[msg("The official Switchboard program account is invalid or not executable.")]
    InvalidSwitchboardProgram,
    #[msg("The configured Switchboard queue is invalid.")]
    InvalidSwitchboardQueue,
    #[msg("A required Switchboard PDA or lookup-table support account is invalid.")]
    InvalidSwitchboardSupportAccount,
    #[msg("The randomness account has already been initialized.")]
    RandomnessAlreadyInitialized,
    #[msg("The dedicated randomness account has not been initialized.")]
    RandomnessNotInitialized,
    #[msg("The randomness account is not owned by the approved Switchboard program.")]
    InvalidRandomnessOwner,
    #[msg("The randomness account is invalid or is not the dedicated bound account.")]
    InvalidRandomnessAccount,
    #[msg("The randomness authority is not the program-controlled JOSH PDA.")]
    WrongRandomnessAuthority,
    #[msg("The randomness oracle does not match the immutable committed oracle.")]
    WrongRandomnessOracle,
    #[msg("The dedicated randomness account was already committed.")]
    RandomnessAlreadyCommitted,
    #[msg("The randomness was already revealed before finalization.")]
    RandomnessAlreadyRevealed,
    #[msg("The randomness commitment slot is invalid.")]
    InvalidRandomnessSlot,
    #[msg("The randomness seed slothash is invalid.")]
    InvalidRandomnessCommitment,
    #[msg("The stored randomness commitment was mutated or replaced.")]
    RandomnessCommitmentChanged,
    #[msg("The committed randomness has not resolved in this reveal slot.")]
    RandomnessNotResolved,
    #[msg("A revealed exact commitment can never use the oracle-abort branch.")]
    RevealedRandomnessCannotAbort,
    #[msg("The slot-hashes sysvar account is invalid.")]
    InvalidSlotHashes,
    #[msg("The seven-day oracle failure window has not elapsed.")]
    OracleTimeoutNotReached,
    #[msg("The immutable unfunded-abort timestamp has not arrived.")]
    UnfundedAbortNotReady,
    #[msg("Winner derivation did not produce three distinct positions.")]
    WinnerDerivationFailed,
    #[msg("Winner asset addresses must be distinct.")]
    DuplicateWinner,
    #[msg("The prize position must be 0, 1, or 2.")]
    InvalidPrizePosition,
    #[msg("This prize has already been claimed.")]
    PrizeAlreadyClaimed,
    #[msg("This prize has already been recovered after expiry.")]
    PrizeAlreadyRecovered,
    #[msg("This prize is already terminal.")]
    PrizeAlreadyTerminal,
    #[msg("The 180-day claim window has expired.")]
    ClaimWindowExpired,
    #[msg("The 180-day claim window is still active.")]
    ClaimWindowActive,
    #[msg("The supplied Core asset is not the winning asset for this position.")]
    WrongWinningAsset,
    #[msg("The claimant is not the current owner of the winning Core asset.")]
    WrongAssetOwner,
    #[msg("The vault balance cannot satisfy this payout while preserving rent and liabilities.")]
    VaultInsolvent,
    #[msg("The withdrawal would consume rent or an unresolved prize liability.")]
    WithdrawalExceedsSurplus,
    #[msg("The amount must be greater than zero.")]
    InvalidAmount,
    #[msg("The Switchboard randomness has already been closed.")]
    RandomnessAlreadyClosed,
    #[msg("The randomness account is still required for the draw.")]
    RandomnessStillRequired,
    #[msg("Arithmetic overflow or underflow was prevented.")]
    ArithmeticOverflow,
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(status: VaultStatus) -> PrizeVault {
        let registered_assets = (0..10).map(|_| Pubkey::new_unique()).collect::<Vec<_>>();
        PrizeVault {
            version: VAULT_VERSION,
            bump: 255,
            status,
            authority: Pubkey::new_unique(),
            treasury: Pubkey::new_unique(),
            collection: Pubkey::new_unique(),
            switchboard_queue: Pubkey::new_unique(),
            randomness_account: Pubkey::new_unique(),
            randomness_authority: Pubkey::new_unique(),
            randomness_oracle: Pubkey::new_unique(),
            randomness_seed_slothash: [5; 32],
            randomness_seed_slot: 42,
            randomness_lut_slot: 40,
            registry_hash: [7; 32],
            winners: [
                Pubkey::new_unique(),
                Pubkey::new_unique(),
                Pubkey::new_unique(),
            ],
            claimed_bitmap: 0,
            recovered_bitmap: 0,
            mint_start_at: 1_000 - MINT_WINDOW_SECONDS,
            draw_eligible_at: 1_000,
            unfunded_abort_at: 1_000 + UNFUNDED_ABORT_GRACE_SECONDS,
            randomness_bound_at: 2_000,
            oracle_timeout_at: 2_000 + ORACLE_FAILURE_WINDOW_SECONDS,
            winners_finalized_at: 3_000,
            claim_deadline: 3_000 + CLAIM_WINDOW_SECONDS,
            randomness_account_bump: 254,
            randomness_authority_bump: 253,
            oracle_initialized: true,
            oracle_closed: false,
            registered_assets,
        }
    }

    #[test]
    fn economics_and_timeouts_are_exact() {
        assert_eq!(PRIZE_COUNT, 3);
        assert_eq!(PRIZE_EACH_LAMPORTS, 5_000_000_000);
        assert_eq!(REQUIRED_RESERVE_LAMPORTS, 15_000_000_000);
        assert_eq!(MINT_WINDOW_SECONDS, 2_592_000);
        assert_eq!(ORACLE_FAILURE_WINDOW_SECONDS, 604_800);
        assert_eq!(CLAIM_WINDOW_SECONDS, 15_552_000);
    }

    #[test]
    fn funding_has_zero_prize_liability_and_bound_has_exactly_fifteen_sol() {
        let mut vault = fixture(VaultStatus::Funding);
        assert_eq!(vault.liability_lamports().unwrap(), 0);
        vault.status = VaultStatus::RandomnessBound;
        assert_eq!(
            vault.liability_lamports().unwrap(),
            REQUIRED_RESERVE_LAMPORTS
        );
    }

    #[test]
    fn randomness_authority_pda_is_bound_to_vault_and_treasury() {
        let vault_a = Pubkey::new_unique();
        let vault_b = Pubkey::new_unique();
        let treasury_a = Pubkey::new_unique();
        let treasury_b = Pubkey::new_unique();
        let a = Pubkey::find_program_address(
            &[
                RANDOMNESS_AUTHORITY_SEED,
                vault_a.as_ref(),
                treasury_a.as_ref(),
            ],
            &crate::ID,
        )
        .0;
        let b = Pubkey::find_program_address(
            &[
                RANDOMNESS_AUTHORITY_SEED,
                vault_b.as_ref(),
                treasury_a.as_ref(),
            ],
            &crate::ID,
        )
        .0;
        let c = Pubkey::find_program_address(
            &[
                RANDOMNESS_AUTHORITY_SEED,
                vault_a.as_ref(),
                treasury_b.as_ref(),
            ],
            &crate::ID,
        )
        .0;
        assert_ne!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn winner_derivation_is_deterministic_distinct_and_in_range() {
        let vault = Pubkey::new_unique();
        for eligible_count in [3usize, 4, 69, 351, 420] {
            for seed in 0u8..64 {
                let randomness = [seed; 32];
                let first =
                    derive_winner_indexes(&randomness, &vault, &[9; 32], 99, eligible_count)
                        .unwrap();
                let second =
                    derive_winner_indexes(&randomness, &vault, &[9; 32], 99, eligible_count)
                        .unwrap();
                assert_eq!(first, second);
                assert!(first.iter().all(|index| *index < eligible_count));
                assert_ne!(first[0], first[1]);
                assert_ne!(first[0], first[2]);
                assert_ne!(first[1], first[2]);
            }
        }
    }

    #[test]
    fn registry_hash_binds_order_and_membership() {
        let a = Pubkey::new_unique();
        let b = Pubkey::new_unique();
        assert_ne!(hash_registry(&[a, b]), hash_registry(&[b, a]));
        assert_ne!(hash_registry(&[a]), hash_registry(&[a, b]));
        assert_eq!(hash_registry(&[a, b]), hash_registry(&[a, b]));
    }

    #[test]
    fn bound_state_locks_all_fifteen_sol_and_one_lamport_too_much_fails() {
        let vault = fixture(VaultStatus::RandomnessBound);
        let rent = 1_000_000;
        let balance = rent + REQUIRED_RESERVE_LAMPORTS;
        assert_eq!(vault.withdrawable_lamports(balance, rent).unwrap(), 0);
        assert!(1 > vault.withdrawable_lamports(balance, rent).unwrap());
    }

    #[test]
    fn timeout_paths_are_finite_and_terminal() {
        let mut unfunded = fixture(VaultStatus::Funding);
        assert!(!unfunded.is_terminal());
        unfunded.status = VaultStatus::Aborted;
        assert!(unfunded.is_terminal());

        let mut bound = fixture(VaultStatus::RandomnessBound);
        assert_eq!(
            bound.oracle_timeout_at - bound.randomness_bound_at,
            ORACLE_FAILURE_WINDOW_SECONDS
        );
        bound.status = VaultStatus::Aborted;
        assert_eq!(bound.liability_lamports().unwrap(), 0);
        assert!(bound.randomness_can_close());
    }

    #[test]
    fn every_state_has_a_finite_release_eligibility_timestamp() {
        for status in [
            VaultStatus::Funding,
            VaultStatus::RandomnessBound,
            VaultStatus::WinnersFinalized,
            VaultStatus::Claiming,
            VaultStatus::Complete,
            VaultStatus::Aborted,
        ] {
            let vault = fixture(status);
            assert!(vault.release_eligibility_at() >= 0);
        }
    }

    #[test]
    fn no_sellout_path_uses_the_immutable_timestamp() {
        let mint_start = 50_000;
        let draw_at = mint_start + MINT_WINDOW_SECONDS;
        assert_eq!(draw_at - mint_start, 30 * 24 * 60 * 60);
        assert!(!draw_is_eligible(419, draw_at - 1, draw_at));
        assert!(draw_is_eligible(419, draw_at, draw_at));
        assert!(draw_is_eligible(420, draw_at - 1, draw_at));
    }

    #[test]
    fn revealed_or_mutated_commitment_is_detectable() {
        let vault = fixture(VaultStatus::RandomnessBound);

        let mut committed: RandomnessAccountData = bytemuck::Zeroable::zeroed();
        committed.authority =
            switchboard_on_demand::Pubkey::new_from_array(vault.randomness_authority.to_bytes());
        committed.queue =
            switchboard_on_demand::Pubkey::new_from_array(vault.switchboard_queue.to_bytes());
        committed.seed_slothash = vault.randomness_seed_slothash;
        committed.seed_slot = vault.randomness_seed_slot;
        committed.oracle =
            switchboard_on_demand::Pubkey::new_from_array(vault.randomness_oracle.to_bytes());

        assert!(vault.commitment_matches(&committed));
        assert!(vault.revealed_identity_matches(&committed));
        assert!(require_oracle_abortable(&vault, Some(&committed)).is_ok());

        let mut revealed = committed;
        revealed.oracle = switchboard_on_demand::Pubkey::new_from_array([9; 32]);
        revealed.reveal_slot = 99;
        revealed.value = [8; 32];

        assert!(!vault.commitment_matches(&revealed));
        assert!(vault.revealed_identity_matches(&revealed));
        assert!(require_oracle_abortable(&vault, Some(&revealed)).is_err());

        let mut mutated = revealed;
        mutated.seed_slot += 1;

        assert!(!vault.commitment_matches(&mutated));
        assert!(!vault.revealed_identity_matches(&mutated));
        assert!(require_oracle_abortable(&vault, Some(&mutated)).is_ok());
        assert!(require_oracle_abortable(&vault, None).is_ok());
    }

    #[test]
    fn one_claim_leaves_exactly_ten_sol_locked() {
        let mut vault = fixture(VaultStatus::WinnersFinalized);
        let now = vault.claim_deadline - 1;
        assert_eq!(vault.require_claimable(0, now).unwrap(), 0);
        assert_eq!(vault.liability_after_terminal(0).unwrap(), 10_000_000_000);
        vault.mark_claimed(0).unwrap();
        assert_eq!(vault.claimed_bitmap, 0b001);
        assert_eq!(vault.liability_lamports().unwrap(), 10_000_000_000);
    }

    #[test]
    fn repeated_claim_and_invalid_positions_are_rejected() {
        let mut vault = fixture(VaultStatus::WinnersFinalized);
        vault.mark_claimed(1).unwrap();
        assert!(vault
            .require_claimable(1, vault.claim_deadline - 1)
            .is_err());
        assert!(vault.mark_claimed(1).is_err());
        assert!(vault
            .require_claimable(3, vault.claim_deadline - 1)
            .is_err());
        assert!(vault
            .require_recoverable(255, vault.claim_deadline)
            .is_err());
    }

    #[test]
    fn exact_deadline_switches_claim_to_recovery() {
        let vault = fixture(VaultStatus::WinnersFinalized);
        assert!(vault
            .require_recoverable(0, vault.claim_deadline - 1)
            .is_err());
        assert!(vault.require_claimable(0, vault.claim_deadline).is_err());
        assert!(vault.require_recoverable(0, vault.claim_deadline).is_ok());
    }

    #[test]
    fn claimed_prize_can_never_be_recovered() {
        let mut vault = fixture(VaultStatus::WinnersFinalized);
        vault.mark_claimed(2).unwrap();
        assert!(vault.require_recoverable(2, vault.claim_deadline).is_err());
        assert_eq!(vault.claimed_bitmap & vault.recovered_bitmap, 0);
    }

    #[test]
    fn all_claimed_or_recovered_positions_complete_without_overlap() {
        let mut vault = fixture(VaultStatus::WinnersFinalized);
        vault.mark_claimed(0).unwrap();
        vault.mark_recovered(1).unwrap();
        vault.mark_recovered(2).unwrap();
        assert_eq!(vault.claimed_bitmap, 0b001);
        assert_eq!(vault.recovered_bitmap, 0b110);
        assert_eq!(vault.claimed_bitmap & vault.recovered_bitmap, 0);
        assert_eq!(vault.status, VaultStatus::Complete);
        assert_eq!(vault.liability_lamports().unwrap(), 0);
    }

    #[test]
    fn surplus_math_allows_exact_surplus_but_not_one_more_lamport() {
        let vault = fixture(VaultStatus::WinnersFinalized);
        let rent = 1_000_000;
        let surplus = 123_456;
        let balance = rent + REQUIRED_RESERVE_LAMPORTS + surplus;
        let available = vault.withdrawable_lamports(balance, rent).unwrap();
        assert_eq!(available, surplus);
        assert!(surplus <= available);
        assert!(surplus + 1 > available);
    }

    #[test]
    fn terminal_vault_close_is_not_blocked_by_external_oracle_cleanup() {
        let mut vault = fixture(VaultStatus::Complete);
        assert!(vault.is_terminal());
        assert!(vault.oracle_initialized && !vault.oracle_closed);
        assert_eq!(vault.release_eligibility_at(), 0);
        vault.oracle_closed = true;
        assert!(vault.oracle_closed);
    }

    #[test]
    fn account_space_handles_full_420_asset_registry() {
        assert_eq!(PrizeVault::space_for_asset_count(0), 477);
        assert_eq!(PrizeVault::space_for_asset_count(420), 13_917);
        assert_eq!(
            PrizeVault::space_for_asset_count(420) - PrizeVault::space_for_asset_count(419),
            32
        );
    }
}
