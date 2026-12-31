set -euo pipefail
git rev-parse HEAD > ci-out/head.txt
export CARGO_BUILD_JOBS=3
cargo clippy-strict > ci-out/clippy.txt 2>&1; echo "clippy exit $?" | tee ci-out/clippy.exit
cargo test -p phase-parser -p phase-ast > ci-out/parser-ast.txt 2>&1; echo "parser-ast exit $?" | tee ci-out/parser-ast.exit
export CARGO_BUILD_JOBS=2
cargo test -p phase-engine > ci-out/engine.txt 2>&1; echo "engine exit $?" | tee ci-out/engine.exit
cargo test -p phase-ai --test ai_quality ai_answers_every_scroll_rack_prompt > ci-out/ai.txt 2>&1; echo "ai exit $?" | tee ci-out/ai.exit
for f in parser-ast engine ai; do echo "== $f"; grep -E "^test result|FAILED|panicked|^error" ci-out/$f.txt | grep -v " 0 failed" | tail -20; echo "ok results: $(grep -c '^test result: ok' ci-out/$f.txt)"; done
grep -E "^error|^warning: unused" ci-out/clippy.txt | head
