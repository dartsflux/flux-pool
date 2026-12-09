use anchor_lang::prelude::*;

use crate::state::RankGroupInput;

#[event]
pub struct PoolCreated {
    pub pool: Pubkey,
    pub authority: Pubkey,
    pub id: u64,
    pub mint: Pubkey,
    pub entry_fee: u64,
    pub deadline: i64,
    pub settle_by: i64,
    pub min_entrants: u32,
    pub max_entrants: u32,
}

#[event]
pub struct Entered {
    pub pool: Pubkey,
    pub entry: Pubkey,
    pub wallet: Pubkey,
    pub amount: u64,
    pub entrants: u32,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum RefundReason {
    /// The entrant withdrew before the deadline.
    Withdrawn,
    /// The authority refunded the entry before settlement.
    ByAuthority,
    /// The pool was voided.
    Voided,
}

#[event]
pub struct EntryRefunded {
    pub pool: Pubkey,
    pub entry: Pubkey,
    pub wallet: Pubkey,
    pub destination: Pubkey,
    pub amount: u64,
    pub reason: RefundReason,
    pub entrants: u32,
}

#[event]
pub struct PoolLocked {
    pub pool: Pubkey,
    pub entrants: u32,
}

#[event]
pub struct PoolVoided {
    pub pool: Pubkey,
    pub by: Pubkey,
    pub entrants: u32,
}

#[event]
pub struct SettlementBegun {
    pub pool: Pubkey,
    pub standings_hash: [u8; 32],
    pub groups: Vec<RankGroupInput>,
    pub pot: u64,
    pub cut: u64,
    pub posted_at: i64,
    pub payable_from: i64,
}

#[event]
pub struct SettlementCancelled {
    pub pool: Pubkey,
    pub by: Pubkey,
}

#[event]
pub struct EntryPaid {
    pub pool: Pubkey,
    pub entry: Pubkey,
    pub wallet: Pubkey,
    pub destination: Pubkey,
    pub group_index: u8,
    pub rank: u32,
    pub amount: u64,
}

#[event]
pub struct SettlementFinished {
    pub pool: Pubkey,
    pub cut: u64,
    pub organiser_destination: Option<Pubkey>,
    pub remainder: u64,
    pub first_place_destination: Pubkey,
    pub all_paid: bool,
}

#[event]
pub struct EntryClosed {
    pub pool: Pubkey,
    pub entry: Pubkey,
    pub wallet: Pubkey,
}

#[event]
pub struct PoolClosed {
    pub pool: Pubkey,
}
