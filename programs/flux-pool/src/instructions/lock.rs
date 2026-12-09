use anchor_lang::prelude::*;

use crate::constants::*;
use crate::errors::PoolError;
use crate::events::PoolLocked;
use crate::state::{Pool, PoolStatus};

#[derive(Accounts)]
pub struct Lock<'info> {
    pub authority: Signer<'info>,
    #[account(
        mut,
        seeds = [POOL_SEED, pool.authority.as_ref(), &pool.id.to_le_bytes()],
        bump = pool.bump,
        has_one = authority,
    )]
    pub pool: Account<'info, Pool>,
}

/// Closes enter and withdraw for good. There is no unlock.
pub fn handle_lock(ctx: Context<Lock>) -> Result<()> {
    let pool = &mut ctx.accounts.pool;
    require!(pool.is_open_for_entries(), PoolError::NotOpen);
    pool.status = PoolStatus::Locked;
    emit!(PoolLocked {
        pool: pool.key(),
        entrants: pool.entrants,
    });
    Ok(())
}
