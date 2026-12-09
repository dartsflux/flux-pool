use anchor_lang::prelude::*;

#[error_code]
pub enum PoolError {
    #[msg("Entry fee must be greater than zero")]
    ZeroFee,
    #[msg("The prize table must have between 1 and 16 places")]
    BadPlaceCount,
    #[msg("Prize places plus organiser cut exceed 100 percent")]
    SharesOverHundredPercent,
    #[msg("Minimum entrants must be at least 1 and no more than the maximum")]
    BadEntrantLimits,
    #[msg("The registration deadline must be in the future")]
    DeadlineNotInFuture,
    #[msg("Settle-by must be after the registration deadline")]
    SettleByBeforeDeadline,
    #[msg("The guardian must be a key other than the authority")]
    GuardianIsAuthority,
    #[msg("A required wallet is the default (all-zero) key")]
    ZeroKey,
    #[msg("The pool does not accept entries in its current state")]
    NotOpen,
    #[msg("The registration deadline has passed")]
    DeadlinePassed,
    #[msg("The pool is full")]
    PoolFull,
    #[msg("Settlement has begun; refunds are closed")]
    SettlementStarted,
    #[msg("The pool is not locked")]
    NotLocked,
    #[msg("Fewer entrants than the minimum")]
    BelowMinimum,
    #[msg("The caller may not void this pool now")]
    VoidNotAllowed,
    #[msg("The pool is not voided")]
    NotVoided,
    #[msg("Rank groups must not be empty and at most 16")]
    BadGroupCount,
    #[msg("The first rank group must be rank 1")]
    NoFirstPlace,
    #[msg("Rank groups must be contiguous and each hold at least one player")]
    GroupsNotContiguous,
    #[msg("Rank groups hold more players than there are entrants")]
    GroupsExceedEntrants,
    #[msg("Only the authority or the guardian may do this")]
    NotAuthorityOrGuardian,
    #[msg("Standings are not posted, or a payment has already been made")]
    NotPosted,
    #[msg("The pool is not being settled")]
    NotSettling,
    #[msg("The payout delay has not passed")]
    PayoutDelayNotPassed,
    #[msg("No such rank group")]
    BadGroupIndex,
    #[msg("Every player of this rank group has been paid")]
    GroupFull,
    #[msg("Payments are outstanding and settle-by has not passed")]
    PaymentsOutstanding,
    #[msg("No first-place entry has been paid yet")]
    FirstPlaceNotPaid,
    #[msg("The destination is not the recorded first-place token account")]
    WrongFirstPlaceAccount,
    #[msg("An organiser token account is required when the cut is above zero")]
    OrganiserAccountMissing,
    #[msg("The vault holds less than the pot")]
    VaultShort,
    #[msg("The pool is not closed")]
    NotClosed,
    #[msg("The pool is already voided or closed")]
    AlreadyFinished,
    #[msg("Arithmetic overflow")]
    Overflow,
}
