//! The three ways an entry fee goes back to the wallet that paid it:
//! withdraw (the entrant, while open), refund_entry (the authority, before settlement),
//! refund_voided (anyone, on a voided pool). All three send exactly the amount the entry paid,
//! only to a token account of the pool's mint owned by the entry's wallet, and close the entry
//! to the account that paid its rent.

use anchor_lang::prelude::*;
use anchor_spl::token::{Token, TokenAccount};

use crate::constants::*;
use crate::errors::PoolError;
use crate::events::{EntryRefunded, RefundReason};
use crate::instructions::shared::{close_vault, now, transfer_from_vault};
use crate::state::{Entry, Pool, PoolStatus};

fn refund<'info>(
    token_program: &Program<'info, Token>,
    pool: &mut Account<'info, Pool>,
    vault: &Account<'info, TokenAccount>,
    entry: &Account<'info, Entry>,
    destination: &Account<'info, TokenAccount>,
    reason: RefundReason,
) -> Result<()> {
    transfer_from_vault(
        token_program,
        pool,
        vault,
        destination.to_account_info(),
        entry.amount,
    )?;
    pool.entrants = pool.entrants.checked_sub(1).ok_or(PoolError::Overflow)?;
    emit!(EntryRefunded {
        pool: pool.key(),
        entry: entry.key(),
        wallet: entry.wallet,
        destination: destination.key(),
        amount: entry.amount,
        reason,
        entrants: pool.entrants,
    });
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// withdraw

#[derive(Accounts)]
pub struct Withdraw<'info> {
    pub entrant: Signer<'info>,
    #[account(
        mut,
        seeds = [POOL_SEED, pool.authority.as_ref(), &pool.id.to_le_bytes()],
        bump = pool.bump,
    )]
    pub pool: Account<'info, Pool>,
    #[account(
        mut,
        seeds = [ENTRY_SEED, pool.key().as_ref(), entrant.key().as_ref()],
        bump = entry.bump,
        has_one = pool,
        has_one = rent_payer,
        close = rent_payer,
    )]
    pub entry: Account<'info, Entry>,
    /// CHECK: must equal `entry.rent_payer` (has_one); only receives lamports.
    #[account(mut)]
    pub rent_payer: UncheckedAccount<'info>,
    #[account(
        mut,
        seeds = [VAULT_SEED, pool.key().as_ref()],
        bump = pool.vault_bump,
    )]
    pub vault: Account<'info, TokenAccount>,
    #[account(
        mut,
        token::mint = pool.mint,
        token::authority = entry.wallet,
    )]
    pub destination: Account<'info, TokenAccount>,
    pub token_program: Program<'info, Token>,
}

pub fn handle_withdraw(ctx: Context<Withdraw>) -> Result<()> {
    let pool = &mut ctx.accounts.pool;
    require!(pool.is_open_for_entries(), PoolError::NotOpen);
    require!(now()? < pool.deadline, PoolError::DeadlinePassed);
    refund(
        &ctx.accounts.token_program,
        pool,
        &ctx.accounts.vault,
        &ctx.accounts.entry,
        &ctx.accounts.destination,
        RefundReason::Withdrawn,
    )
}

// ---------------------------------------------------------------------------------------------
// refund_entry

#[derive(Accounts)]
pub struct RefundEntry<'info> {
    pub authority: Signer<'info>,
    #[account(
        mut,
        seeds = [POOL_SEED, pool.authority.as_ref(), &pool.id.to_le_bytes()],
        bump = pool.bump,
        has_one = authority,
    )]
    pub pool: Account<'info, Pool>,
    #[account(
        mut,
        seeds = [ENTRY_SEED, pool.key().as_ref(), entry.wallet.as_ref()],
        bump = entry.bump,
        has_one = pool,
        has_one = rent_payer,
        close = rent_payer,
    )]
    pub entry: Account<'info, Entry>,
    /// CHECK: must equal `entry.rent_payer` (has_one); only receives lamports.
    #[account(mut)]
    pub rent_payer: UncheckedAccount<'info>,
    #[account(
        mut,
        seeds = [VAULT_SEED, pool.key().as_ref()],
        bump = pool.vault_bump,
    )]
    pub vault: Account<'info, TokenAccount>,
    #[account(
        mut,
        token::mint = pool.mint,
        token::authority = entry.wallet,
    )]
    pub destination: Account<'info, TokenAccount>,
    pub token_program: Program<'info, Token>,
}

pub fn handle_refund_entry(ctx: Context<RefundEntry>) -> Result<()> {
    let pool = &mut ctx.accounts.pool;
    require!(pool.is_before_settlement(), PoolError::SettlementStarted);
    refund(
        &ctx.accounts.token_program,
        pool,
        &ctx.accounts.vault,
        &ctx.accounts.entry,
        &ctx.accounts.destination,
        RefundReason::ByAuthority,
    )
}

// ---------------------------------------------------------------------------------------------
// refund_voided

#[derive(Accounts)]
pub struct RefundVoided<'info> {
    /// Anyone may refund entries of a voided pool; the money can only go to the entry's wallet.
    pub caller: Signer<'info>,
    #[account(
        mut,
        seeds = [POOL_SEED, pool.authority.as_ref(), &pool.id.to_le_bytes()],
        bump = pool.bump,
    )]
    pub pool: Account<'info, Pool>,
    #[account(
        mut,
        seeds = [ENTRY_SEED, pool.key().as_ref(), entry.wallet.as_ref()],
        bump = entry.bump,
        has_one = pool,
        has_one = rent_payer,
        close = rent_payer,
    )]
    pub entry: Account<'info, Entry>,
    /// CHECK: must equal `entry.rent_payer` (has_one); only receives lamports.
    #[account(mut)]
    pub rent_payer: UncheckedAccount<'info>,
    #[account(
        mut,
        seeds = [VAULT_SEED, pool.key().as_ref()],
        bump = pool.vault_bump,
    )]
    pub vault: Account<'info, TokenAccount>,
    #[account(
        mut,
        token::mint = pool.mint,
        token::authority = entry.wallet,
    )]
    pub destination: Account<'info, TokenAccount>,
    /// CHECK: must equal `pool.rent_payer`; receives the vault's rent when the last entry is refunded.
    #[account(mut, address = pool.rent_payer)]
    pub pool_rent_payer: UncheckedAccount<'info>,
    pub token_program: Program<'info, Token>,
}

pub fn handle_refund_voided(ctx: Context<RefundVoided>) -> Result<()> {
    let pool = &mut ctx.accounts.pool;
    require!(pool.status == PoolStatus::Voided, PoolError::NotVoided);
    refund(
        &ctx.accounts.token_program,
        pool,
        &ctx.accounts.vault,
        &ctx.accounts.entry,
        &ctx.accounts.destination,
        RefundReason::Voided,
    )?;
    ctx.accounts.vault.reload()?;
    if pool.entrants == 0 && ctx.accounts.vault.amount == 0 {
        close_vault(
            &ctx.accounts.token_program,
            pool,
            &ctx.accounts.vault,
            ctx.accounts.pool_rent_payer.to_account_info(),
        )?;
    }
    Ok(())
}
