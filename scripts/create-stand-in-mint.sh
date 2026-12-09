#!/usr/bin/env bash
# Creates a 6-decimal stand-in for USDC on a test cluster (classic SPL Token program, the only
# token program flux-pool accepts). NOT run by the test suite or CI.
#
#   scripts/create-stand-in-mint.sh <cluster> <keypair-path> [initial-amount]
#
#   cluster         testnet | devnet | localnet | an RPC URL (mainnet is refused)
#   keypair-path    pays, and becomes the mint authority (keep it for the faucet)
#   initial-amount  optional whole tokens minted to the keypair's own token account
#
# Prints the mint address; put it in the server's Solana settings. The mint's keypair is
# written to keys/ (ignored by git); only its address matters afterwards.
set -euo pipefail

if [[ $# -lt 2 || $# -gt 3 ]]; then
  echo "usage: $0 <cluster> <keypair-path> [initial-amount]" >&2
  exit 2
fi
CLUSTER="$1"
KEYPAIR="$2"
AMOUNT="${3:-}"
TOKEN_PROGRAM="TokenkegQfeZyiNwAJbNbGKPFXCWuBvf9Ss623VQ5DA"

case "$CLUSTER" in
  *mainnet*) echo "refusing: a stand-in mint is for test clusters only" >&2; exit 1 ;;
esac
[[ -f "$KEYPAIR" ]] || { echo "keypair not found: $KEYPAIR" >&2; exit 1; }

OWNER="$(solana address -k "$KEYPAIR")"
echo "cluster: $CLUSTER"
echo "payer and mint authority: $OWNER"

# The mint's own keypair is kept beside the repository's other keypairs (ignored by git).
mkdir -p keys
MINT_KEYPAIR="keys/stand-in-mint-$(date +%Y%m%d%H%M%S).json"
solana-keygen new --no-bip39-passphrase --silent --outfile "$MINT_KEYPAIR"
MINT="$(solana address -k "$MINT_KEYPAIR")"

spl-token create-token "$MINT_KEYPAIR" \
  --program-id "$TOKEN_PROGRAM" \
  --decimals 6 \
  --url "$CLUSTER" \
  --fee-payer "$KEYPAIR" \
  --mint-authority "$OWNER"
echo "mint: $MINT"

if [[ -n "$AMOUNT" ]]; then
  spl-token create-account "$MINT" --url "$CLUSTER" --fee-payer "$KEYPAIR" --owner "$OWNER"
  spl-token mint "$MINT" "$AMOUNT" --url "$CLUSTER" --fee-payer "$KEYPAIR" --mint-authority "$KEYPAIR"
fi

echo
echo "stand-in mint ready: $MINT (6 decimals, classic SPL Token)"
