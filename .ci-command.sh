set -euo pipefail
mkdir -p ci-out
cargo nextest run -p phase-engine --test integration_5 -E 'test(probe2_scroll_rack_runtime)' --no-capture > ci-out/engine-probe.txt 2>&1; echo "engine exit $?"
cargo nextest run -p phase-ai --test ai_quality -E 'test(probe_ai_answers_scroll_rack)' --no-capture > ci-out/ai-probe.txt 2>&1; echo "ai exit $?"
