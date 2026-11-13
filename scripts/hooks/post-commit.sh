#!/usr/bin/env bash
# post-commit: run the full pipeline in the background so commits stay instant.
# A newer commit cancels the run for the older one. Results:
#   .git/lectern-pipeline/<short-sha>.log   (latest also at .git/lectern-pipeline/latest.log)
#   desktop notification when it finishes (notify-send, if available)
# Skip with LECTERN_NO_PIPELINE=1 (e.g. during big rebases).
set -euo pipefail
[[ -n "${LECTERN_NO_PIPELINE:-}" ]] && exit 0

top=$(git rev-parse --show-toplevel)
dir="$(git rev-parse --absolute-git-dir)/lectern-pipeline"   # per-worktree
mkdir -p "$dir"
sha=$(git rev-parse --short HEAD)
log="$dir/$sha.log"
pidfile="$dir/running.pid"

# Cancel the previous run (whole process group).
if [[ -f $pidfile ]]; then
  old=$(cat "$pidfile")
  kill -TERM -- "-$old" 2>/dev/null || true
fi

setsid bash -c '
  top=$1 log=$2 sha=$3 pidfile=$4 dir=$5
  echo $$ >"$pidfile"
  branch=$(git -C "$top" rev-parse --abbrev-ref HEAD)
  { echo "pipeline for $sha on $branch — $(date -Is)"; "$top/scripts/pipeline.sh"; } >"$log" 2>&1
  status=$?
  ln -sf "$log" "$dir/latest.log"
  [[ $(cat "$pidfile" 2>/dev/null) == $$ ]] && rm -f "$pidfile"
  if command -v notify-send >/dev/null; then
    if ((status == 0)); then
      notify-send -a Lectern "Pipeline passed" "$branch @ $sha"
    else
      notify-send -a Lectern -u critical "Pipeline FAILED" "$branch @ $sha — $(grep -a "PIPELINE FAILED" "$log" | sed "s/.*FAILED:[^ ]* //")
$log"
    fi
  fi
' _ "$top" "$log" "$sha" "$pidfile" "$dir" </dev/null >/dev/null 2>&1 &

echo "lectern: pipeline for $sha running in background → $log"
