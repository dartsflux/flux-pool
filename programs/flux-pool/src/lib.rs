//! flux-pool: a USDC (classic SPL Token) escrow pool for competition entry fees and two-player
//! challenges. Money leaves a vault only back to the wallet that paid it, to entrants by the
//! pool's prize table, or as the organiser's cut to the organiser's wallet. See README.md.

pub mod constants;
pub mod errors;
pub mod events;
pub mod instructions;
pub mod state;

use anchor_lang::prelude::*;

pub use constants::*;
pub use instructions::*;
pub use state::*;

declare_id!("8dVFT16qH8t31NPobfPGTRZHvjqVHc1eB2qHdRBpqNee");

#[program]
pub mod flux_pool {
    use super::*;

    /// Creates a pool and its vault. Every field is fixed from here on.
    pub fn create_pool(ctx: Context<CreatePool>, id: u64, params: CreatePoolParams) -> Result<()> {
        instructions::create::handle_create(ctx, id, params)
    }

    /// Pays the entry fee into the vault. Signed by the entrant and the pool's authority.
    pub fn enter(ctx: Context<Enter>) -> Result<()> {
        instructions::enter::handle_enter(ctx)
    }

    /// The entrant takes their fee back, before the deadline and before the pool is locked.
    pub fn withdraw(ctx: Context<Withdraw>) -> Result<()> {
        instructions::refund::handle_withdraw(ctx)
    }

    /// Closes enter and withdraw for good (authority).
    pub fn lock(ctx: Context<Lock>) -> Result<()> {
        instructions::lock::handle_lock(ctx)
    }

    /// The authority refunds one entry, any time before the standings are posted.
    pub fn refund_entry(ctx: Context<RefundEntry>) -> Result<()> {
        instructions::refund::handle_refund_entry(ctx)
    }

    /// Calls the pool off. Who may: see `handle_void`.
    pub fn void(ctx: Context<Void>) -> Result<()> {
        instructions::void::handle_void(ctx)
    }

    /// Anyone refunds one entry of a voided pool, to a token account of the entry's wallet.
    pub fn refund_voided(ctx: Context<RefundVoided>) -> Result<()> {
        instructions::refund::handle_refund_voided(ctx)
    }

    /// Posts the final standings as rank groups plus a hash of the full standings (authority).
    pub fn begin_settlement(
        ctx: Context<BeginSettlement>,
        standings_hash: [u8; 32],
        groups: Vec<RankGroupInput>,
    ) -> Result<()> {
        instructions::settle::handle_begin_settlement(ctx, standings_hash, groups)
    }

    /// Withdraws a posting before any payment (guardian or authority); back to Locked.
    pub fn cancel_settlement(ctx: Context<CancelSettlement>) -> Result<()> {
        instructions::settle::handle_cancel_settlement(ctx)
    }

    /// Pays one entry its group's share, after the payout delay (authority).
    pub fn pay(ctx: Context<Pay>, group_index: u8) -> Result<()> {
        instructions::settle::handle_pay(ctx, group_index)
    }

    /// Organiser cut, remainder to first place, vault closed (authority).
    pub fn finish_settlement(ctx: Context<FinishSettlement>) -> Result<()> {
        instructions::settle::handle_finish_settlement(ctx)
    }

    /// Returns the rent of an unpaid entry once the pool is closed (anyone).
    pub fn close_entry(ctx: Context<CloseEntry>) -> Result<()> {
        instructions::settle::handle_close_entry(ctx)
    }
}
