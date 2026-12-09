use anchor_lang::prelude::*;
use anchor_spl::token::{Mint, Token, TokenAccount};

use crate::constants::*;
use crate::errors::PoolError;
use crate::events::PoolCreated;
use crate::instructions::shared::now;
use crate::state::{Pool, PoolStatus};

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Debug)]
pub struct CreatePoolParams {
    pub entry_fee: u64,
    /// Share of the pot per place, in basis points, first place first. 1 to 16 places.
    pub place_bps: Vec<u16>,
    pub cut_bps: u16,
    pub organiser: Pubkey,
    pub guardian: Pubkey,
    pub deadline: i64,
    pub settle_by: i64,
    pub payout_delay_secs: u32,
    pub min_entrants: u32,
    pub max_entrants: u32,
}

#[derive(Accounts)]
#[instruction(id: u64)]
pub struct CreatePool<'info> {
    /// Pays the rent of the pool and the vault, and gets the vault's rent back at the end.
    #[account(mut)]
    pub payer: Signer<'info>,
    pub authority: Signer<'info>,
    #[account(
        init,
        payer = payer,
        space = 8 + Pool::INIT_SPACE,
        seeds = [POOL_SEED, authority.key().as_ref(), &id.to_le_bytes()],
        bump
    )]
    pub pool: Account<'info, Pool>,
    /// A classic SPL Token mint: `Account<Mint>` checks the owner is the classic Token program,
    /// so a Token-2022 mint is refused here.
    pub mint: Account<'info, Mint>,
    #[account(
        init,
        payer = payer,
        seeds = [VAULT_SEED, pool.key().as_ref()],
        bump,
        token::mint = mint,
        token::authority = pool,
        token::token_program = token_program,
    )]
    pub vault: Account<'info, TokenAccount>,
    pub token_program: Program<'info, Token>,
    pub system_program: Program<'info, System>,
}

pub fn handle_create(ctx: Context<CreatePool>, id: u64, params: CreatePoolParams) -> Result<()> {
    let now = now()?;
    require!(params.entry_fee > 0, PoolError::ZeroFee);
    let places = params.place_bps.len();
    require!(
        places >= 1 && places <= MAX_PLACES as usize,
        PoolError::BadPlaceCount
    );
    let table: u64 = params.place_bps.iter().map(|b| *b as u64).sum();
    require!(
        table + params.cut_bps as u64 <= BPS_DENOMINATOR as u64,
        PoolError::SharesOverHundredPercent
    );
    require!(
        params.min_entrants >= 1 && params.max_entrants >= params.min_entrants,
        PoolError::BadEntrantLimits
    );
    require!(params.deadline > now, PoolError::DeadlineNotInFuture);
    require!(
        params.settle_by > params.deadline,
        PoolError::SettleByBeforeDeadline
    );
    require!(
        params.guardian != Pubkey::default() && params.organiser != Pubkey::default(),
        PoolError::ZeroKey
    );
    require!(
        params.guardian != ctx.accounts.authority.key(),
        PoolError::GuardianIsAuthority
    );

    let mut place_bps = [0u16; MAX_PLACES as usize];
    place_bps[..places].copy_from_slice(&params.place_bps);

    let pool = &mut ctx.accounts.pool;
    pool.set_inner(Pool {
        authority: ctx.accounts.authority.key(),
        guardian: params.guardian,
        mint: ctx.accounts.mint.key(),
        organiser: params.organiser,
        rent_payer: ctx.accounts.payer.key(),
        id,
        entry_fee: params.entry_fee,
        place_count: places as u8,
        place_bps,
        cut_bps: params.cut_bps,
        deadline: params.deadline,
        settle_by: params.settle_by,
        payout_delay_secs: params.payout_delay_secs,
        min_entrants: params.min_entrants,
        max_entrants: params.max_entrants,
        entrants: 0,
        status: PoolStatus::Open,
        bump: ctx.bumps.pool,
        vault_bump: ctx.bumps.vault,
    });

    emit!(PoolCreated {
        pool: pool.key(),
        authority: pool.authority,
        id,
        mint: pool.mint,
        entry_fee: pool.entry_fee,
        deadline: pool.deadline,
        settle_by: pool.settle_by,
        min_entrants: pool.min_entrants,
        max_entrants: pool.max_entrants,
    });
    Ok(())
}
