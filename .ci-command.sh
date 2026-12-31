set -euo pipefail
export CARGO_BUILD_JOBS=2
git rev-parse HEAD > ci-out/head.txt
cargo test -p phase-engine > ci-out/engine.txt 2>&1; echo "engine exit $?" | tee ci-out/engine.exit
grep -E "^test result|FAILED|panicked|^error" ci-out/engine.txt | tail -40
