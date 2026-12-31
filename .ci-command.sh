set -euo pipefail
export CARGO_BUILD_JOBS=3
git rev-parse HEAD > ci-out/head.txt
cargo clippy-strict > ci-out/clippy.txt 2>&1; echo "clippy exit $?" | tee ci-out/clippy.exit
cargo test -p phase-parser -p phase-ast > ci-out/parser-ast.txt 2>&1; echo "parser-ast exit $?" | tee ci-out/parser-ast.exit
grep -E "^test result|FAILED|panicked" ci-out/parser-ast.txt | tail -30
tail -5 ci-out/clippy.txt
