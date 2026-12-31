#!/usr/bin/env bash
set -euo pipefail

case "$1" in
  windows) count=3; platforms=windows; artifact=bench-receipt-windows-x64; output=receipts-x64 ;;
  linux) count=1; platforms=unix; artifact=bench-receipt-unix-linux; output=bench-out ;;
  *) exit 2 ;;
esac
# Share the allocation budget across the series. CPU mismatches can arrive in bursts.
measured=0
for attempt in {1..30}; do
  run_id=$(gh api "repos/$GITHUB_REPOSITORY/actions/workflows/bench.yml/dispatches" \
    -f "ref=$REF" -f "inputs[platforms]=$platforms" -F return_run_details=true \
    -f "inputs[candidate_run]=$GITHUB_RUN_ID" \
    -f "inputs[harness_sha]=$GITHUB_SHA" \
    -f "inputs[reviewed_sha]=$BENCH_SHA" \
    -f "inputs[candidate_version]=$VERSION" --jq '.workflow_run_id')
  [[ "$run_id" =~ ^[0-9]+$ ]]
  echo "$1 VM $((measured + 1))/$count, allocation $attempt: $GITHUB_SERVER_URL/$GITHUB_REPOSITORY/actions/runs/$run_id"
  endpoint="repos/$GITHUB_REPOSITORY/actions/runs/$run_id"
  # The dispatch response can precede visibility on GitHub's read replicas.
  for _ in {1..10}; do
    if run=$(gh api "$endpoint"); then break; fi
    sleep 2
  done
  [[ -n "$run" ]]
  while [[ $(jq -r .status <<< "$run") != completed ]]; do
    sleep 15
    run=$(gh api "$endpoint")
  done
  if [[ $(jq -r .conclusion <<< "$run") == success ]]; then
    target=$output
    if (( count > 1 )); then target="$output/$run_id"; fi
    gh run download "$run_id" -n "$artifact" -D "$target"
    (( ++measured == count )) && break
    continue
  fi
  # Never replace a measurement. Retry only an explicit CPU rejection before setup.
  gh api "$endpoint/jobs" |
    jq -e '[.jobs[] | select(.conclusion == "failure") | .steps[] | select(.conclusion == "failure") | .name] == ["Reject different CPU allocation"]'
done
(( measured == count ))
