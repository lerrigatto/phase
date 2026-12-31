set -euo pipefail
set +e
export CARGO_BUILD_JOBS=3
export CARGO_TARGET_DIR="$PWD/target"
TOP="$PWD"
mkdir -p ci-out/head ci-out/base
git rev-parse HEAD > ci-out/head.txt
./scripts/gen-card-data.sh > ci-out/head/gen.log 2>&1; echo "head gen $?"
cargo coverage > ci-out/head/coverage.txt 2>&1; echo "head coverage $?"
cargo semantic-audit > ci-out/head/sa.log 2>&1; echo "head sa $?"
cp client/public/coverage-data.json client/public/coverage-summary.json data/semantic-audit.json ci-out/head/
gzip -c client/public/card-data.json > ci-out/head/card-data.json.gz
python3 scripts/gen-test-fixture.py --check --export-path client/public/card-data.json > ci-out/fixture-check.txt 2>&1; echo "fixture check $?" | tee -a ci-out/fixture-check.txt
git fetch -q --depth=1 origin c9d5d527f3d803137006686c08a5f8bb404fce9c && git worktree add -q ../basewt FETCH_HEAD
rsync -a --ignore-existing data/ ../basewt/data/ ; rm -f ../basewt/data/semantic-audit.*
cd ../basewt
./scripts/gen-card-data.sh > "$TOP/ci-out/base/gen.log" 2>&1; echo "base gen $?"
cargo coverage > "$TOP/ci-out/base/coverage.txt" 2>&1; echo "base coverage $?"
cargo semantic-audit > "$TOP/ci-out/base/sa.log" 2>&1; echo "base sa $?"
cp client/public/coverage-data.json client/public/coverage-summary.json data/semantic-audit.json "$TOP/ci-out/base/"
gzip -c client/public/card-data.json > "$TOP/ci-out/base/card-data.json.gz"
python3 scripts/gen-test-fixture.py --check --export-path client/public/card-data.json > "$TOP/ci-out/fixture-check-base.txt" 2>&1; echo "base fixture check $?" | tee -a "$TOP/ci-out/fixture-check-base.txt"
cd "$TOP"
head -1 ci-out/fixture-check.txt ci-out/fixture-check-base.txt
diff <(grep '^  ' ci-out/fixture-check-base.txt) <(grep '^  ' ci-out/fixture-check.txt) > ci-out/fixture-check-diff.txt; echo "fixture-check uncovered-list diff exit $? (0 = identical head vs base)"
python3 - <<'PY' | tee ci-out/compare.txt
import json, gzip
def cov(p): return {c["card_name"]: c for c in json.load(open(p))["cards"]}
h = cov("ci-out/head/coverage-data.json"); b = cov("ci-out/base/coverage-data.json")
print("scroll rack head", {k: h["Scroll Rack"][k] for k in ("supported", "gap_count")}, "base", {k: b["Scroll Rack"][k] for k in ("supported", "gap_count")})
print("supported head", sum(c["supported"] for c in h.values()), "base", sum(c["supported"] for c in b.values()), "cards", len(h), len(b))
for n in sorted(set(h) | set(b)):
    x, y = b.get(n), h.get(n)
    if x is None or y is None:
        print("MISSING", n); continue
    if x["supported"] != y["supported"] or x["gap_count"] != y["gap_count"]:
        print("COVERAGE CHANGED", n, x["supported"], "->", y["supported"], "gaps", x["gap_count"], "->", y["gap_count"])
sb = json.load(open("ci-out/base/semantic-audit.json")); sh = json.load(open("ci-out/head/semantic-audit.json"))
for k in ("total_supported_audited", "cards_with_findings", "finding_counts"):
    print("semantic-audit", k, "base", sb[k], "head", sh[k])
fb = {c.get("card_name"): json.dumps(c, sort_keys=True) for c in sb["flagged_cards"]}
fh = {c.get("card_name"): json.dumps(c, sort_keys=True) for c in sh["flagged_cards"]}
print("semantic-audit newly flagged", sorted(set(fh) - set(fb)), "cleared", sorted(set(fb) - set(fh)), "changed", sorted(n for n in fh if n in fb and fh[n] != fb[n]))
def cd(p):
    d = json.load(gzip.open(p))
    if isinstance(d, dict) and "cards" in d:
        d = d["cards"]
    if isinstance(d, list):
        d = {str(c.get("name")): c for c in d}
    return d
cb = cd("ci-out/base/card-data.json.gz"); ch = cd("ci-out/head/card-data.json.gz")
diff = [k for k in sorted(set(cb) | set(ch)) if json.dumps(cb.get(k), sort_keys=True) != json.dumps(ch.get(k), sort_keys=True)]
print("card-data entries changed:", len(diff))
for k in diff:
    print("  CARD-DATA CHANGED", k)
PY
