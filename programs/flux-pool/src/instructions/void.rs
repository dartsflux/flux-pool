use anchor_lang::prelude::*;
use anchor_spl::token::{Token, TokenAccount};

use crate::constants::*;
use crate::errors::PoolError;
use crate::events::PoolVoided;
use crate::instructions::shared::{close_vault, now};
use crate::state::{Pool, PoolStatus};

#[derive(Accounts)]
pub struct Void<'info> {
    pub caller: Signer<'info>,
    #[account(
        mut,
        seeds = [POOL_SEED, pool.authority.as_ref(), &pool.id.to_le_bytes()],
        bump = pool.bump,
    )]
    pub pool: Account<'info, Pool>,
    #[account(
        mut,
        seeds = [VAULT_SEED, pool.key().as_ref()],
        bump = pool.vault_bump,
    )]
    pub vault: Account<'info, TokenAccount>,
    /// CHECK: must equal `pool.rent_payer`; receives the vault's rent if the pool has no entries.
    #[account(mut, address = pool.rent_payer)]
    pub pool_rent_payer: UncheckedAccount<'info>,
    pub token_program: Program<'info, Token>,
}

/// Who may void:
/// - the authority or the guardian, while the standings are not posted;
/// - anyone, once the deadline has passed with fewer than the minimum entrants (before posting);
/// - anyone, once settle-by has passed and no prize has been paid (posted or not).
pub fn handle_void(ctx: Context<Void>) -> Result<()> {
    let now = now()?;
    let pool = &mut ctx.accounts.pool;
    let caller = ctx.accounts.caller.key();

    require!(
        !matches!(pool.status, PoolStatus::Voided | PoolStatus::Closed),
        PoolError::AlreadyFinished
    );
    let before_settlement = pool.is_before_settlement();
    let unpaid = before_settlement || pool.status == PoolStatus::Posted;
    let privileged = caller == pool.authority || caller == pool.guardian;

    let allowed = (privileged && before_settlement)
        || (before_settlement && now >= pool.deadline && pool.entrants < pool.min_entrants)
        || (unpaid && now > pool.settle_by);
    if !allowed {
        if !before_settlement {
            return err!(PoolError::SettlementStarted);
        }
        return err!(PoolError::VoidNotAllowed);
    }

    pool.status = PoolStatus::Voided;
    emit!(PoolVoided {
        pool: pool.key(),
        by: caller,
        entrants: pool.entrants,
    });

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
