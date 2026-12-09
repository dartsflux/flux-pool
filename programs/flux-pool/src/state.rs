use anchor_lang::prelude::*;

use crate::constants::MAX_PLACES;

/// Where a pool is in its life. See the README for the transitions.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, Debug, InitSpace)]
pub enum PoolStatus {
    /// Created, nobody has entered yet.
    Open,
    /// At least one entry has been made. Every field is immutable from creation anyway
    /// (there is no update instruction); the status only records that money arrived.
    Frozen,
    /// Entries and withdrawals are closed for good. The authority may still refund an entry.
    Locked,
    /// Standings are posted; no payment made yet. Can be cancelled back to `Locked`.
    Posted,
    /// At least one prize has been paid. No refund path remains.
    Settling,
    /// Called off. Every entry can be refunded by anyone, to its own wallet.
    Voided,
    /// Finished (settled, or voided and fully refunded). The vault is closed.
    Closed,
}

#[account]
#[derive(InitSpace)]
pub struct Pool {
    /// Signs enter, lock, refund_entry, begin/cancel settlement, pay, finish. Part of the address.
    pub authority: Pubkey,
    /// Second key: may void the pool before settlement is posted, and cancel a posting.
    pub guardian: Pubkey,
    /// Token of the pool (classic SPL Token mint).
    pub mint: Pubkey,
    /// Wallet whose token account receives the organiser cut.
    pub organiser: Pubkey,
    /// Paid the pool and vault rent at create; receives the vault's rent when it closes.
    pub rent_payer: Pubkey,
    /// Caller-chosen id, part of the address.
    pub id: u64,
    /// Entry fee in the token's smallest unit.
    pub entry_fee: u64,
    /// Number of places used in `place_bps`.
    pub place_count: u8,
    /// Share of the pot per place, in basis points. Places beyond `place_count` are zero.
    pub place_bps: [u16; MAX_PLACES as usize],
    /// Organiser cut in basis points of the pot.
    pub cut_bps: u16,
    /// Unix time at which entering and withdrawing end.
    pub deadline: i64,
    /// Unix time after which anyone may void an unpaid pool, or finish with payments outstanding.
    pub settle_by: i64,
    /// Seconds between posting the standings and the first allowed payment.
    pub payout_delay_secs: u32,
    pub min_entrants: u32,
    pub max_entrants: u32,
    /// Live entries (decremented by withdraw and refunds; fixed once settlement is posted).
    pub entrants: u32,
    pub status: PoolStatus,
    pub bump: u8,
    pub vault_bump: u8,
}

impl Pool {
    /// Sum of the place shares for places `rank ..= rank + count - 1` (1-based).
    /// Places beyond the table count as zero.
    pub fn bps_for_places(&self, rank: u32, count: u32) -> u64 {
        let first = rank as u64;
        let last = first + count as u64 - 1;
        let table_end = (self.place_count as u64).min(last);
        let mut sum: u64 = 0;
        let mut place = first.max(1);
        while place <= table_end {
            sum += self.place_bps[(place - 1) as usize] as u64;
            place += 1;
        }
        sum
    }

    pub fn is_open_for_entries(&self) -> bool {
        matches!(self.status, PoolStatus::Open | PoolStatus::Frozen)
    }

    /// Before standings are posted: refunds by the authority and voids are still possible.
    pub fn is_before_settlement(&self) -> bool {
        matches!(
            self.status,
            PoolStatus::Open | PoolStatus::Frozen | PoolStatus::Locked
        )
    }
}

#[account]
#[derive(InitSpace)]
pub struct Entry {
    pub pool: Pubkey,
    /// The entrant's wallet. Every refund or prize goes to a token account it owns.
    pub wallet: Pubkey,
    /// Paid this account's rent; receives it back when the entry closes.
    pub rent_payer: Pubkey,
    /// Tokens paid in (always the pool's fee); exactly this comes back on a refund.
    pub amount: u64,
    pub bump: u8,
}

/// A run of tied (or single) ranks: `count` players sharing places `rank ..= rank + count - 1`.
#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, Debug, Default, InitSpace)]
pub struct RankGroupInput {
    pub rank: u32,
    pub count: u32,
}

#[derive(AnchorSerialize, AnchorDeserialize, Clone, Copy, PartialEq, Eq, Debug, Default, InitSpace)]
pub struct RankGroup {
    pub rank: u32,
    pub count: u32,
    /// Players of this group not yet paid.
    pub remaining: u32,
    /// What each player of the group receives.
    pub per_head: u64,
}

#[account]
#[derive(InitSpace)]
pub struct Settlement {
    pub pool: Pubkey,
    pub rent_payer: Pubkey,
    /// Hash of the full final standings, computed off chain.
    pub standings_hash: [u8; 32],
    pub posted_at: i64,
    /// fee x entrants at the moment the standings were posted.
    pub pot: u64,
    /// floor(pot x cut_bps / 10_000).
    pub cut: u64,
    pub group_count: u8,
    pub groups: [RankGroup; MAX_PLACES as usize],
    pub payments: u32,
    pub paid_total: u64,
    /// Token account that received the first rank-1 payment; gets the remainder at finish.
    pub first_place_recipient: Option<Pubkey>,
    pub bump: u8,
}

impl Settlement {
    /// True when every group that is owed money has been fully paid.
    pub fn all_paid(&self) -> bool {
        self.groups[..self.group_count as usize]
            .iter()
            .all(|g| g.per_head == 0 || g.remaining == 0)
    }
}
