#!/usr/bin/env bash
# Offline research runs. See docs/zh/core/agents/decision-implementation.md.
set -euo pipefail
cd "$(dirname "$0")/.."
if (( $# > 1 )) || { (( $# == 1 )) && [[ $1 != --full ]]; }; then
    echo "Usage: bash scripts/check_decision_studies.sh [--full]" >&2
    exit 2
fi
python3 -c 'import sys
if sys.version_info < (3, 11) or not __debug__:
    sys.exit("Use Python 3.11+ with assertions enabled")'

merge=.cache/decision-theory/all.zip
walk=.cache/decision-memory/murakami.zip
measures=.cache/decision-motivation/measures.csv
motion=.cache/decision-motivation/processed_data.csv
vision=.cache/decision-vision/tracks.tar.gz
recall=.cache/decision-options/study3.xlsx
overtake=.cache/decision-options/data.zip
crossing=.cache/decision-reciprocal/queens.zip
if [[ ${1:-} == --full ]]; then
    missing=0
    for file in "$merge" "$walk" "$measures" "$motion" "$vision" "$recall" "$overtake" "$crossing"; do
        if [[ ! -s $file ]]; then
            echo "Missing input: $file" >&2
            missing=1
        fi
    done
    if (( missing )); then
        echo "See the data instructions in the individual reports or omit --full." >&2
        exit 1
    fi
fi

mkdir -p .cache
out=$(mktemp -d .cache/decision-studies.XXXXXXXX)
echo "Results: $out"
python3 -V > "$out/python.txt"

run_study() {
    local name=$1
    shift
    echo "Running $name"
    python3 "scripts/study_$name.py" "$@" > "$out/$name.txt"
}

if [[ ${1:-} == --full ]]; then
    run_study dyadic_merge "$merge"
    run_study motion_history "$walk"
    run_study action_revision "$merge" "$walk"
    run_study motivation "$measures" "$motion"
    run_study active_vision "$vision" --viewer "$out/vision.html"
    run_study action_options --recall "$recall" --overtaking "$overtake"
    run_study decision_lifecycle --trace "$out/trace.jsonl"
    run_study reciprocal --queensway "$crossing" --viewer "$out/reciprocal.html"
    run_study naturalness "$crossing" --cases 4 10 14
    run_study intention --queensway "$crossing" --cases 4 10 14
else
    run_study action_options
    run_study decision_lifecycle --trace "$out/trace.jsonl"
    run_study reciprocal
    run_study intention
fi
run_study recovery
echo "Completed: $out"
