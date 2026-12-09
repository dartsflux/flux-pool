//! In-process test harness on LiteSVM. Mints and token accounts are written straight into the
//! SVM (classic SPL Token layout); every pool instruction goes through a real transaction.
#![allow(dead_code)]
#![allow(clippy::result_large_err)]

use anchor_lang::{
    prelude::{Clock, Pubkey},
    solana_program::instruction::Instruction,
    AccountDeserialize, InstructionData, ToAccountMetas,
};
use flux_pool::{
    CreatePoolParams, Entry, Pool, RankGroupInput, Settlement, ENTRY_SEED, POOL_SEED,
    SETTLEMENT_SEED, VAULT_SEED,
};
use litesvm::{
    types::{FailedTransactionMetadata, TransactionMetadata},
    LiteSVM,
};
use solana_account::Account;
use solana_instruction_error::InstructionError;
use solana_keypair::Keypair;
use solana_message::{Message, VersionedMessage};
use solana_signer::Signer;
use solana_transaction::versioned::VersionedTransaction;
use solana_transaction_error::TransactionError;

pub type TxResult = Result<TransactionMetadata, FailedTransactionMetadata>;

pub const T0: i64 = 1_800_000_000;
/// 10 tokens of a 6-decimal mint.
pub const FEE: u64 = 10_000_000;
pub const DEADLINE: i64 = T0 + 3_600;
pub const SETTLE_BY: i64 = T0 + 30 * 86_400;
pub const DELAY: u32 = 600;

pub fn token_program() -> Pubkey {
    anchor_spl::token::ID
}

pub fn system_program() -> Pubkey {
    anchor_lang::system_program::ID
}

/// Anchor custom error code of a pool error.
pub fn code(e: flux_pool::errors::PoolError) -> u32 {
    e.into()
}

/// Anchor framework error code.
pub fn anchor_code(e: anchor_lang::error::ErrorCode) -> u32 {
    e.into()
}

pub fn custom_code(res: &TxResult) -> Option<u32> {
    match res {
        Err(f) => match &f.err {
            TransactionError::InstructionError(_, InstructionError::Custom(c)) => Some(*c),
            _ => None,
        },
        Ok(_) => None,
    }
}

#[track_caller]
pub fn assert_fails_with(res: TxResult, expected: u32) {
    match &res {
        Ok(_) => panic!("expected failure with code {expected}, but the transaction succeeded"),
        Err(f) => {
            let got = custom_code(&res);
            if got != Some(expected) {
                panic!(
                    "expected code {expected}, got {:?}\nlogs:\n{}",
                    f.err,
                    f.meta.logs.join("\n")
                );
            }
        }
    }
}

#[track_caller]
pub fn assert_fails(res: TxResult) -> FailedTransactionMetadata {
    match res {
        Ok(_) => panic!("expected failure, but the transaction succeeded"),
        Err(f) => f,
    }
}

#[track_caller]
pub fn ok(res: TxResult) -> TransactionMetadata {
    match res {
        Ok(m) => m,
        Err(f) => panic!("transaction failed: {:?}\nlogs:\n{}", f.err, f.meta.logs.join("\n")),
    }
}

pub fn params(places: &[u16], cut_bps: u16, organiser: Pubkey, guardian: Pubkey) -> CreatePoolParams {
    CreatePoolParams {
        entry_fee: FEE,
        place_bps: places.to_vec(),
        cut_bps,
        organiser,
        guardian,
        deadline: DEADLINE,
        settle_by: SETTLE_BY,
        payout_delay_secs: DELAY,
        min_entrants: 2,
        max_entrants: 16,
    }
}

pub fn groups(pairs: &[(u32, u32)]) -> Vec<RankGroupInput> {
    pairs
        .iter()
        .map(|(rank, count)| RankGroupInput {
            rank: *rank,
            count: *count,
        })
        .collect()
}

pub struct Player {
    pub wallet: Keypair,
    /// Token account the fee was paid from; prizes and refunds go back here.
    pub tokens: Pubkey,
}

pub struct Env {
    pub svm: LiteSVM,
    /// Fee payer and rent payer of everything the server sends.
    pub payer: Keypair,
    pub authority: Keypair,
    pub guardian: Keypair,
    pub organiser: Keypair,
    pub mint: Pubkey,
    pub organiser_tokens: Pubkey,
}

impl Env {
    pub fn new() -> Self {
        let mut svm = LiteSVM::new();
        let bytes = include_bytes!(concat!(
            env!("CARGO_MANIFEST_DIR"),
            "/../../target/deploy/flux_pool.so"
        ));
        svm.add_program(flux_pool::id(), bytes).unwrap();
        let payer = Keypair::new();
        let authority = Keypair::new();
        let guardian = Keypair::new();
        let organiser = Keypair::new();
        for k in [&payer, &authority, &guardian] {
            svm.airdrop(&k.pubkey(), 100_000_000_000).unwrap();
        }
        let mut env = Env {
            svm,
            payer,
            authority,
            guardian,
            organiser,
            mint: Pubkey::default(),
            organiser_tokens: Pubkey::default(),
        };
        env.set_time(T0);
        env.mint = env.new_mint(token_program());
        let organiser_key = env.organiser.pubkey();
        let mint = env.mint;
        env.organiser_tokens = env.token_account(&organiser_key, &mint, 0);
        env
    }

    // ---- clock -------------------------------------------------------------------------

    pub fn now(&self) -> i64 {
        let clock: Clock = self.svm.get_sysvar();
        clock.unix_timestamp
    }

    pub fn set_time(&mut self, t: i64) {
        let mut clock: Clock = self.svm.get_sysvar();
        clock.unix_timestamp = t;
        clock.slot += 1;
        self.svm.set_sysvar(&clock);
    }

    // ---- tokens (written straight into the SVM) ----------------------------------------

    pub fn new_mint(&mut self, owner_program: Pubkey) -> Pubkey {
        let mint = Pubkey::new_unique();
        let mut data = vec![0u8; 82];
        data[0..4].copy_from_slice(&1u32.to_le_bytes());
        data[4..36].copy_from_slice(Keypair::new().pubkey().as_ref());
        data[36..44].copy_from_slice(&u64::MAX.to_le_bytes());
        data[44] = 6; // decimals
        data[45] = 1; // initialised
        let lamports = self.svm.minimum_balance_for_rent_exemption(82);
        self.svm
            .set_account(
                mint,
                Account {
                    lamports,
                    data,
                    owner: owner_program,
                    executable: false,
                    rent_epoch: 0,
                },
            )
            .unwrap();
        mint
    }

    pub fn token_account(&mut self, owner: &Pubkey, mint: &Pubkey, amount: u64) -> Pubkey {
        let address = Pubkey::new_unique();
        self.write_token_account(address, owner, mint, amount);
        address
    }

    pub fn write_token_account(&mut self, address: Pubkey, owner: &Pubkey, mint: &Pubkey, amount: u64) {
        let mut data = vec![0u8; 165];
        data[0..32].copy_from_slice(mint.as_ref());
        data[32..64].copy_from_slice(owner.as_ref());
        data[64..72].copy_from_slice(&amount.to_le_bytes());
        data[108] = 1; // AccountState::Initialized
        let lamports = self.svm.minimum_balance_for_rent_exemption(165);
        self.svm
            .set_account(
                address,
                Account {
                    lamports,
                    data,
                    owner: token_program(),
                    executable: false,
                    rent_epoch: 0,
                },
            )
            .unwrap();
    }

    /// Adds tokens to an existing token account, as a plain transfer from outside would.
    pub fn add_tokens(&mut self, address: &Pubkey, extra: u64) {
        let mut acc = self.svm.get_account(address).unwrap();
        let amount = u64::from_le_bytes(acc.data[64..72].try_into().unwrap()) + extra;
        acc.data[64..72].copy_from_slice(&amount.to_le_bytes());
        self.svm.set_account(*address, acc).unwrap();
    }

    /// Closes a token account (as its owner would after emptying it).
    pub fn close_token_account(&mut self, address: &Pubkey) {
        self.svm.set_account(*address, Account::default()).unwrap();
    }

    pub fn balance(&self, address: &Pubkey) -> u64 {
        let acc = self.svm.get_account(address).unwrap();
        u64::from_le_bytes(acc.data[64..72].try_into().unwrap())
    }

    pub fn exists(&self, address: &Pubkey) -> bool {
        self.svm
            .get_account(address)
            .map(|a| a.lamports > 0)
            .unwrap_or(false)
    }

    pub fn lamports(&self, address: &Pubkey) -> u64 {
        self.svm.get_account(address).map(|a| a.lamports).unwrap_or(0)
    }

    pub fn new_player(&mut self, tokens: u64) -> Player {
        let wallet = Keypair::new();
        let mint = self.mint;
        let ta = self.token_account(&wallet.pubkey(), &mint, tokens);
        Player { wallet, tokens: ta }
    }

    // ---- addresses ---------------------------------------------------------------------

    pub fn pool_address(&self, id: u64) -> Pubkey {
        pool_address(&self.authority.pubkey(), id)
    }

    // ---- reading -----------------------------------------------------------------------

    pub fn pool(&self, pool: &Pubkey) -> Pool {
        let acc = self.svm.get_account(pool).unwrap();
        Pool::try_deserialize(&mut acc.data.as_slice()).unwrap()
    }

    pub fn settlement(&self, pool: &Pubkey) -> Settlement {
        let acc = self.svm.get_account(&settlement_address(pool)).unwrap();
        Settlement::try_deserialize(&mut acc.data.as_slice()).unwrap()
    }

    pub fn entry(&self, pool: &Pubkey, wallet: &Pubkey) -> Option<Entry> {
        let acc = self.svm.get_account(&entry_address(pool, wallet))?;
        if acc.lamports == 0 {
            return None;
        }
        Entry::try_deserialize(&mut acc.data.as_slice()).ok()
    }

    pub fn vault_balance(&self, pool: &Pubkey) -> u64 {
        self.balance(&vault_address(pool))
    }

    // ---- sending -----------------------------------------------------------------------

    /// Sends one transaction with `payer` as fee payer, plus the given signers.
    pub fn send(&mut self, ixs: &[Instruction], signers: &[&Keypair]) -> TxResult {
        self.send_with_fee_payer(ixs, &self.payer.insecure_clone(), signers)
    }

    pub fn send_with_fee_payer(&mut self, ixs: &[Instruction], fee_payer: &Keypair, signers: &[&Keypair]) -> TxResult {
        self.svm.expire_blockhash();
        let blockhash = self.svm.latest_blockhash();
        let msg = Message::new_with_blockhash(ixs, Some(&fee_payer.pubkey()), &blockhash);
        let mut all: Vec<&Keypair> = vec![fee_payer];
        for s in signers {
            if !all.iter().any(|k| k.pubkey() == s.pubkey()) {
                all.push(s);
            }
        }
        let tx = VersionedTransaction::try_new(VersionedMessage::Legacy(msg), &all).unwrap();
        self.svm.send_transaction(tx)
    }

    // ---- instructions ------------------------------------------------------------------

    pub fn ix_create(&self, id: u64, params: CreatePoolParams, mint: Pubkey) -> Instruction {
        let pool = self.pool_address(id);
        Instruction::new_with_bytes(
            flux_pool::id(),
            &flux_pool::instruction::CreatePool { id, params }.data(),
            flux_pool::accounts::CreatePool {
                payer: self.payer.pubkey(),
                authority: self.authority.pubkey(),
                pool,
                mint,
                vault: vault_address(&pool),
                token_program: token_program(),
                system_program: system_program(),
            }
            .to_account_metas(None),
        )
    }

    pub fn create(&mut self, id: u64, params: CreatePoolParams) -> TxResult {
        let ix = self.ix_create(id, params, self.mint);
        let authority = self.authority.insecure_clone();
        self.send(&[ix], &[&authority])
    }

    /// Creates pool `id` with the given table and cut, the default limits, and returns its address.
    pub fn create_default(&mut self, id: u64, places: &[u16], cut_bps: u16) -> Pubkey {
        let p = params(places, cut_bps, self.organiser.pubkey(), self.guardian.pubkey());
        ok(self.create(id, p));
        self.pool_address(id)
    }

    pub fn ix_enter(&self, pool: &Pubkey, entrant: &Pubkey, source: &Pubkey) -> Instruction {
        Instruction::new_with_bytes(
            flux_pool::id(),
            &flux_pool::instruction::Enter {}.data(),
            flux_pool::accounts::Enter {
                payer: self.payer.pubkey(),
                authority: self.authority.pubkey(),
                entrant: *entrant,
                pool: *pool,
                entry: entry_address(pool, entrant),
                source: *source,
                vault: vault_address(pool),
                token_program: token_program(),
                system_program: system_program(),
            }
            .to_account_metas(None),
        )
    }

    pub fn enter(&mut self, pool: &Pubkey, player: &Player) -> TxResult {
        let ix = self.ix_enter(pool, &player.wallet.pubkey(), &player.tokens);
        let authority = self.authority.insecure_clone();
        self.send(&[ix], &[&authority, &player.wallet])
    }

    /// Creates `n` players with exactly one fee each and enters them.
    pub fn enter_players(&mut self, pool: &Pubkey, n: usize) -> Vec<Player> {
        (0..n)
            .map(|_| {
                let p = self.new_player(FEE);
                ok(self.enter(pool, &p));
                p
            })
            .collect()
    }

    pub fn ix_withdraw(&self, pool: &Pubkey, wallet: &Pubkey, destination: &Pubkey) -> Instruction {
        Instruction::new_with_bytes(
            flux_pool::id(),
            &flux_pool::instruction::Withdraw {}.data(),
            flux_pool::accounts::Withdraw {
                entrant: *wallet,
                pool: *pool,
                entry: entry_address(pool, wallet),
                rent_payer: self.payer.pubkey(),
                vault: vault_address(pool),
                destination: *destination,
                token_program: token_program(),
            }
            .to_account_metas(None),
        )
    }

    pub fn withdraw(&mut self, pool: &Pubkey, player: &Player) -> TxResult {
        let ix = self.ix_withdraw(pool, &player.wallet.pubkey(), &player.tokens);
        self.send(&[ix], &[&player.wallet])
    }

    pub fn ix_lock(&self, pool: &Pubkey) -> Instruction {
        Instruction::new_with_bytes(
            flux_pool::id(),
            &flux_pool::instruction::Lock {}.data(),
            flux_pool::accounts::Lock {
                authority: self.authority.pubkey(),
                pool: *pool,
            }
            .to_account_metas(None),
        )
    }

    pub fn lock(&mut self, pool: &Pubkey) -> TxResult {
        let ix = self.ix_lock(pool);
        let authority = self.authority.insecure_clone();
        self.send(&[ix], &[&authority])
    }

    pub fn ix_refund_entry(&self, pool: &Pubkey, wallet: &Pubkey, destination: &Pubkey) -> Instruction {
        Instruction::new_with_bytes(
            flux_pool::id(),
            &flux_pool::instruction::RefundEntry {}.data(),
            flux_pool::accounts::RefundEntry {
                authority: self.authority.pubkey(),
                pool: *pool,
                entry: entry_address(pool, wallet),
                rent_payer: self.payer.pubkey(),
                vault: vault_address(pool),
                destination: *destination,
                token_program: token_program(),
            }
            .to_account_metas(None),
        )
    }

    pub fn refund_entry(&mut self, pool: &Pubkey, player: &Player) -> TxResult {
        let ix = self.ix_refund_entry(pool, &player.wallet.pubkey(), &player.tokens);
        let authority = self.authority.insecure_clone();
        self.send(&[ix], &[&authority])
    }

    pub fn ix_void(&self, pool: &Pubkey, caller: &Pubkey) -> Instruction {
        Instruction::new_with_bytes(
            flux_pool::id(),
            &flux_pool::instruction::Void {}.data(),
            flux_pool::accounts::Void {
                caller: *caller,
                pool: *pool,
                vault: vault_address(pool),
                pool_rent_payer: self.payer.pubkey(),
                token_program: token_program(),
            }
            .to_account_metas(None),
        )
    }

    pub fn void_by(&mut self, pool: &Pubkey, caller: &Keypair) -> TxResult {
        let ix = self.ix_void(pool, &caller.pubkey());
        self.send(&[ix], &[caller])
    }

    pub fn ix_refund_voided(&self, pool: &Pubkey, caller: &Pubkey, wallet: &Pubkey, destination: &Pubkey) -> Instruction {
        Instruction::new_with_bytes(
            flux_pool::id(),
            &flux_pool::instruction::RefundVoided {}.data(),
            flux_pool::accounts::RefundVoided {
                caller: *caller,
                pool: *pool,
                entry: entry_address(pool, wallet),
                rent_payer: self.payer.pubkey(),
                vault: vault_address(pool),
                destination: *destination,
                pool_rent_payer: self.payer.pubkey(),
                token_program: token_program(),
            }
            .to_account_metas(None),
        )
    }

    pub fn refund_voided(&mut self, pool: &Pubkey, caller: &Keypair, player: &Player) -> TxResult {
        let ix = self.ix_refund_voided(pool, &caller.pubkey(), &player.wallet.pubkey(), &player.tokens);
        self.send(&[ix], &[caller])
    }

    pub fn ix_begin(&self, pool: &Pubkey, groups: Vec<RankGroupInput>) -> Instruction {
        Instruction::new_with_bytes(
            flux_pool::id(),
            &flux_pool::instruction::BeginSettlement {
                standings_hash: [7u8; 32],
                groups,
            }
            .data(),
            flux_pool::accounts::BeginSettlement {
                payer: self.payer.pubkey(),
                authority: self.authority.pubkey(),
                pool: *pool,
                settlement: settlement_address(pool),
                vault: vault_address(pool),
                system_program: system_program(),
            }
            .to_account_metas(None),
        )
    }

    pub fn begin(&mut self, pool: &Pubkey, pairs: &[(u32, u32)]) -> TxResult {
        let ix = self.ix_begin(pool, groups(pairs));
        let authority = self.authority.insecure_clone();
        self.send(&[ix], &[&authority])
    }

    pub fn ix_cancel(&self, pool: &Pubkey, caller: &Pubkey) -> Instruction {
        Instruction::new_with_bytes(
            flux_pool::id(),
            &flux_pool::instruction::CancelSettlement {}.data(),
            flux_pool::accounts::CancelSettlement {
                caller: *caller,
                pool: *pool,
                settlement: settlement_address(pool),
                rent_payer: self.payer.pubkey(),
            }
            .to_account_metas(None),
        )
    }

    pub fn cancel_by(&mut self, pool: &Pubkey, caller: &Keypair) -> TxResult {
        let ix = self.ix_cancel(pool, &caller.pubkey());
        self.send(&[ix], &[caller])
    }

    pub fn ix_pay(&self, pool: &Pubkey, wallet: &Pubkey, destination: &Pubkey, group_index: u8) -> Instruction {
        Instruction::new_with_bytes(
            flux_pool::id(),
            &flux_pool::instruction::Pay { group_index }.data(),
            flux_pool::accounts::Pay {
                authority: self.authority.pubkey(),
                pool: *pool,
                settlement: settlement_address(pool),
                entry: entry_address(pool, wallet),
                rent_payer: self.payer.pubkey(),
                vault: vault_address(pool),
                destination: *destination,
                token_program: token_program(),
            }
            .to_account_metas(None),
        )
    }

    pub fn pay_to(&mut self, pool: &Pubkey, wallet: &Pubkey, destination: &Pubkey, group_index: u8) -> TxResult {
        let ix = self.ix_pay(pool, wallet, destination, group_index);
        let authority = self.authority.insecure_clone();
        self.send(&[ix], &[&authority])
    }

    pub fn pay(&mut self, pool: &Pubkey, player: &Player, group_index: u8) -> TxResult {
        let (w, t) = (player.wallet.pubkey(), player.tokens);
        self.pay_to(pool, &w, &t, group_index)
    }

    pub fn ix_finish(&self, pool: &Pubkey, organiser_destination: Option<Pubkey>, first_place: &Pubkey) -> Instruction {
        Instruction::new_with_bytes(
            flux_pool::id(),
            &flux_pool::instruction::FinishSettlement {}.data(),
            flux_pool::accounts::FinishSettlement {
                authority: self.authority.pubkey(),
                pool: *pool,
                settlement: settlement_address(pool),
                vault: vault_address(pool),
                organiser_destination,
                first_place_destination: *first_place,
                pool_rent_payer: self.payer.pubkey(),
                token_program: token_program(),
            }
            .to_account_metas(None),
        )
    }

    pub fn finish(&mut self, pool: &Pubkey, first_place: &Pubkey) -> TxResult {
        let ix = self.ix_finish(pool, Some(self.organiser_tokens), first_place);
        let authority = self.authority.insecure_clone();
        self.send(&[ix], &[&authority])
    }

    pub fn ix_close_entry(&self, pool: &Pubkey, caller: &Pubkey, wallet: &Pubkey) -> Instruction {
        Instruction::new_with_bytes(
            flux_pool::id(),
            &flux_pool::instruction::CloseEntry {}.data(),
            flux_pool::accounts::CloseEntry {
                caller: *caller,
                pool: *pool,
                entry: entry_address(pool, wallet),
                rent_payer: self.payer.pubkey(),
            }
            .to_account_metas(None),
        )
    }

    pub fn close_entry(&mut self, pool: &Pubkey, wallet: &Pubkey) -> TxResult {
        let payer = self.payer.pubkey();
        let ix = self.ix_close_entry(pool, &payer, wallet);
        self.send(&[ix], &[])
    }

    /// Lock, post the standings, and move the clock past the payout delay.
    pub fn lock_and_post(&mut self, pool: &Pubkey, pairs: &[(u32, u32)]) {
        ok(self.lock(pool));
        ok(self.begin(pool, pairs));
        let t = self.now();
        self.set_time(t + DELAY as i64);
    }
}

pub fn pool_address(authority: &Pubkey, id: u64) -> Pubkey {
    Pubkey::find_program_address(&[POOL_SEED, authority.as_ref(), &id.to_le_bytes()], &flux_pool::id()).0
}

pub fn vault_address(pool: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[VAULT_SEED, pool.as_ref()], &flux_pool::id()).0
}

pub fn entry_address(pool: &Pubkey, wallet: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[ENTRY_SEED, pool.as_ref(), wallet.as_ref()], &flux_pool::id()).0
}

pub fn settlement_address(pool: &Pubkey) -> Pubkey {
    Pubkey::find_program_address(&[SETTLEMENT_SEED, pool.as_ref()], &flux_pool::id()).0
}
