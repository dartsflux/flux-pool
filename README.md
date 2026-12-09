# flux-pool

A small Solana program that holds entry fees in a token vault and pays them out by a prize table
fixed when the pool is created. DartsFlux uses it for two things:

- **Crypto competitions**: players pay the entry fee in USDC when they register; when the
  competition is completed the prizes are paid from the vault.
- **Staked challenges**: a pool with exactly two entrants and one prize place (100 percent),
  so the winner takes both stakes.

Status: deployed on Solana mainnet (2026-12-09) from a verifiable build, and on testnet, where it
was exercised end to end. Not audited.

## Trust model, in plain words

Every pool names an **authority** (the DartsFlux server's key; the pool's address is derived from
it, so nobody can create a look-alike pool the server would use) and a **guardian** (a second key
kept off the server).

Money can leave a vault in exactly three ways:

1. **Back to the wallet that paid it**, the exact fee, to a token account that wallet owns
   (withdraw, refund by the authority, refunds of a voided pool).
2. **To entrants, by the prize table**, after the standings are posted and a delay has passed.
3. **The organiser's cut**, to a token account of the organiser wallet named at creation.

What the **authority can** do:

- Co-sign every entry (an entry without its signature fails), so only payments the server built
  exist.
- Lock the pool (closes entering and withdrawing for good), refund any single entry, or void the
  pool, as long as the standings have not been posted.
- Post the standings, and after the delay pay each entry its group's share; finish the
  settlement.

What the **authority cannot** do:

- Change any of a pool's values after creation (fee, token, table, cut, organiser wallet,
  deadline, limits, settle-by, delay, guardian). There is no instruction that writes them.
- Send money anywhere else: refunds and prizes go only to token accounts owned by the entry's own
  wallet, the cut only to the organiser wallet's token account.
- Pay an amount of its choosing: the program computes every amount from the table and the posted
  rank groups. The authority's freedom is **which entrant holds which rank**. That is the trust
  a player places in it.
- Pay before `payout_delay_secs` have passed since posting, pay an entry twice, or post standings
  on a pool that is not locked or has fewer entrants than the minimum.
- Refund or void once standings are posted (so a refund can never come out of a vault that has
  started paying prizes).

The **guardian** can cancel a posting before the first payment (the pool goes back to Locked and
new standings can be posted) and void the pool before posting. It cannot pay anyone. If the
authority's key is stolen, the guardian has the payout delay to cancel a false posting.

**Anyone** can void a pool once its deadline has passed with fewer than the minimum entrants, or
once its settle-by time has passed with no prize paid; then anyone can refund each entry, still
only to the entry's own wallet. So a lost server key, or a server that disappears, ends in
refunds, not stuck money.

**The upgrade key is a second trust.** The program is deployed upgradeable. Whoever holds its
upgrade authority can replace the code, and with it every rule above, for every pool. It is a
single key held by the operator, not a multisig. On testnet it is the operator's fee wallet; on
mainnet it is a separate wallet that is never stored on a server.

## Instructions

| Instruction | Who signs | When | What it does |
|---|---|---|---|
| `create_pool(id, params)` | payer, authority | any time | Creates the pool at `["pool", authority, id]` and its vault at `["vault", pool]`. Refuses: places + cut over 10 000 bps, 0 or more than 16 places, zero fee, `max < min`, `min = 0`, a deadline not in the future, `settle_by <= deadline`, a guardian equal to the authority, a mint not owned by the classic Token program. |
| `enter` | payer, authority, entrant | open, `now < deadline`, `entrants < max` | Moves the fee from the entrant's token account to the vault and creates the entry at `["entry", pool, wallet]` (rent paid by the payer, recorded on the entry). |
| `withdraw` | entrant | open (not locked), `now < deadline` | Refunds the fee to a token account the entrant owns; the entry closes to its rent payer. |
| `lock` | authority | open | Closes enter and withdraw for good. |
| `refund_entry` | authority | before posting | Refunds one entry (same rule as withdraw). |
| `void` | authority or guardian before posting; anyone after the deadline below the minimum, or after settle-by with no prize paid | see left | Marks the pool voided. An empty pool closes at once. |
| `refund_voided` | anyone | voided | Refunds one entry to a token account of its own wallet; the last one closes the vault. |
| `begin_settlement(hash, groups)` | payer, authority | locked, `entrants >= min` | Posts rank groups `(rank, count)`: first rank 1, contiguous (`next.rank = rank + count`), each count at least 1, at most 16 groups, total count at most the entrants; stores the 32-byte standings hash, the pot, the cut and each group's per-head amount. |
| `cancel_settlement` | guardian or authority | posted, no payment yet | Removes the posting; the pool is Locked again. |
| `pay(group_index)` | authority | `now >= posted_at + payout_delay_secs` | Pays one entry its group's per-head amount, to a token account of the entry's wallet with the pool's mint, and closes the entry. The first rank-1 payment records its destination as first place. |
| `finish_settlement` | authority | settling, and every group owed money paid (or `now > settle_by`) | Pays the cut to the organiser's token account (needed only if the cut is above zero), sends everything left in the vault to the recorded first-place token account, closes the vault. |
| `close_entry` | anyone | closed | Returns the rent of an entry that was never paid (unranked, or left unpaid at a settle-by finish). No tokens move. |

Every state change emits an event (`PoolCreated`, `Entered`, `EntryRefunded` with a reason,
`PoolLocked`, `PoolVoided`, `SettlementBegun`, `SettlementCancelled`, `EntryPaid`,
`SettlementFinished`, `EntryClosed`, `PoolClosed`).

Pool states: `Open` (created) -> `Frozen` (first entry) -> `Locked` -> `Posted` -> `Settling`
(first payment) -> `Closed`; `Open`/`Frozen`/`Locked` (and `Posted` after settle-by) -> `Voided`
-> `Closed` once every entry is refunded. `Posted` -> `Locked` by cancel.

## Money rules

- `pot = entry_fee x entrants`, counted when the standings are posted (checked `u128` maths).
- A group at rank `r` with `count` players gets, per head,
  `floor(pot x (bps of places r .. r+count-1) / 10 000 / count)`; places beyond the table are 0.
  Example: ranks 1, 2, 3, 3 on a 50/25/15/10 table pay 50, 25, 12.5 and 12.5 percent.
- The organiser cut is `floor(pot x cut_bps / 10 000)`.
- Everything else in the vault at finish (unallocated places, rounding remainders, tokens sent
  straight to the vault, shares of entries left unpaid at a settle-by finish) goes to first place.

## Decisions where the plan was silent

- **Pot is counted at posting, not at lock.** The authority may still refund an entry of a
  locked pool, so the pot is fixed by `begin_settlement`, after which no refund is possible.
- **`refund_voided` refunds one entry per instruction.** Batching is several instructions in one
  transaction; one entry per instruction means one closed token account cannot fail the others
  when they are sent separately.
- **The vault's authority is the pool address itself**; the vault is a token account at
  `["vault", pool]`. The program never creates any other token account.
- **The guardian must differ from the authority**, and neither the guardian nor the organiser may
  be the all-zero key.
- **`settle_by` must be after the deadline.**
- **A group whose per-head amount is zero** (ranked beyond the table) need not be paid before
  finish; its entries can be paid (a zero transfer that closes the entry) or closed afterwards
  with `close_entry`.
- **Finish needs a paid rank-1 entry**, since that is where the remainder goes. If no rank-1
  entry can be paid (its token account is gone and never re-created), the pool cannot finish;
  before any payment it can still be voided by anyone after settle-by.
- **A voided pool whose vault holds extra tokens** (sent there directly) keeps its vault open
  after the last refund: refunds return exactly the fees, and the program has no other way out
  for those tokens on a voided pool.
- **The settlement account of a voided posting stays** as a record; the pool account itself is
  never closed (it is the public record of the pool).
- **Only the classic SPL Token program is accepted** (`Program<Token>`, `Account<Mint>`), so a
  Token-2022 mint fails at create.

## Build and test

Toolchain used: anchor-cli 1.2.2 (via avm), Solana CLI 4.3.1 (Agave), `cargo-build-sbf` 4.4.0
with platform-tools v1.57; host Rust 1.89.0 from `rust-toolchain.toml` for the tests and the IDL.
Crates are pinned exactly (`anchor-lang`/`anchor-spl` `=1.2.2`, `litesvm` `=0.15.0`), and
`Cargo.lock` is committed.

```sh
anchor build      # target/deploy/flux_pool.so and target/idl/flux_pool.json
cargo test        # LiteSVM, in-process; loads target/deploy/flux_pool.so
cp target/idl/flux_pool.json idl/flux_pool.json   # the published interface
```

`cargo test` needs a fresh `anchor build` first, since the tests load the compiled program.
`cargo test -- --nocapture every_instruction` prints each instruction's compute units (all
under 25 000).

## Program id

`8dVFT16qH8t31NPobfPGTRZHvjqVHc1eB2qHdRBpqNee` on Solana mainnet and on testnet: the same build at
the same address on both. Its keypair is in `target/deploy/` and is not committed; it was needed
only for the first deployment, and the upgrade authority decides everything after that.

| Cluster | Upgrade authority |
|---|---|
| mainnet | `3jn5bnNdApopFpbKtooEhHziPJf8k6zyD5EQbeT3DxLv`, a wallet that is never on a server |
| testnet | `GAVnpLm3uKjFyw2mpvxNA7quAm6GCu8Xsrs3KXkWFZ5K`, the operator's testnet fee wallet |

An earlier build ran on testnet at `CMy8ZTW8UrhjhmvhenvNork4nUDFjY3S7MgaUBNcwfFc` from 2026-12-03;
it is no longer used.

Public RPC endpoints may refuse or throttle the burst of requests `solana program deploy` makes.
`scripts/upload-buffer.mjs` writes an existing upload buffer at a steady rate; the CLI deploy with
`--buffer` then only has to send the final transaction.

## Scripts (not run by the tests)

- `scripts/deploy.sh <cluster> <keypair-path>`: builds, checks the program keypair matches
  `declare_id!`, asks for confirmation, deploys with the given keypair as payer and upgrade
  authority, uploads the IDL. Refuses mainnet unless `FLUX_POOL_ALLOW_MAINNET=1`.
- `scripts/create-stand-in-mint.sh <cluster> <keypair-path> [amount]`: creates a 6-decimal
  classic SPL token to stand in for USDC on testnet (mint keypair kept in `keys/`, ignored by
  git), optionally minting some to the keypair's own account.

## Verifiable build

The program on mainnet was built in Docker from commit
`dca2071cfb4cbac28f1baacae7ef1f9524728de8` of this repository, and the build is reproducible: the
executable hash is `0901067726532ff21ff755013a54a42f5d3e11e8a755e05d448ab3843c5d4399`. The
verification record is on chain, signed by the upgrade authority.

To check it yourself (Docker and `solana-verify` 0.6.1; on an ARM machine set
`DOCKER_DEFAULT_PLATFORM=linux/amd64` first):

```sh
solana-verify verify-from-repo https://github.com/dartsflux/flux-pool \
  --program-id 8dVFT16qH8t31NPobfPGTRZHvjqVHc1eB2qHdRBpqNee \
  --commit-hash dca2071cfb4cbac28f1baacae7ef1f9524728de8 \
  --library-name flux_pool \
  --base-image quay.io/ottersec/anchor:v1.2.2 \
  --arch v3 \
  --cargo-build-sbf-args="--tools-version v1.57" \
  -u <a mainnet RPC URL>
```

Answer no when it offers to upload: only the upgrade authority's record counts.

How it was built and deployed: `anchor build --verifiable`, then
`anchor deploy --verifiable --security-metadata`, which also published the IDL and
`security.json` on chain. `anchor verify` of anchor-cli 1.2.2 does not work with `solana-verify`
0.6.1 (it passes a flag that version does not have), hence the direct command above.
`scripts/deploy.sh` builds without Docker and is for test clusters.
