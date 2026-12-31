set -euo pipefail
set +e
git rev-parse HEAD > ci-out/head.txt
BASE=c9d5d527f3d803137006686c08a5f8bb404fce9c
git fetch -q --depth=1 origin "$BASE"
export CARGO_BUILD_JOBS=3
FILTER='test(scroll_rack) | test(hand_face_down_exile_conceals_head_exile) | test(rack_destroyed_in_response_still_resolves) | test(prompt_hides_pile_from_opponent_and_shows_controller) | test(controller_order_is_applied_both_ways) | test(single_exiled_card_event_stays_private) | test(other_face_down_exile_stays_hidden_from_its_controller) | test(blinked_scroll_rack_still_returns_the_cards_it_exiled) | test(look_instruction_keeps_faces_and_latches_look_only_on_face_down_cards) | test(conceal_step_reading_linked_pile_turns_face_up_card_face_down) | test(hideaway_conceal_face_down_defaults_to_concealing_and_keeps_wire_shape) | test(hideaway)'

run_tests() {
  label="$1"; shift
  cargo nextest run --no-fail-fast "$@" -E "$FILTER" > "ci-out/revert-$label.txt" 2>&1
  echo "== $label exit $?" | tee -a ci-out/revert-summary.txt
  grep -E "^\s+(FAIL|SIGABRT|TIMEOUT) " "ci-out/revert-$label.txt" | sed 's/\x1b\[[0-9;]*m//g' | sort -u | tee -a ci-out/revert-summary.txt
  grep -E "Summary|^error(\[|:)" "ci-out/revert-$label.txt" | sed 's/\x1b\[[0-9;]*m//g' | tail -3 | tee -a ci-out/revert-summary.txt
}
edit() { # file old new — exact replacement, refuses to proceed silently
  python3 - "$@" <<'PY'
import sys
p, old, new = sys.argv[1:4]
s = open(p).read()
assert s.count(old) == 1, f"revert edit did not match exactly once in {p}"
open(p, "w").write(s.replace(old, new))
PY
}
restore() { git checkout -q HEAD -- . ; }

# Control: unchanged head.
run_tests head -p phase-ast -p phase-parser -p phase-engine
# R1: parser drops "face down" on hand exiles again.
git checkout -q "$BASE" -- crates/phase-parser/src/parser/oracle_ir/effect_chain.rs
run_tests R1-parser-face-down -p phase-parser; restore
# R2: "look at the exiled cards" lowers to RevealHand again.
edit crates/phase-parser/src/parser/oracle_effect/imperative.rs '        HandRevealImperativeAst::LookAt {
            target: TargetFilter::ExiledBySource,
            count: None,
            random: false,
        } => Effect::HideawayConceal {
            target: TargetFilter::ExiledBySource,
            grantee: Some(crate::types::ability::PermissionGrantee::AbilityController),
            face_down: crate::types::ability::ExileConcealment::Public,
        },
' ''
run_tests R2-look-lowering -p phase-parser; restore
# R3: look step reads announced targets instead of the linked pile.
edit crates/engine/src/game/effects/hideaway.rs '    let exiled = match target {
        TargetFilter::ExiledBySource => {
            super::put_on_top::cards_exiled_with_source_now(state, ability.source_id)
        }
        other => resolved_object_ids_for_filter(state, ability, other),
    };' '    let exiled = resolved_object_ids_for_filter(state, ability, target);'
run_tests R3-look-pile -p phase-engine; restore
# R4: look step turns every linked card face down.
edit crates/engine/src/game/effects/hideaway.rs 'obj.zone == Zone::Exile && conceals => obj.face_down = true' 'obj.zone == Zone::Exile => obj.face_down = true'
run_tests R4-look-keeps-face -p phase-engine; restore
# R7: conceal mode read from the target shape instead of the typed field.
edit crates/engine/src/game/effects/hideaway.rs 'let conceals = face_down.is_face_down();' 'let conceals = !matches!(target, TargetFilter::ExiledBySource);'
run_tests R7-typed-mode -p phase-engine; restore
# R8: the typed field defaults to the look-only mode (existing conceal payloads would stop concealing).
edit crates/phase-ast/src/types/ability.rs 'default = "ExileConcealment::face_down"' 'default'
run_tests R8-serde-default -p phase-ast -p phase-engine; restore
# R5: owner arrangement gate excludes linked-exile pools again.
git checkout -q "$BASE" -- crates/engine/src/game/effects/put_on_top.rs
run_tests R5-arrangement-gate -p phase-engine; restore
# R6: zone-change event visibility reads only the live object again.
git checkout -q "$BASE" -- crates/engine/src/game/visibility.rs
run_tests R6-event-visibility -p phase-engine; restore
# AI test against R5 (no arrangement prompt means the AI test must fail).
cargo nextest run -p phase-ai --test ai_quality -E 'test(ai_answers_every_scroll_rack_prompt)' > ci-out/revert-ai-head.txt 2>&1; echo "== ai head exit $?" | tee -a ci-out/revert-summary.txt
git checkout -q "$BASE" -- crates/engine/src/game/effects/put_on_top.rs
cargo nextest run -p phase-ai --test ai_quality -E 'test(ai_answers_every_scroll_rack_prompt)' > ci-out/revert-ai-R5.txt 2>&1; echo "== ai R5 exit $?" | tee -a ci-out/revert-summary.txt
grep -E "^\s+(FAIL|SIGABRT) " ci-out/revert-ai-R5.txt | sed 's/\x1b\[[0-9;]*m//g' | tee -a ci-out/revert-summary.txt
restore
git status --short
