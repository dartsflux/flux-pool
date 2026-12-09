use anchor_lang::prelude::*;
use anchor_spl::token::{self, Token, TokenAccount, Transfer};

use crate::constants::*;
use crate::errors::PoolError;
use crate::events::Entered;
use crate::instructions::shared::now;
use crate::state::{Entry, Pool, PoolStatus};

#[derive(Accounts)]
pub struct Enter<'info> {
    /// Pays the entry account's rent and gets it back when the entry closes.
    #[account(mut)]
    pub payer: Signer<'info>,
    /// The pool's authority co-signs every entry, so only entries it built exist.
    pub authority: Signer<'info>,
    pub entrant: Signer<'info>,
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
        space = 8 + Entry::INIT_SPACE,
        seeds = [ENTRY_SEED, pool.key().as_ref(), entrant.key().as_ref()],
        bump
    )]
    pub entry: Account<'info, Entry>,
    /// The entrant's token account the fee is paid from.
    #[account(
        mut,
        token::mint = pool.mint,
        token::authority = entrant,
    )]
    pub source: Account<'info, TokenAccount>,
    #[account(
        mut,
        seeds = [VAULT_SEED, pool.key().as_ref()],
        bump = pool.vault_bump,
    )]
    pub vault: Account<'info, TokenAccount>,
    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

pub fn handle_enter(ctx: Context<Enter>) -> Result<()> {
    let pool = &mut ctx.accounts.pool;
    require!(pool.is_open_for_entries(), PoolError::NotOpen);
    require!(now()? < pool.deadline, PoolError::DeadlinePassed);
    require!(pool.entrants < pool.max_entrants, PoolError::PoolFull);

    let amount = pool.entry_fee;
    token::transfer(
        CpiContext::new(
            ctx.accounts.token_program.key(),
            Transfer {
                from: ctx.accounts.source.to_account_info(),
                to: ctx.accounts.vault.to_account_info(),
                authority: ctx.accounts.entrant.to_account_info(),
            },
        ),
        amount,
    )?;

    pool.entrants = pool.entrants.checked_add(1).ok_or(PoolError::Overflow)?;
    pool.status = PoolStatus::Frozen;

    let entry = &mut ctx.accounts.entry;
    entry.set_inner(Entry {
        pool: pool.key(),
        wallet: ctx.accounts.entrant.key(),
        rent_payer: ctx.accounts.payer.key(),
        amount,
        bump: ctx.bumps.entry,
    });

    emit!(Entered {
        pool: pool.key(),
        entry: entry.key(),
        wallet: entry.wallet,
        amount,
        entrants: pool.entrants,
    });
    Ok(())
}
