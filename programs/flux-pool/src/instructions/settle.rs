//! Settlement: begin (post the standings), cancel (during the delay, before any payment),
//! pay (one entry per instruction), finish (organiser cut, remainder to first place, close the
//! vault), and close_entry (return the rent of an entry that was not paid).

use anchor_lang::prelude::*;
use anchor_spl::token::{Token, TokenAccount};

use crate::constants::*;
use crate::errors::PoolError;
use crate::events::{EntryClosed, EntryPaid, SettlementBegun, SettlementCancelled, SettlementFinished};
use crate::instructions::shared::{close_vault, now, transfer_from_vault};
use crate::state::{Entry, Pool, PoolStatus, RankGroup, RankGroupInput, Settlement};

/// floor(pot x bps / 10_000 / count), in u128 with checks.
pub fn per_head(pot: u64, bps: u64, count: u32) -> Result<u64> {
    let v = (pot as u128)
        .checked_mul(bps as u128)
        .ok_or(PoolError::Overflow)?
        / BPS_DENOMINATOR as u128
        / count as u128;
    u64::try_from(v).map_err(|_| error!(PoolError::Overflow))
}

// ---------------------------------------------------------------------------------------------
// begin_settlement

#[derive(Accounts)]
pub struct BeginSettlement<'info> {
    #[account(mut)]
    pub payer: Signer<'info>,
    pub authority: Signer<'info>,
    #[account(
        mut,
        seeds = [POOL_SEED, pool.authority.as_ref(), &pool.id.to_le_bytes()],
        bump = pool.bump,
        has_one = authority,
    )]
    pub pool: Account<'info, Pool>,
    #[account(
        init,
        payer = payer,
        space = 8 + Settlement::INIT_SPACE,
        seeds = [SETTLEMENT_SEED, pool.key().as_ref()],
        bump
    )]
    pub settlement: Account<'info, Settlement>,
    #[account(
        seeds = [VAULT_SEED, pool.key().as_ref()],
        bump = pool.vault_bump,
    )]
    pub vault: Account<'info, TokenAccount>,
    pub system_program: Program<'info, System>,
}

pub fn handle_begin_settlement(
    ctx: Context<BeginSettlement>,
    standings_hash: [u8; 32],
    groups: Vec<RankGroupInput>,
) -> Result<()> {
    let now = now()?;
    let pool = &mut ctx.accounts.pool;
    require!(pool.status == PoolStatus::Locked, PoolError::NotLocked);
    require!(pool.entrants >= pool.min_entrants, PoolError::BelowMinimum);
    require!(
        !groups.is_empty() && groups.len() <= MAX_PLACES as usize,
        PoolError::BadGroupCount
    );
    require!(groups[0].rank == 1, PoolError::NoFirstPlace);

    let pot = (pool.entry_fee as u128)
        .checked_mul(pool.entrants as u128)
        .ok_or(PoolError::Overflow)?;
    let pot = u64::try_from(pot).map_err(|_| error!(PoolError::Overflow))?;
    require!(ctx.accounts.vault.amount >= pot, PoolError::VaultShort);

    let mut stored = [RankGroup::default(); MAX_PLACES as usize];
    let mut next_rank: u64 = 1;
    let mut total: u64 = 0;
    for (i, g) in groups.iter().enumerate() {
        require!(
            g.count >= 1 && g.rank as u64 == next_rank,
            PoolError::GroupsNotContiguous
        );
        next_rank += g.count as u64;
        total += g.count as u64;
        require!(total <= pool.entrants as u64, PoolError::GroupsExceedEntrants);
        stored[i] = RankGroup {
            rank: g.rank,
            count: g.count,
            remaining: g.count,
            per_head: per_head(pot, pool.bps_for_places(g.rank, g.count), g.count)?,
        };
    }
    let cut = per_head(pot, pool.cut_bps as u64, 1)?;

    let settlement = &mut ctx.accounts.settlement;
    settlement.set_inner(Settlement {
        pool: pool.key(),
        rent_payer: ctx.accounts.payer.key(),
        standings_hash,
        posted_at: now,
        pot,
        cut,
        group_count: groups.len() as u8,
        groups: stored,
        payments: 0,
        paid_total: 0,
        first_place_recipient: None,
        bump: ctx.bumps.settlement,
    });
    pool.status = PoolStatus::Posted;

    emit!(SettlementBegun {
        pool: pool.key(),
        standings_hash,
        groups,
        pot,
        cut,
        posted_at: now,
        payable_from: now.saturating_add(pool.payout_delay_secs as i64),
    });
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// cancel_settlement

#[derive(Accounts)]
pub struct CancelSettlement<'info> {
    /// The pool's guardian or its authority.
    pub caller: Signer<'info>,
    #[account(
        mut,
        seeds = [POOL_SEED, pool.authority.as_ref(), &pool.id.to_le_bytes()],
        bump = pool.bump,
    )]
    pub pool: Account<'info, Pool>,
    #[account(
        mut,
        seeds = [SETTLEMENT_SEED, pool.key().as_ref()],
        bump = settlement.bump,
        has_one = pool,
        has_one = rent_payer,
        close = rent_payer,
    )]
    pub settlement: Account<'info, Settlement>,
    /// CHECK: must equal `settlement.rent_payer` (has_one); only receives lamports.
    #[account(mut)]
    pub rent_payer: UncheckedAccount<'info>,
}

/// Withdraws a posting that no payment has used yet; the pool goes back to `Locked`.
pub fn handle_cancel_settlement(ctx: Context<CancelSettlement>) -> Result<()> {
    let pool = &mut ctx.accounts.pool;
    let caller = ctx.accounts.caller.key();
    require!(
        caller == pool.guardian || caller == pool.authority,
        PoolError::NotAuthorityOrGuardian
    );
    require!(pool.status == PoolStatus::Posted, PoolError::NotPosted);
    pool.status = PoolStatus::Locked;
    emit!(SettlementCancelled {
        pool: pool.key(),
        by: caller,
    });
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// pay

#[derive(Accounts)]
pub struct Pay<'info> {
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
        seeds = [SETTLEMENT_SEED, pool.key().as_ref()],
        bump = settlement.bump,
        has_one = pool,
    )]
    pub settlement: Account<'info, Settlement>,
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

/// Pays one entry as a member of one rank group. The amount is the group's per-head share,
/// computed at begin; the entry is closed so it can never be paid twice.
pub fn handle_pay(ctx: Context<Pay>, group_index: u8) -> Result<()> {
    let now = now()?;
    let pool = &mut ctx.accounts.pool;
    let settlement = &mut ctx.accounts.settlement;
    require!(
        matches!(pool.status, PoolStatus::Posted | PoolStatus::Settling),
        PoolError::NotSettling
    );
    let payable_from = settlement
        .posted_at
        .checked_add(pool.payout_delay_secs as i64)
        .ok_or(PoolError::Overflow)?;
    require!(now >= payable_from, PoolError::PayoutDelayNotPassed);
    require!(
        group_index < settlement.group_count,
        PoolError::BadGroupIndex
    );
    let group = &mut settlement.groups[group_index as usize];
    require!(group.remaining > 0, PoolError::GroupFull);
    group.remaining -= 1;
    let amount = group.per_head;
    let rank = group.rank;

    transfer_from_vault(
        &ctx.accounts.token_program,
        pool,
        &ctx.accounts.vault,
        ctx.accounts.destination.to_account_info(),
        amount,
    )?;

    settlement.payments = settlement.payments.checked_add(1).ok_or(PoolError::Overflow)?;
    settlement.paid_total = settlement
        .paid_total
        .checked_add(amount)
        .ok_or(PoolError::Overflow)?;
    if rank == 1 && settlement.first_place_recipient.is_none() {
        settlement.first_place_recipient = Some(ctx.accounts.destination.key());
    }
    pool.status = PoolStatus::Settling;

    emit!(EntryPaid {
        pool: pool.key(),
        entry: ctx.accounts.entry.key(),
        wallet: ctx.accounts.entry.wallet,
        destination: ctx.accounts.destination.key(),
        group_index,
        rank,
        amount,
    });
    Ok(())
}

// ---------------------------------------------------------------------------------------------
// finish_settlement

#[derive(Accounts)]
pub struct FinishSettlement<'info> {
    pub authority: Signer<'info>,
    #[account(
        mut,
        seeds = [POOL_SEED, pool.authority.as_ref(), &pool.id.to_le_bytes()],
        bump = pool.bump,
        has_one = authority,
    )]
    pub pool: Account<'info, Pool>,
    #[account(
        seeds = [SETTLEMENT_SEED, pool.key().as_ref()],
        bump = settlement.bump,
        has_one = pool,
    )]
    pub settlement: Account<'info, Settlement>,
    #[account(
        mut,
        seeds = [VAULT_SEED, pool.key().as_ref()],
        bump = pool.vault_bump,
    )]
    pub vault: Account<'info, TokenAccount>,
    /// Receives the organiser cut. Required only when the cut is above zero.
    #[account(
        mut,
        token::mint = pool.mint,
        token::authority = pool.organiser,
    )]
    pub organiser_destination: Option<Account<'info, TokenAccount>>,
    /// Must be the token account recorded when the first rank-1 entry was paid.
    #[account(mut, dup)]
    pub first_place_destination: Account<'info, TokenAccount>,
    /// CHECK: must equal `pool.rent_payer`; receives the vault's rent.
    #[account(mut, address = pool.rent_payer)]
    pub pool_rent_payer: UncheckedAccount<'info>,
    pub token_program: Program<'info, Token>,
}

/// Pays the organiser cut, sends everything still in the vault to first place, closes the vault.
/// Allowed when every group owed money is fully paid, or after settle-by with payments outstanding.
pub fn handle_finish_settlement(ctx: Context<FinishSettlement>) -> Result<()> {
    let now = now()?;
    let pool = &mut ctx.accounts.pool;
    let settlement = &ctx.accounts.settlement;
    require!(pool.status == PoolStatus::Settling, PoolError::NotSettling);
    let all_paid = settlement.all_paid();
    require!(
        all_paid || now > pool.settle_by,
        PoolError::PaymentsOutstanding
    );
    let first = settlement
        .first_place_recipient
        .ok_or(PoolError::FirstPlaceNotPaid)?;
    require_keys_eq!(
        ctx.accounts.first_place_destination.key(),
        first,
        PoolError::WrongFirstPlaceAccount
    );

    let mut organiser_destination = None;
    if settlement.cut > 0 {
        let dest = ctx
            .accounts
            .organiser_destination
            .as_ref()
            .ok_or(PoolError::OrganiserAccountMissing)?;
        transfer_from_vault(
            &ctx.accounts.token_program,
            pool,
            &ctx.accounts.vault,
            dest.to_account_info(),
            settlement.cut,
        )?;
        organiser_destination = Some(dest.key());
    }

    ctx.accounts.vault.reload()?;
    let remainder = ctx.accounts.vault.amount;
    transfer_from_vault(
        &ctx.accounts.token_program,
        pool,
        &ctx.accounts.vault,
        ctx.accounts.first_place_destination.to_account_info(),
        remainder,
    )?;

    emit!(SettlementFinished {
        pool: pool.key(),
        cut: settlement.cut,
        organiser_destination,
        remainder,
        first_place_destination: first,
        all_paid,
    });

    close_vault(
        &ctx.accounts.token_program,
        pool,
        &ctx.accounts.vault,
        ctx.accounts.pool_rent_payer.to_account_info(),
    )
}

// ---------------------------------------------------------------------------------------------
// close_entry

#[derive(Accounts)]
pub struct CloseEntry<'info> {
    /// Anyone: the only effect is returning the entry's rent to whoever paid it.
    pub caller: Signer<'info>,
    #[account(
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
}

/// After a pool is closed, an entry that was never paid (ranked outside the posted groups, or
/// left unpaid at a settle-by finish) still holds rent; this returns it. No tokens move.
pub fn handle_close_entry(ctx: Context<CloseEntry>) -> Result<()> {
    require!(
        ctx.accounts.pool.status == PoolStatus::Closed,
        PoolError::NotClosed
    );
    emit!(EntryClosed {
        pool: ctx.accounts.pool.key(),
        entry: ctx.accounts.entry.key(),
        wallet: ctx.accounts.entry.wallet,
    });
    Ok(())
}
