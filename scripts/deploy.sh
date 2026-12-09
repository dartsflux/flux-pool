#!/usr/bin/env bash
# Deploys flux-pool and publishes its IDL. NOT run by the test suite or CI.
#
#   scripts/deploy.sh <cluster> <keypair-path>
#
#   cluster       testnet | devnet | localnet | mainnet-beta | an RPC URL
#   keypair-path  the deployer's keypair; it pays and becomes the upgrade authority
#
# The program's address is target/deploy/flux_pool-keypair.json (see README, "Program id").
# Mainnet is refused unless FLUX_POOL_ALLOW_MAINNET=1 is set, so it is never deployed there by
# accident. On mainnet the keypair given here must be the upgrade wallet that is kept off every
# server (README, "Trust model").
set -euo pipefail

if [[ $# -ne 2 ]]; then
  echo "usage: $0 <cluster> <keypair-path>" >&2
  exit 2
fi
CLUSTER="$1"
KEYPAIR="$2"
ROOT="$(cd "$(dirname "$0")/.." && pwd)"
cd "$ROOT"

case "$CLUSTER" in
  mainnet-beta|mainnet|*mainnet*)
    if [[ "${FLUX_POOL_ALLOW_MAINNET:-}" != "1" ]]; then
      echo "refusing to deploy to mainnet (set FLUX_POOL_ALLOW_MAINNET=1 to deploy there on purpose)" >&2
      exit 1
    fi
    ;;
esac

if [[ ! -f "$KEYPAIR" ]]; then
  echo "keypair not found: $KEYPAIR" >&2
  exit 1
fi
PROGRAM_KEYPAIR="target/deploy/flux_pool-keypair.json"
if [[ ! -f "$PROGRAM_KEYPAIR" ]]; then
  echo "program keypair not found: $PROGRAM_KEYPAIR (run 'anchor keys sync' after creating one)" >&2
  exit 1
fi

PROGRAM_ID="$(solana address -k "$PROGRAM_KEYPAIR")"
DECLARED="$(grep -o 'declare_id!("[^"]*")' programs/flux-pool/src/lib.rs | sed 's/declare_id!("\(.*\)")/\1/')"
if [[ "$PROGRAM_ID" != "$DECLARED" ]]; then
  echo "program keypair ($PROGRAM_ID) does not match declare_id! ($DECLARED); run 'anchor keys sync' and rebuild" >&2
  exit 1
fi

echo "cluster:          $CLUSTER"
echo "deployer:         $(solana address -k "$KEYPAIR")"
echo "program id:       $PROGRAM_ID"
echo "balance:          $(solana balance -k "$KEYPAIR" --url "$CLUSTER")"
read -r -p "deploy? [y/N] " answer
[[ "$answer" == "y" || "$answer" == "Y" ]] || { echo "aborted"; exit 1; }

NO_DNA=1 anchor build
cp target/idl/flux_pool.json idl/flux_pool.json

# Deploys the program (upgrade authority = the deployer) and uploads the IDL to its
# Program Metadata account.
NO_DNA=1 anchor deploy \
  --program-name flux_pool \
  --program-keypair "$PROGRAM_KEYPAIR" \
  --provider.cluster "$CLUSTER" \
  --provider.wallet "$KEYPAIR"

echo
echo "deployed $PROGRAM_ID to $CLUSTER"
solana program show "$PROGRAM_ID" --url "$CLUSTER"
