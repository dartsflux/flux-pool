//! Every scenario of the plan's U1 "Test scenarios", one test each (named after it), plus the
//! tie and remainder edge cases from the security review. Run with `anchor build && cargo test`.

mod common;

use anchor_lang::error::ErrorCode as AnchorError;
use anchor_lang::prelude::Pubkey;
use anchor_lang::solana_program::instruction::Instruction;
use common::*;
use flux_pool::errors::PoolError;
use flux_pool::{CreatePoolParams, PoolStatus};
use solana_keypair::Keypair;
use solana_signer::Signer;

const AE_TABLE: [u16; 4] = [5000, 2500, 1500, 1000];

// =============================================================================================
// Money rules (written first: they are the specification)
// =============================================================================================

/// Covers AE1. Ranks 1, 2, 3, 3 on a 50/25/15/10 table pay 50, 25, 12.5, 12.5 percent of the
/// pot (the cut is zero: the table already uses 100 percent).
#[test]
fn ae1_ranks_1_2_3_3_on_50_25_15_10_table_pay_50_25_12_5_12_5_percent() {
    let mut env = Env::new();
    let pool = env.create_default(1, &AE_TABLE, 0);
    let p = env.enter_players(&pool, 4);
    let pot = 4 * FEE;
    assert_eq!(env.vault_balance(&pool), pot);

    env.lock_and_post(&pool, &[(1, 1), (2, 1), (3, 2)]);
    ok(env.pay(&pool, &p[0], 0));
    ok(env.pay(&pool, &p[1], 1));
    ok(env.pay(&pool, &p[2], 2));
    ok(env.pay(&pool, &p[3], 2));

    assert_eq!(env.balance(&p[0].tokens), pot / 2);
    assert_eq!(env.balance(&p[1].tokens), pot / 4);
    assert_eq!(env.balance(&p[2].tokens), pot / 8);
    assert_eq!(env.balance(&p[3].tokens), pot / 8);

    let first = p[0].tokens;
    ok(env.finish(&pool, &first));
    assert_eq!(env.balance(&p[0].tokens), pot / 2);
    assert!(!env.exists(&vault_address(&pool)));
    assert_eq!(env.pool(&pool).status, PoolStatus::Closed);
}

/// Covers AE2. Eight prize places, six ranked: places 7 and 8 and all rounding remainders reach
/// first place, and the vault ends at zero (it is closed).
#[test]
fn ae2_eight_places_six_ranked_places_7_8_and_remainders_reach_first_place_vault_ends_at_zero() {
    let mut env = Env::new();
    let table = [3000, 2000, 1500, 1200, 1000, 800, 300, 200];
    let fee = 10_000_003; // an odd fee so every share rounds down
    let mut params = params(&table, 0, env.organiser.pubkey(), env.guardian.pubkey());
    params.entry_fee = fee;
    ok(env.create(2, params));
    let pool = env.pool_address(2);
    let p: Vec<Player> = (0..6)
        .map(|_| {
            let pl = env.new_player(fee);
            ok(env.enter(&pool, &pl));
            pl
        })
        .collect();
    let pot = 6 * fee;

    env.lock_and_post(&pool, &[(1, 1), (2, 1), (3, 1), (4, 1), (5, 1), (6, 1)]);
    for (i, pl) in p.iter().enumerate() {
        ok(env.pay(&pool, pl, i as u8));
    }
    let share = |bps: u64| pot * bps / 10_000;
    for i in 1..6 {
        assert_eq!(env.balance(&p[i].tokens), share(table[i] as u64), "place {}", i + 1);
    }
    let first = p[0].tokens;
    ok(env.finish(&pool, &first));

    let others: u64 = (1..6).map(|i| share(table[i] as u64)).sum();
    assert_eq!(env.balance(&p[0].tokens), pot - others);
    // First place got at least its own 30 percent plus places 7 and 8 (5 percent).
    assert!(env.balance(&p[0].tokens) >= share(3000) + share(500));
    assert!(!env.exists(&vault_address(&pool)), "vault closed at zero");
    let total: u64 = p.iter().map(|pl| env.balance(&pl.tokens)).sum();
    assert_eq!(total, pot, "every token of the pot reached a finisher");
}

/// Covers AE3. An entry beyond the maximum fails and moves no tokens.
#[test]
fn ae3_entry_beyond_maximum_fails_and_moves_no_tokens() {
    let mut env = Env::new();
    let mut params = params(&[10_000], 0, env.organiser.pubkey(), env.guardian.pubkey());
    params.max_entrants = 2;
    ok(env.create(3, params));
    let pool = env.pool_address(3);
    env.enter_players(&pool, 2);

    let late = env.new_player(FEE);
    assert_fails_with(env.enter(&pool, &late), code(PoolError::PoolFull));
    assert_eq!(env.balance(&late.tokens), FEE, "nothing left the late player's wallet");
    assert_eq!(env.vault_balance(&pool), 2 * FEE);
    assert!(env.entry(&pool, &late.wallet.pubkey()).is_none());
    assert_eq!(env.pool(&pool).entrants, 2);
}

/// Changing any frozen field after the first entry fails: there is no instruction that writes a
/// pool's fields after create, re-creating the same pool fails, and an unknown instruction (an
/// "update") is rejected. The stored fields are unchanged.
#[test]
fn changing_any_frozen_field_after_the_first_entry_fails() {
    let mut env = Env::new();
    let pool = env.create_default(4, &AE_TABLE, 0);
    env.enter_players(&pool, 1);
    let before = env.svm.get_account(&pool).unwrap().data;
    assert_eq!(env.pool(&pool).status, PoolStatus::Frozen);

    // Re-create the same pool with another fee and table: the address is taken.
    let mut other = params(&[10_000], 0, env.organiser.pubkey(), env.guardian.pubkey());
    other.entry_fee = 1;
    assert_fails(env.create(4, other));

    // An instruction that is not in the program (e.g. "update_pool") is refused.
    let mut data = b"updpool!".to_vec();
    data.extend_from_slice(&1u64.to_le_bytes());
    let authority = env.authority.insecure_clone();
    let ix = Instruction::new_with_bytes(
        flux_pool::id(),
        &data,
        vec![
            anchor_lang::solana_program::instruction::AccountMeta::new_readonly(authority.pubkey(), true),
            anchor_lang::solana_program::instruction::AccountMeta::new(pool, false),
        ],
    );
    assert_fails_with(
        env.send(&[ix], &[&authority]),
        anchor_code(AnchorError::InstructionFallbackNotFound),
    );

    assert_eq!(env.svm.get_account(&pool).unwrap().data, before, "pool bytes unchanged");
    let p = env.pool(&pool);
    assert_eq!(p.entry_fee, FEE);
    assert_eq!(&p.place_bps[..4], &AE_TABLE);
}

/// Withdraw succeeds one second before the deadline and fails at it.
#[test]
fn withdraw_succeeds_one_second_before_the_deadline_and_fails_at_it() {
    let mut env = Env::new();
    let pool = env.create_default(5, &[10_000], 0);
    let p = env.enter_players(&pool, 2);
    let payer = env.payer.pubkey();

    env.set_time(DEADLINE - 1);
    let lamports_before = env.lamports(&payer);
    ok(env.withdraw(&pool, &p[0]));
    assert_eq!(env.balance(&p[0].tokens), FEE, "exactly the fee came back");
    assert!(env.entry(&pool, &p[0].wallet.pubkey()).is_none(), "entry closed");
    assert!(env.lamports(&payer) > lamports_before, "entry rent went back to the rent payer");
    assert_eq!(env.pool(&pool).entrants, 1);

    env.set_time(DEADLINE);
    assert_fails_with(env.withdraw(&pool, &p[1]), code(PoolError::DeadlinePassed));
    assert_eq!(env.balance(&p[1].tokens), 0);
    assert_eq!(env.vault_balance(&pool), FEE);
}

/// Covers AE10. Withdraw and enter fail on a locked pool; lock cannot be undone.
#[test]
fn ae10_withdraw_and_enter_fail_on_a_locked_pool_and_lock_cannot_be_undone() {
    let mut env = Env::new();
    let pool = env.create_default(6, &[10_000], 0);
    let p = env.enter_players(&pool, 2);
    ok(env.lock(&pool));

    assert_fails_with(env.withdraw(&pool, &p[0]), code(PoolError::NotOpen));
    let newcomer = env.new_player(FEE);
    assert_fails_with(env.enter(&pool, &newcomer), code(PoolError::NotOpen));
    // Locking again does not toggle anything; there is no unlock instruction.
    assert_fails_with(env.lock(&pool), code(PoolError::NotOpen));
    assert_eq!(env.pool(&pool).status, PoolStatus::Locked);
    assert_eq!(env.vault_balance(&pool), 2 * FEE);
    assert_eq!(env.balance(&newcomer.tokens), FEE);
}

/// Enter without the authority's signature fails; a pool at an address not derived from the
/// authority is not accepted.
#[test]
fn enter_without_the_authority_signature_fails_and_a_pool_not_derived_from_the_authority_is_refused() {
    let mut env = Env::new();
    let pool = env.create_default(7, &[10_000], 0);
    let player = env.new_player(FEE);

    // 1. The authority is named but does not sign.
    let mut ix = env.ix_enter(&pool, &player.wallet.pubkey(), &player.tokens);
    ix.accounts[1].is_signer = false;
    assert_fails_with(env.send(&[ix], &[&player.wallet]), anchor_code(AnchorError::AccountNotSigner));

    // 2. Another key signs in the authority's place.
    let impostor = Keypair::new();
    let mut ix = env.ix_enter(&pool, &player.wallet.pubkey(), &player.tokens);
    ix.accounts[1].pubkey = impostor.pubkey();
    assert_fails_with(
        env.send(&[ix], &[&player.wallet, &impostor]),
        anchor_code(AnchorError::ConstraintHasOne),
    );

    // 3. A copy of the pool's account at an address that is not derived from its authority.
    let fake = Pubkey::new_unique();
    let acc = env.svm.get_account(&pool).unwrap();
    env.svm.set_account(fake, acc).unwrap();
    // Give the fake pool a vault too, so the only thing wrong is the pool's own address.
    let mint = env.mint;
    env.write_token_account(vault_address(&fake), &fake, &mint, 0);
    let ix = env.ix_enter(&fake, &player.wallet.pubkey(), &player.tokens);
    let authority = env.authority.insecure_clone();
    assert_fails_with(
        env.send(&[ix], &[&authority, &player.wallet]),
        anchor_code(AnchorError::ConstraintSeeds),
    );

    assert_eq!(env.balance(&player.tokens), FEE);
    assert_eq!(env.vault_balance(&pool), 0);
}

/// Create with a table and cut above 100 percent fails; begin with no rank 1, on an unlocked
/// pool, or below the minimum fails.
#[test]
fn create_above_100_percent_fails_and_begin_without_rank_1_unlocked_or_below_minimum_fails() {
    let mut env = Env::new();
    let over = params(&[6000, 4000], 1, env.organiser.pubkey(), env.guardian.pubkey());
    assert_fails_with(env.create(8, over), code(PoolError::SharesOverHundredPercent));
    let over = params(&[9000, 1001], 0, env.organiser.pubkey(), env.guardian.pubkey());
    assert_fails_with(env.create(8, over), code(PoolError::SharesOverHundredPercent));
    // Exactly 100 percent with the cut is fine.
    let exact = params(&[6000, 3000], 1000, env.organiser.pubkey(), env.guardian.pubkey());
    ok(env.create(8, exact));
    let pool = env.pool_address(8);
    env.enter_players(&pool, 2);

    // Unlocked pool.
    assert_fails_with(env.begin(&pool, &[(1, 1)]), code(PoolError::NotLocked));
    ok(env.lock(&pool));
    // No rank 1.
    assert_fails_with(env.begin(&pool, &[(2, 1)]), code(PoolError::NoFirstPlace));
    assert_fails_with(env.begin(&pool, &[]), code(PoolError::BadGroupCount));

    // Below the minimum: a pool of minimum 3 with 2 entrants.
    let mut p = params(&[10_000], 0, env.organiser.pubkey(), env.guardian.pubkey());
    p.min_entrants = 3;
    ok(env.create(9, p));
    let small = env.pool_address(9);
    env.enter_players(&small, 2);
    ok(env.lock(&small));
    assert_fails_with(env.begin(&small, &[(1, 1)]), code(PoolError::BelowMinimum));
}

/// Pay before the delay has passed fails; cancel by the guardian during the delay returns the
/// pool to locked; cancel after the first payment fails.
#[test]
fn pay_before_the_delay_fails_guardian_cancel_returns_to_locked_and_cancel_after_a_payment_fails() {
    let mut env = Env::new();
    let pool = env.create_default(10, &[7000, 3000], 0);
    let p = env.enter_players(&pool, 2);
    ok(env.lock(&pool));
    ok(env.begin(&pool, &[(1, 1), (2, 1)]));
    let posted = env.now();

    env.set_time(posted + DELAY as i64 - 1);
    assert_fails_with(env.pay(&pool, &p[0], 0), code(PoolError::PayoutDelayNotPassed));

    // A stranger cannot cancel.
    let stranger = Keypair::new();
    env.svm.airdrop(&stranger.pubkey(), 1_000_000_000).unwrap();
    assert_fails_with(env.cancel_by(&pool, &stranger), code(PoolError::NotAuthorityOrGuardian));

    // The guardian cancels during the delay.
    let guardian = env.guardian.insecure_clone();
    ok(env.cancel_by(&pool, &guardian));
    assert_eq!(env.pool(&pool).status, PoolStatus::Locked);
    assert!(!env.exists(&settlement_address(&pool)), "posting removed");
    assert_fails_with(env.pay(&pool, &p[0], 0), anchor_code(AnchorError::AccountNotInitialized));

    // Post again (the corrected standings), pay once, then cancel fails.
    ok(env.begin(&pool, &[(1, 1), (2, 1)]));
    let posted = env.now();
    env.set_time(posted + DELAY as i64);
    ok(env.pay(&pool, &p[1], 0));
    assert_fails_with(env.cancel_by(&pool, &guardian), code(PoolError::NotPosted));
    let authority = env.authority.insecure_clone();
    assert_fails_with(env.cancel_by(&pool, &authority), code(PoolError::NotPosted));
    assert_eq!(env.pool(&pool).status, PoolStatus::Settling);
}

/// A payment to a closed token account fails alone and the next entrant is still paid.
#[test]
fn a_payment_to_a_closed_token_account_fails_alone_and_the_next_entrant_is_still_paid() {
    let mut env = Env::new();
    let pool = env.create_default(11, &[5000, 3000, 2000], 0);
    let p = env.enter_players(&pool, 3);
    let pot = 3 * FEE;
    env.lock_and_post(&pool, &[(1, 1), (2, 1), (3, 1)]);

    env.close_token_account(&p[1].tokens);
    assert_fails(env.pay(&pool, &p[1], 1));
    ok(env.pay(&pool, &p[2], 2));
    assert_eq!(env.balance(&p[2].tokens), pot * 2000 / 10_000);
    ok(env.pay(&pool, &p[0], 0));

    // The entry is still unpaid; once the player has a token account again it is paid.
    let wallet = p[1].wallet.pubkey();
    let mint = env.mint;
    let fresh = env.token_account(&wallet, &mint, 0);
    ok(env.pay_to(&pool, &wallet, &fresh, 1));
    assert_eq!(env.balance(&fresh), pot * 3000 / 10_000);
}

/// Tokens sent straight to the vault end with first place at finish; finish with payments
/// outstanding fails before settle-by.
#[test]
fn tokens_sent_straight_to_the_vault_end_with_first_place_and_finish_with_payments_outstanding_fails_before_settle_by() {
    let mut env = Env::new();
    let pool = env.create_default(12, &[6000, 4000], 0);
    let p = env.enter_players(&pool, 3);
    let pot = 3 * FEE;
    env.lock_and_post(&pool, &[(1, 1), (2, 1)]);

    env.add_tokens(&vault_address(&pool), 1_234);
    ok(env.pay(&pool, &p[0], 0));
    let first = p[0].tokens;
    assert_fails_with(env.finish(&pool, &first), code(PoolError::PaymentsOutstanding));

    ok(env.pay(&pool, &p[1], 1));
    ok(env.finish(&pool, &first));
    assert_eq!(env.balance(&p[0].tokens), pot * 6000 / 10_000 + 1_234);
    assert_eq!(env.balance(&p[1].tokens), pot * 4000 / 10_000);
    assert!(!env.exists(&vault_address(&pool)));
}

/// Finish with payments outstanding succeeds after settle-by: what is left goes to first place.
#[test]
fn finish_with_payments_outstanding_succeeds_after_settle_by_and_sends_the_rest_to_first_place() {
    let mut env = Env::new();
    let pool = env.create_default(13, &[6000, 4000], 0);
    let p = env.enter_players(&pool, 2);
    let pot = 2 * FEE;
    env.lock_and_post(&pool, &[(1, 1), (2, 1)]);
    ok(env.pay(&pool, &p[0], 0));

    let first = p[0].tokens;
    env.set_time(SETTLE_BY);
    assert_fails_with(env.finish(&pool, &first), code(PoolError::PaymentsOutstanding));
    env.set_time(SETTLE_BY + 1);
    ok(env.finish(&pool, &first));
    assert_eq!(env.balance(&p[0].tokens), pot);
    // The unpaid entry can then only be closed for its rent.
    let w = p[1].wallet.pubkey();
    assert_fails(env.pay(&pool, &p[1], 1));
    ok(env.close_entry(&pool, &w));
    assert!(env.entry(&pool, &w).is_none());
}

/// Refund entry and void fail once settlement has begun.
#[test]
fn refund_entry_and_void_fail_once_settlement_has_begun() {
    let mut env = Env::new();
    let pool = env.create_default(14, &[10_000], 0);
    let p = env.enter_players(&pool, 3);
    ok(env.lock(&pool));
    // Before posting, the authority may still refund an entry of a locked pool.
    ok(env.refund_entry(&pool, &p[2]));
    assert_eq!(env.balance(&p[2].tokens), FEE);

    ok(env.begin(&pool, &[(1, 1)]));
    assert_eq!(env.settlement(&pool).pot, 2 * FEE, "pot counts the entrants at posting");
    assert_fails_with(env.refund_entry(&pool, &p[0]), code(PoolError::SettlementStarted));
    let authority = env.authority.insecure_clone();
    let guardian = env.guardian.insecure_clone();
    assert_fails_with(env.void_by(&pool, &authority), code(PoolError::SettlementStarted));
    assert_fails_with(env.void_by(&pool, &guardian), code(PoolError::SettlementStarted));

    // After the first payment too.
    let t = env.now();
    env.set_time(t + DELAY as i64);
    ok(env.pay(&pool, &p[0], 0));
    assert_fails_with(env.refund_entry(&pool, &p[1]), code(PoolError::SettlementStarted));
    assert_fails_with(env.void_by(&pool, &authority), code(PoolError::SettlementStarted));
    env.set_time(SETTLE_BY + 1);
    let stranger = funded(&mut env);
    assert_fails_with(env.void_by(&pool, &stranger), code(PoolError::SettlementStarted));
}

/// Void by a stranger fails before the deadline, succeeds after it below the minimum, and
/// succeeds after settle-by when settlement has not begun.
#[test]
fn void_by_a_stranger_fails_before_the_deadline_succeeds_after_it_below_the_minimum_and_after_settle_by() {
    let mut env = Env::new();
    let stranger = funded(&mut env);

    // Pool A: minimum 3, two entrants.
    let mut pa = params(&[10_000], 0, env.organiser.pubkey(), env.guardian.pubkey());
    pa.min_entrants = 3;
    ok(env.create(15, pa));
    let a = env.pool_address(15);
    let pa_players = env.enter_players(&a, 2);

    // Pool B: minimum reached and locked, never settled.
    let b = env.create_default(16, &[10_000], 0);
    let pb_players = env.enter_players(&b, 2);
    ok(env.lock(&b));

    // Pool C: posted but never paid.
    let c = env.create_default(17, &[10_000], 0);
    env.enter_players(&c, 2);
    ok(env.lock(&c));
    ok(env.begin(&c, &[(1, 1)]));

    assert_fails_with(env.void_by(&a, &stranger), code(PoolError::VoidNotAllowed));
    assert_fails_with(env.void_by(&b, &stranger), code(PoolError::VoidNotAllowed));

    env.set_time(DEADLINE);
    ok(env.void_by(&a, &stranger));
    assert_eq!(env.pool(&a).status, PoolStatus::Voided);
    // At the deadline with the minimum reached, a stranger still cannot.
    assert_fails_with(env.void_by(&b, &stranger), code(PoolError::VoidNotAllowed));

    // The stranger refunds A's entries; each goes to its own wallet and the vault then closes.
    ok(env.refund_voided(&a, &stranger, &pa_players[0]));
    ok(env.refund_voided(&a, &stranger, &pa_players[1]));
    assert_eq!(env.balance(&pa_players[0].tokens), FEE);
    assert_eq!(env.balance(&pa_players[1].tokens), FEE);
    assert!(!env.exists(&vault_address(&a)));
    assert_eq!(env.pool(&a).status, PoolStatus::Closed);

    env.set_time(SETTLE_BY);
    assert_fails_with(env.void_by(&b, &stranger), code(PoolError::VoidNotAllowed));
    env.set_time(SETTLE_BY + 1);
    ok(env.void_by(&b, &stranger));
    ok(env.void_by(&c, &stranger));
    assert_eq!(env.pool(&c).status, PoolStatus::Voided);
    ok(env.refund_voided(&b, &stranger, &pb_players[0]));
    assert_eq!(env.balance(&pb_players[0].tokens), FEE);
}

/// Begin settlement with non-contiguous groups, or groups larger than the entrant count, fails.
#[test]
fn begin_with_non_contiguous_groups_or_groups_larger_than_the_entrant_count_fails() {
    let mut env = Env::new();
    let pool = env.create_default(18, &AE_TABLE, 0);
    env.enter_players(&pool, 3);
    ok(env.lock(&pool));
    assert_fails_with(env.begin(&pool, &[(1, 1), (3, 1)]), code(PoolError::GroupsNotContiguous));
    assert_fails_with(env.begin(&pool, &[(1, 2), (2, 1)]), code(PoolError::GroupsNotContiguous));
    assert_fails_with(env.begin(&pool, &[(1, 1), (2, 0)]), code(PoolError::GroupsNotContiguous));
    assert_fails_with(env.begin(&pool, &[(1, 2), (3, 2)]), code(PoolError::GroupsExceedEntrants));
    assert_fails_with(env.begin(&pool, &[(1, 4)]), code(PoolError::GroupsExceedEntrants));
    ok(env.begin(&pool, &[(1, 1), (2, 2)]));
}

/// Paying the same entry twice fails; paying an entry into a full group fails; a single entrant
/// ranked 1 in a pool of one group receives the pot.
#[test]
fn paying_the_same_entry_twice_or_into_a_full_group_fails_and_a_single_rank_1_receives_the_pot() {
    let mut env = Env::new();
    let pool = env.create_default(19, &[10_000], 0);
    let p = env.enter_players(&pool, 3);
    let pot = 3 * FEE;
    env.lock_and_post(&pool, &[(1, 1)]);

    ok(env.pay(&pool, &p[0], 0));
    assert_eq!(env.balance(&p[0].tokens), pot);
    assert_fails_with(env.pay(&pool, &p[0], 0), anchor_code(AnchorError::AccountNotInitialized));
    assert_fails_with(env.pay(&pool, &p[1], 0), code(PoolError::GroupFull));
    assert_fails_with(env.pay(&pool, &p[1], 1), code(PoolError::BadGroupIndex));

    // Unranked entries are closed for their rent only after the pool is closed.
    let w1 = p[1].wallet.pubkey();
    assert_fails_with(env.close_entry(&pool, &w1), code(PoolError::NotClosed));
    let first = p[0].tokens;
    ok(env.finish(&pool, &first));
    assert_eq!(env.balance(&p[0].tokens), pot);
    let payer = env.payer.pubkey();
    let before = env.lamports(&payer);
    ok(env.close_entry(&pool, &w1));
    let w2 = p[2].wallet.pubkey();
    ok(env.close_entry(&pool, &w2));
    assert!(env.lamports(&payer) > before, "entry rents back to the payer");
    assert_eq!(env.balance(&p[1].tokens), 0);
}

/// A payout to a token account not owned by the entry's wallet fails; a Token-2022 mint is
/// refused at create.
#[test]
fn a_payout_to_a_token_account_not_owned_by_the_entry_wallet_fails_and_a_token_2022_mint_is_refused() {
    let mut env = Env::new();
    let pool = env.create_default(20, &[7000, 3000], 0);
    let p = env.enter_players(&pool, 2);
    env.lock_and_post(&pool, &[(1, 1), (2, 1)]);

    let w0 = p[0].wallet.pubkey();
    // Another player's token account.
    assert_fails_with(
        env.pay_to(&pool, &w0, &p[1].tokens.clone(), 0),
        anchor_code(AnchorError::ConstraintTokenOwner),
    );
    // The organiser's.
    let org = env.organiser_tokens;
    assert_fails_with(env.pay_to(&pool, &w0, &org, 0), anchor_code(AnchorError::ConstraintTokenOwner));
    // The vault itself.
    let vault = vault_address(&pool);
    assert_fails(env.pay_to(&pool, &w0, &vault, 0));
    // The right owner but another mint.
    let other_mint = env.new_mint(token_program());
    let wrong_mint = env.token_account(&w0, &other_mint, 0);
    assert_fails_with(env.pay_to(&pool, &w0, &wrong_mint, 0), anchor_code(AnchorError::ConstraintTokenMint));
    ok(env.pay(&pool, &p[0], 0));

    // Token-2022 mint at create.
    let t22 = env.new_mint(anchor_spl::token_2022::ID);
    let pr = params(&[10_000], 0, env.organiser.pubkey(), env.guardian.pubkey());
    let ix = env.ix_create(21, pr.clone(), t22);
    let authority = env.authority.insecure_clone();
    assert_fails_with(env.send(&[ix], &[&authority]), anchor_code(AnchorError::AccountOwnedByWrongProgram));
    // Token-2022 passed as the token program.
    let mut ix = env.ix_create(21, pr, env.mint);
    let n = ix.accounts.len();
    ix.accounts[n - 2].pubkey = anchor_spl::token_2022::ID;
    assert_fails_with(env.send(&[ix], &[&authority]), anchor_code(AnchorError::InvalidProgramId));
}

/// A two-entrant pool pays the whole pot to rank 1; voided, it refunds both.
#[test]
fn a_two_entrant_pool_pays_the_whole_pot_to_rank_1_and_voided_refunds_both() {
    let mut env = Env::new();
    let challenge = |env: &Env| {
        let mut p = params(&[10_000], 0, env.organiser.pubkey(), env.guardian.pubkey());
        p.min_entrants = 2;
        p.max_entrants = 2;
        p
    };

    let pr = challenge(&env);
    ok(env.create(22, pr));
    let pool = env.pool_address(22);
    let p = env.enter_players(&pool, 2);
    env.lock_and_post(&pool, &[(1, 1)]);
    ok(env.pay(&pool, &p[1], 0));
    let first = p[1].tokens;
    // No cut: no organiser account needed.
    let ix = env.ix_finish(&pool, None, &first);
    let authority = env.authority.insecure_clone();
    ok(env.send(&[ix], &[&authority]));
    assert_eq!(env.balance(&p[1].tokens), 2 * FEE);
    assert_eq!(env.balance(&p[0].tokens), 0);
    assert!(!env.exists(&vault_address(&pool)));
    let w0 = p[0].wallet.pubkey();
    ok(env.close_entry(&pool, &w0));

    let pr = challenge(&env);
    ok(env.create(23, pr));
    let pool = env.pool_address(23);
    let p = env.enter_players(&pool, 2);
    ok(env.lock(&pool));
    ok(env.void_by(&pool, &authority));
    let anyone = funded(&mut env);
    ok(env.refund_voided(&pool, &anyone, &p[0]));
    ok(env.refund_voided(&pool, &anyone, &p[1]));
    assert_eq!(env.balance(&p[0].tokens), FEE);
    assert_eq!(env.balance(&p[1].tokens), FEE);
    assert_eq!(env.pool(&pool).status, PoolStatus::Closed);
    assert!(!env.exists(&vault_address(&pool)));
}

// =============================================================================================
// Further edge cases (security review, section L, and the decisions in the README)
// =============================================================================================

/// A tie for first with an odd pot: the indivisible unit goes to the first-paid rank-1 entry.
#[test]
fn tie_for_first_with_an_odd_pot_sends_the_odd_unit_to_the_first_paid_rank_1() {
    let mut env = Env::new();
    let fee = 10_000_001;
    let mut pr = params(&[6000, 4000], 0, env.organiser.pubkey(), env.guardian.pubkey());
    pr.entry_fee = fee;
    ok(env.create(30, pr));
    let pool = env.pool_address(30);
    let p: Vec<Player> = (0..3)
        .map(|_| {
            let pl = env.new_player(fee);
            ok(env.enter(&pool, &pl));
            pl
        })
        .collect();
    let pot = 3 * fee; // 30_000_003
    env.lock_and_post(&pool, &[(1, 2), (3, 1)]);
    ok(env.pay(&pool, &p[1], 0));
    ok(env.pay(&pool, &p[0], 0));
    ok(env.pay(&pool, &p[2], 1)); // rank 3 is beyond the table: nothing
    let first = p[1].tokens;
    ok(env.finish(&pool, &first));
    assert_eq!(env.balance(&p[0].tokens), pot / 2);
    assert_eq!(env.balance(&p[1].tokens), pot - pot / 2);
    assert_eq!(env.balance(&p[2].tokens), 0);
    assert!(!env.exists(&vault_address(&pool)));
}

/// A tied group running past the end of the table shares only the places inside it.
#[test]
fn a_tied_group_running_past_the_table_shares_only_the_places_inside_it() {
    let mut env = Env::new();
    let pool = env.create_default(31, &AE_TABLE, 0);
    let p = env.enter_players(&pool, 5);
    let pot = 5 * FEE;
    // Ranks 1, 2, then three at rank 3: places 3, 4 (and 5, worth nothing) shared by three.
    env.lock_and_post(&pool, &[(1, 1), (2, 1), (3, 3)]);
    let s = env.settlement(&pool);
    assert_eq!(s.groups[2].per_head, pot * 2500 / 10_000 / 3);
    for (i, g) in [0u8, 1, 2, 2, 2].iter().enumerate() {
        ok(env.pay(&pool, &p[i], *g));
    }
    let first = p[0].tokens;
    ok(env.finish(&pool, &first));
    let total: u64 = p.iter().map(|pl| env.balance(&pl.tokens)).sum();
    assert_eq!(total, pot);
}

/// Payments made in reverse order give the same amounts.
#[test]
fn payments_made_in_reverse_order_give_the_same_amounts() {
    let mut env = Env::new();
    let pool = env.create_default(32, &AE_TABLE, 0);
    let p = env.enter_players(&pool, 4);
    let pot = 4 * FEE;
    env.lock_and_post(&pool, &[(1, 1), (2, 1), (3, 2)]);
    ok(env.pay(&pool, &p[3], 2));
    ok(env.pay(&pool, &p[2], 2));
    ok(env.pay(&pool, &p[1], 1));
    ok(env.pay(&pool, &p[0], 0));
    assert_eq!(
        [0, 1, 2, 3].map(|i| env.balance(&p[i].tokens)),
        [pot / 2, pot / 4, pot / 8, pot / 8]
    );
}

/// The organiser cut goes only to a token account of the frozen organiser wallet, and is
/// required when the cut is above zero.
#[test]
fn the_organiser_cut_goes_only_to_the_frozen_organiser_wallet() {
    let mut env = Env::new();
    let pool = env.create_default(33, &[7000, 2000], 1000);
    let p = env.enter_players(&pool, 3);
    let pot = 3 * FEE;
    env.lock_and_post(&pool, &[(1, 1), (2, 1)]);
    ok(env.pay(&pool, &p[0], 0));
    ok(env.pay(&pool, &p[1], 1));

    let first = p[0].tokens;
    let authority = env.authority.insecure_clone();
    let ix = env.ix_finish(&pool, None, &first);
    assert_fails_with(env.send(&[ix], &[&authority]), code(PoolError::OrganiserAccountMissing));
    let ix = env.ix_finish(&pool, Some(p[2].tokens), &first);
    assert_fails_with(env.send(&[ix], &[&authority]), anchor_code(AnchorError::ConstraintTokenOwner));
    // The wrong first-place account.
    let ix = env.ix_finish(&pool, Some(env.organiser_tokens), &p[1].tokens.clone());
    assert_fails_with(env.send(&[ix], &[&authority]), code(PoolError::WrongFirstPlaceAccount));

    ok(env.finish(&pool, &first));
    assert_eq!(env.balance(&env.organiser_tokens.clone()), pot / 10);
    assert_eq!(env.balance(&p[0].tokens), pot * 7 / 10);
    assert_eq!(env.balance(&p[1].tokens), pot * 2 / 10);
    assert_eq!(env.balance(&p[2].tokens), 0);
}

/// Refunds of a voided pool go only to a token account owned by the entry's wallet.
#[test]
fn refunds_of_a_voided_pool_go_only_to_the_entry_wallet() {
    let mut env = Env::new();
    let pool = env.create_default(34, &[10_000], 0);
    let p = env.enter_players(&pool, 2);
    let guardian = env.guardian.insecure_clone();
    ok(env.void_by(&pool, &guardian));
    let thief = funded(&mut env);
    let mint = env.mint;
    let thief_tokens = env.token_account(&thief.pubkey(), &mint, 0);
    let ix = env.ix_refund_voided(&pool, &thief.pubkey(), &p[0].wallet.pubkey(), &thief_tokens);
    assert_fails_with(env.send(&[ix], &[&thief]), anchor_code(AnchorError::ConstraintTokenOwner));
    // Another refund path refuses a voided pool's entry too.
    assert_fails_with(env.withdraw(&pool, &p[0]), code(PoolError::NotOpen));
    ok(env.refund_voided(&pool, &thief, &p[0]));
    assert_eq!(env.balance(&p[0].tokens), FEE);
    assert_eq!(env.balance(&thief_tokens), 0);
    // A voided pool cannot be voided again or entered.
    assert_fails_with(env.void_by(&pool, &guardian), code(PoolError::AlreadyFinished));
    let late = env.new_player(FEE);
    assert_fails_with(env.enter(&pool, &late), code(PoolError::NotOpen));
}

/// Create checks the remaining rules: limits, deadline in the future, settle-by after it,
/// a guardian distinct from the authority.
#[test]
fn create_refuses_bad_limits_a_past_deadline_and_a_guardian_equal_to_the_authority() {
    let mut env = Env::new();
    let base = params(&[10_000], 0, env.organiser.pubkey(), env.guardian.pubkey());
    let cases: Vec<(CreatePoolParams, PoolError)> = vec![
        (CreatePoolParams { min_entrants: 3, max_entrants: 2, ..base.clone() }, PoolError::BadEntrantLimits),
        (CreatePoolParams { min_entrants: 0, ..base.clone() }, PoolError::BadEntrantLimits),
        (CreatePoolParams { deadline: T0, ..base.clone() }, PoolError::DeadlineNotInFuture),
        (CreatePoolParams { settle_by: DEADLINE, ..base.clone() }, PoolError::SettleByBeforeDeadline),
        (CreatePoolParams { guardian: env.authority.pubkey(), ..base.clone() }, PoolError::GuardianIsAuthority),
        (CreatePoolParams { entry_fee: 0, ..base.clone() }, PoolError::ZeroFee),
        (CreatePoolParams { place_bps: vec![], ..base.clone() }, PoolError::BadPlaceCount),
        (CreatePoolParams { place_bps: vec![100; 17], ..base.clone() }, PoolError::BadPlaceCount),
    ];
    for (i, (p, e)) in cases.into_iter().enumerate() {
        assert_fails_with(env.create(40 + i as u64, p), code(e));
    }
    // Sixteen places is the maximum and allowed.
    ok(env.create(60, CreatePoolParams { place_bps: vec![625; 16], ..base }));
}

/// An empty pool voided by its authority closes at once.
#[test]
fn an_empty_pool_voided_by_its_authority_closes_its_vault_at_once() {
    let mut env = Env::new();
    let pool = env.create_default(61, &[10_000], 0);
    let authority = env.authority.insecure_clone();
    ok(env.void_by(&pool, &authority));
    assert_eq!(env.pool(&pool).status, PoolStatus::Closed);
    assert!(!env.exists(&vault_address(&pool)));
}

fn funded(env: &mut Env) -> Keypair {
    let k = Keypair::new();
    env.svm.airdrop(&k.pubkey(), 1_000_000_000).unwrap();
    k
}

/// Every instruction stays far below the default 200k compute-unit limit. Prints the cost.
#[test]
fn every_instruction_stays_well_under_the_compute_limit() {
    let mut env = Env::new();
    let mut costs: Vec<(&str, u64)> = vec![];
    let pr = params(&AE_TABLE, 0, env.organiser.pubkey(), env.guardian.pubkey());
    costs.push(("create_pool", ok(env.create(70, pr)).compute_units_consumed));
    let pool = env.pool_address(70);
    let mut p = vec![];
    for _ in 0..5 {
        let pl = env.new_player(FEE);
        costs.push(("enter", ok(env.enter(&pool, &pl)).compute_units_consumed));
        p.push(pl);
    }
    costs.push(("withdraw", ok(env.withdraw(&pool, &p[4])).compute_units_consumed));
    costs.push(("lock", ok(env.lock(&pool)).compute_units_consumed));
    let standings: Vec<(u32, u32)> = vec![(1, 1), (2, 1), (3, 2)];
    costs.push(("begin_settlement", ok(env.begin(&pool, &standings)).compute_units_consumed));
    let t = env.now();
    env.set_time(t + DELAY as i64);
    for (i, g) in [0u8, 1, 2, 2].iter().enumerate() {
        costs.push(("pay", ok(env.pay(&pool, &p[i], *g)).compute_units_consumed));
    }
    let first = p[0].tokens;
    costs.push(("finish_settlement", ok(env.finish(&pool, &first)).compute_units_consumed));

    let other = env.create_default(71, &[10_000], 0);
    let q = env.enter_players(&other, 2);
    costs.push(("refund_entry", ok(env.refund_entry(&other, &q[1])).compute_units_consumed));
    let authority = env.authority.insecure_clone();
    costs.push(("void", ok(env.void_by(&other, &authority)).compute_units_consumed));
    costs.push(("refund_voided (closes vault)", ok(env.refund_voided(&other, &authority, &q[0])).compute_units_consumed));

    for (name, cu) in &costs {
        println!("{name:32} {cu:>7} CU");
        assert!(*cu < 60_000, "{name} used {cu} CU");
    }
}
