# Security policy

flux-pool holds other people's money. If you find a way to move tokens out of a vault other than
the three described in the README (refund to the paying wallet, prizes by the frozen table, the
organiser cut to the frozen organiser wallet), to block refunds, or to pay anyone twice, please
tell us privately before you tell anyone else.

## How to report

- Email: hello@dartsflux.com
- Include: the program id and cluster, the instruction(s) involved, a transaction signature or a
  LiteSVM test that reproduces it, and what you expected to happen.
- Please do not open a public issue, and do not exploit the problem beyond what proves it
  (testnet only, your own pools).

We will acknowledge a report within 3 working days, keep you told of progress, and credit you
when the fix ships unless you would rather stay unnamed.

## Scope

In scope: the program in `programs/flux-pool`. Out of scope: the DartsFlux servers and apps
(report those through the same address, they are handled separately), third-party wallets, and
the Solana runtime itself.

## What to know before you look

- The program is upgradeable; its upgrade authority is a second point of trust (README, "Trust
  model").
- The pool's authority decides which entrant holds which rank. That is by design, not a finding.
- Not audited yet.
