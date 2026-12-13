#!/usr/bin/env bash
# Defib mainnet deploy runbook (each step is idempotent / re-runnable; stops on first error).
#   Inputs (env): KEYS=<dir with dev-wallet.json, defib-program-keypair.json, operator.json, selector.json, crank.json>
#                 RPC=<mainnet RPC url>  SO=<verified build .so>  MULTISIG_VAULT=<Squads vault PDA, set after step 4>
#   Steps: 1 deploy  2 close buffers  3 initialize (needs current upgrade authority = dev wallet)  4 (squads.ts create)
#          5 hand upgrade authority to the multisig vault  6 verify
set -euo pipefail
: "${KEYS:?}"; : "${RPC:?}"; : "${SO:?}"
PID=$(solana address -k "$KEYS/defib-program-keypair.json")
DEV="$KEYS/dev-wallet.json"
step="${1:-help}"
case "$step" in
  deploy)
    SIZE=$(stat -c %s "$SO"); MAXLEN=$(( SIZE + SIZE / 8 ))   # +12.5% headroom for future pump account changes
    echo "program $PID  so=$SIZE bytes  max-len=$MAXLEN  rent≈$(solana rent $MAXLEN -u "$RPC" | awk '{print $NF, $(NF-1)}')"
    solana program deploy "$SO" --program-id "$KEYS/defib-program-keypair.json" --keypair "$DEV" \
      --upgrade-authority "$DEV" --max-len "$MAXLEN" -u "$RPC" --with-compute-unit-price 50000 --max-sign-attempts 20 ;;
  buffers)
    solana program show --buffers -k "$DEV" -u "$RPC"
    solana program close --buffers -k "$DEV" -u "$RPC" --bypass-warning || true
    solana program show --buffers -k "$DEV" -u "$RPC" ;;
  init)
    (cd "$(dirname "$0")/../../app/chain" && CLUSTER=mainnet RPC_URL="$RPC" KEY_DIR="$KEYS" DEFIB_PROGRAM_ID="$PID" npx tsx src/cli.ts init) ;;
  authority)
    : "${MULTISIG_VAULT:?set MULTISIG_VAULT to the Squads vault PDA}"
    solana program set-upgrade-authority "$PID" --new-upgrade-authority "$MULTISIG_VAULT" --skip-new-upgrade-authority-signer-check \
      --upgrade-authority "$DEV" -k "$DEV" -u "$RPC" ;;
  show)
    solana program show "$PID" -u "$RPC" -k "$DEV"; solana balance -k "$DEV" -u "$RPC" ;;
  *) echo "usage: $0 deploy|buffers|init|authority|show" ;;
esac
