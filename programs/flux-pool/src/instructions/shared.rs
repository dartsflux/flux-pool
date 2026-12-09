use anchor_lang::prelude::*;
use anchor_spl::token::{self, CloseAccount, Token, TokenAccount, Transfer};

use crate::constants::POOL_SEED;
use crate::events::PoolClosed;
use crate::state::{Pool, PoolStatus};

/// Moves `amount` out of the vault, signed by the pool address.
pub fn transfer_from_vault<'info>(
    token_program: &Program<'info, Token>,
    pool: &Account<'info, Pool>,
    vault: &Account<'info, TokenAccount>,
    to: AccountInfo<'info>,
    amount: u64,
) -> Result<()> {
    if amount == 0 {
        return Ok(());
    }
    let id = pool.id.to_le_bytes();
    let seeds: &[&[u8]] = &[POOL_SEED, pool.authority.as_ref(), &id, &[pool.bump]];
    let signer: &[&[&[u8]]] = &[seeds];
    token::transfer(
        CpiContext::new_with_signer(
            token_program.key(),
            Transfer {
                from: vault.to_account_info(),
                to,
                authority: pool.to_account_info(),
            },
            signer,
        ),
        amount,
    )
}

/// Closes the (empty) vault, its rent going to the pool's rent payer, and marks the pool closed.
pub fn close_vault<'info>(
    token_program: &Program<'info, Token>,
    pool: &mut Account<'info, Pool>,
    vault: &Account<'info, TokenAccount>,
    rent_receiver: AccountInfo<'info>,
) -> Result<()> {
    let id = pool.id.to_le_bytes();
    let bump = [pool.bump];
    let seeds: &[&[u8]] = &[POOL_SEED, pool.authority.as_ref(), &id, &bump];
    let signer: &[&[&[u8]]] = &[seeds];
    token::close_account(CpiContext::new_with_signer(
        token_program.key(),
        CloseAccount {
            account: vault.to_account_info(),
            destination: rent_receiver,
            authority: pool.to_account_info(),
        },
        signer,
    ))?;
    pool.status = PoolStatus::Closed;
    emit!(PoolClosed { pool: pool.key() });
    Ok(())
}

pub fn now() -> Result<i64> {
    Ok(Clock::get()?.unix_timestamp)
}
