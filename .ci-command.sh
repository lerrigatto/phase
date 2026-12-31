set -euo pipefail
./scripts/gen-card-data.sh > ci-out/gen.log 2>&1 || { tail -40 ci-out/gen.log; exit 1; }
cargo coverage > ci-out/coverage.log 2>&1 || true
tail -5 ci-out/coverage.log
ls -la client/public/*.json data/*.json | head -30
python3 - <<'PY'
import json,glob,re
names=["scroll rack","ink-eyes, servant of oni","draco","assimilation assessor","võx, child of the collective","duplicant","fractured powerstone","ichor elixir","commander spock","captain kirk, boldly going","chief montgomery scott","starfleet communicator","t'pring, never parted"]
d=json.load(open('client/public/card-data.json'))
out={n:d.get(n) for n in names} if isinstance(d,dict) else {}
json.dump(out,open('ci-out/cards.json','w'),indent=1,ensure_ascii=False)
print({n:bool(v) for n,v in out.items()})
for f in glob.glob('client/public/*coverage*.json')+glob.glob('data/*coverage*.json'):
    c=json.load(open(f)); rows=[]
    def walk(x):
        if isinstance(x,dict):
            k=str(x.get('card_name') or x.get('name') or '').lower()
            if k in names and ('supported' in x or 'gap_count' in x): rows.append(x)
            else: [walk(v) for v in x.values()]
        elif isinstance(x,list): [walk(v) for v in x]
    walk(c); json.dump(rows,open('ci-out/cov-'+f.split('/')[-1],'w'),indent=1,ensure_ascii=False)
    for r in rows: print(f,r.get('card_name') or r.get('name'),r.get('supported'),r.get('gap_count'),str(r.get('gap_details') or r.get('missing_handlers') or '')[:300])
PY
