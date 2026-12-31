set -euo pipefail
export CARGO_BUILD_JOBS=2
cargo nextest run -p phase-parser -p phase-engine -p phase-ai --no-fail-fast --test-threads 3 -E 'test(scroll_rack) | test(hand_face_down_exile_conceals_head_exile) | test(ai_answers_every_scroll_rack_prompt) | test(rack_destroyed_in_response_still_resolves) | test(prompt_hides_pile_from_opponent_and_shows_controller) | test(controller_order_is_applied_both_ways) | test(single_exiled_card_event_stays_private) | test(other_face_down_exile_stays_hidden_from_its_controller) | test(exile_in_face_down_pile)' > ci-out/focused.txt 2>&1; echo "focused exit $?"
grep -E "^error|^\s+(PASS|FAIL|SIGABRT|TIMEOUT)|Summary" ci-out/focused.txt | tail -40
grep -B2 -A12 "^error\[" ci-out/focused.txt | head -120
