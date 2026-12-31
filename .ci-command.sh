set -euo pipefail
mkdir -p ci-out/fixtures
./scripts/gen-card-data.sh > ci-out/gen.log 2>&1; echo "gen-card-data exit $?"
python3 scripts/gen-test-fixture.py > ci-out/fixture.log 2>&1; echo "gen-test-fixture exit $?"
git status --short > ci-out/status.txt
for f in $(git diff --name-only -- crates/engine/tests/fixtures/integration_cards); do cp "$f" ci-out/fixtures/; done
for k in "scroll rack" "summoner's egg" "memory jar" "duplicity" "moonring mirror" "gustha's scepter" "ignorant bliss" "kheru mind-eater" "bane alley broker" "induced amnesia" "suppress" "bottled cloister"; do jq -c --arg k "$k" '{key:$k, abilities: .[$k].abilities, triggers: .[$k].triggers}' client/public/card-data.json; done > ci-out/siblings.jsonl 2>&1
gzip -c client/public/card-data.json > ci-out/card-data.json.gz
cat ci-out/status.txt
