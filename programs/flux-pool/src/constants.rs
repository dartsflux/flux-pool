use anchor_lang::prelude::*;

/// Seed of a pool address: `[POOL_SEED, authority, id as little-endian u64]`.
#[constant]
pub const POOL_SEED: &[u8] = b"pool";

/// Seed of a pool's vault token account: `[VAULT_SEED, pool]`.
#[constant]
pub const VAULT_SEED: &[u8] = b"vault";

/// Seed of an entry: `[ENTRY_SEED, pool, entrant wallet]`.
#[constant]
pub const ENTRY_SEED: &[u8] = b"entry";

/// Seed of a pool's settlement: `[SETTLEMENT_SEED, pool]`.
#[constant]
pub const SETTLEMENT_SEED: &[u8] = b"settlement";

/// Most prize places a pool's table may name, and most rank groups a settlement may post.
#[constant]
pub const MAX_PLACES: u8 = 16;

/// Basis points in one whole (100 percent).
#[constant]
pub const BPS_DENOMINATOR: u16 = 10_000;
