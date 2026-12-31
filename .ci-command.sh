set -euo pipefail
set -o pipefail
mkdir -p ci-out
cargo nextest run -p phase-engine --test integration_5 -E 'test(probe_scroll_rack_runtime)' --no-capture 2>&1 | grep -v "^\s*Compiling" > ci-out/engine-probe.txt; echo "engine exit $?"
cargo nextest run -p phase-ai --test ai_quality -E 'test(probe_ai_answers_scroll_rack)' --no-capture 2>&1 | grep -v "^\s*Compiling" > ci-out/ai-probe.txt; echo "ai exit $?"
tail -5 ci-out/engine-probe.txt ci-out/ai-probe.txt
