set -euo pipefail
mkdir -p ci-out/fixtures
./scripts/gen-card-data.sh > ci-out/gen.log 2>&1; echo "gen-card-data exit $?"
python3 scripts/gen-test-fixture.py > ci-out/fixture.log 2>&1; echo "gen-test-fixture exit $?"
git status --short > ci-out/status.txt
for f in $(git diff --name-only -- crates/engine/tests/fixtures/integration_cards); do cp "$f" ci-out/fixtures/; done
for k in "scroll rack" "summoner's egg" "memory jar" "duplicity" "moonring mirror" "gustha's scepter" "ignorant bliss" "kheru mind-eater" "bane alley broker" "induced amnesia" "suppress" "bottled cloister"; do jq -c --arg k "$k" '{key:$k, abilities: .[$k].abilities, triggers: .[$k].triggers}' client/public/card-data.json; done > ci-out/siblings.jsonl 2>&1
cargo nextest run -p phase-parser -p phase-engine -p phase-ai --no-fail-fast -E 'test(scroll_rack) | test(hand_face_down_exile_conceals_head_exile) | test(ai_answers_every_scroll_rack_prompt) | test(rack_destroyed_in_response_still_resolves) | test(prompt_hides_pile_from_opponent_and_shows_controller) | test(controller_order_is_applied_both_ways) | test(single_exiled_card_event_stays_private) | test(other_face_down_exile_stays_hidden_from_its_controller) | test(exile_in_face_down_pile)' > ci-out/focused.txt 2>&1; echo "focused exit $?"
grep -E "^\s+(PASS|FAIL|SIGABRT|TIMEOUT)|Summary|error(\[|:)" ci-out/focused.txt | tail -60
cargo nextest run -p phase-ast -p phase-parser -p phase-engine -p phase-ai --no-fail-fast > ci-out/full.txt 2>&1; echo "full exit $?"
grep -E "^\s+(FAIL|SIGABRT|SIGSEGV|TIMEOUT)|Summary" ci-out/full.txt | tail -60
