set -euo pipefail
export CARGO_BUILD_JOBS=3
export CARGO_TARGET_DIR="$PWD/target"
mkdir -p ci-out/head ci-out/base
git rev-parse HEAD > ci-out/head.txt
./scripts/gen-card-data.sh > ci-out/head/gen.log 2>&1; echo "head gen $?"
cargo coverage > ci-out/head/coverage.txt 2>&1; echo "head coverage $?"
cargo semantic-audit > ci-out/head/sa.log 2>&1; echo "head sa $?"
cp client/public/coverage-data.json client/public/coverage-summary.json ci-out/head/ ; cp data/semantic-audit.json ci-out/head/ 2>/dev/null
git fetch -q --depth=1 origin c9d5d527f3d803137006686c08a5f8bb404fce9c && git worktree add -q ../basewt FETCH_HEAD
rsync -a --ignore-existing data/ ../basewt/data/ ; rm -f ../basewt/data/semantic-audit.*
( cd ../basewt && ./scripts/gen-card-data.sh > ../$(basename $OLDPWD)/ci-out/base/gen.log 2>&1; echo "base gen $?"; cargo coverage > /tmp/base-cov.txt 2>&1; echo "base coverage $?"; cargo semantic-audit > /tmp/base-sa.log 2>&1; echo "base sa $?"; cp client/public/coverage-data.json client/public/coverage-summary.json data/semantic-audit.json "$OLDPWD/ci-out/base/" ; cp /tmp/base-cov.txt "$OLDPWD/ci-out/base/coverage.txt"; cp /tmp/base-sa.log "$OLDPWD/ci-out/base/sa.log" )
python3 - <<'PY' | tee ci-out/compare.txt
import json
def load(p):
    d=json.load(open(p)); cards=d.get("cards", d) if isinstance(d,dict) else d
    if isinstance(cards,dict): cards=[dict(v,name=k) for k,v in cards.items()]
    return d,{c.get("name") or c.get("card_name"):c for c in cards}
hd,h=load("ci-out/head/coverage-data.json"); bd,b=load("ci-out/base/coverage-data.json")
k=next(iter(h.values())); print("card keys:", sorted(k.keys())[:30])
def sup(c): return c.get("supported")
def gc(c): return c.get("gap_count", len(c.get("gaps",[]) or []))
print("scroll rack head:", {x:h.get("Scroll Rack",{}).get(x) for x in ("supported","gap_count")}, "base:", {x:b.get("Scroll Rack",{}).get(x) for x in ("supported","gap_count")})
print("supported head", sum(1 for c in h.values() if sup(c)), "base", sum(1 for c in b.values() if sup(c)), "cards head", len(h), "base", len(b))
for n in sorted(set(h)|set(b)):
    x,y=b.get(n),h.get(n)
    if x is None or y is None: print("MISSING", n, "base" if x is None else "head"); continue
    if sup(x)!=sup(y) or gc(x)!=gc(y): print("CHANGED", n, "supported", sup(x),"->",sup(y), "gaps", gc(x),"->",gc(y))
for side in ("base","head"):
    try:
        s=json.load(open(f"ci-out/{side}/semantic-audit.json")); print(side,"semantic-audit top keys", list(s)[:10] if isinstance(s,dict) else type(s))
    except Exception as e: print(side,"sa load fail",e)
PY
