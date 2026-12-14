//! Jace's Capenna: "Whenever an Angel dies, its controller chooses up to one
//! target noncreature permanent. Destroy it."
//!
//! The dead Angel's controller announces the optional target. That chooser is
//! the event-relative `ParentTargetController`, read while the trigger's
//! targets are being collected. The CR 115.6 + CR 608.2c guard on a declined
//! optional announcement must not fire before the announcement is made, or
//! the trigger's controller would be asked instead.
//!
//! Hosting: planes cannot be placed by `GameScenario`, and the trigger's
//! zones include the battlefield, so the verbatim ability line is hosted on a
//! battlefield enchantment (the Selesnya Loft Gardens precedent).
//!
//! CR references (verified against docs/MagicCompRules.txt):
//!   - CR 115.6: an ability that allows zero targets is targeted only if one
//!     or more targets were chosen.
//!   - CR 601.2c + CR 603.3d: targets are announced as the triggered ability
//!     is put on the stack.
//!   - CR 608.2c: the ability follows its instructions in order.

use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::types::ability::{TargetFilter, TargetRef};
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaCost, ManaCostShard, ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

const JACES_CAPENNA_ANGEL_LINE: &str =
    "Whenever an Angel dies, its controller chooses up to one target noncreature permanent. Destroy it.";
const MURDER_ORACLE: &str = "Destroy target creature.";

fn build() -> (GameRunner, ObjectId, ObjectId, ObjectId) {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let host = scenario
        .add_enchantment_from_oracle(P0, "Jace's Capenna", JACES_CAPENNA_ANGEL_LINE)
        .id();
    let angel = scenario
        .add_creature(P1, "Angel", 3, 3)
        .with_subtypes(vec!["Angel"])
        .id();
    let murder = scenario
        .add_spell_to_hand_from_oracle(P0, "Murder", true, MURDER_ORACLE)
        .with_mana_cost(ManaCost::Cost {
            shards: vec![ManaCostShard::Black, ManaCostShard::Black],
            generic: 1,
        })
        .id();
    scenario.with_mana_pool(
        P0,
        [ManaType::Colorless, ManaType::Black, ManaType::Black]
            .into_iter()
            .map(|color| ManaUnit::new(color, ObjectId(0), false, vec![]))
            .collect(),
    );
    (scenario.build(), host, angel, murder)
}

/// R9: the dead Angel's controller (P1) is asked to choose the target of the
/// trigger controlled by Jace's Capenna's controller (P0), and the chosen
/// permanent is destroyed.
#[test]
fn jaces_capenna_dead_angels_controller_chooses_the_target() {
    let (mut runner, host, angel, murder) = build();

    // Precondition: the hosted line parsed to an event-relative optional chooser.
    let execute = runner.state().objects[&host]
        .trigger_definitions
        .as_slice()
        .iter()
        .find_map(|entry| entry.definition.execute.clone())
        .expect("the hosted line parses to a trigger");
    assert_eq!(
        execute.target_chooser,
        Some(TargetFilter::ParentTargetController),
        "the dead Angel's controller announces the target"
    );
    assert!(
        execute
            .multi_target
            .as_ref()
            .is_some_and(|spec| spec.min_is_fixed_zero()),
        "\"up to one\" allows zero targets"
    );

    let card_id = runner.state().objects[&murder].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: murder,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("Murder is cast");

    let mut chose = false;
    for _ in 0..32 {
        match runner.state().waiting_for.clone() {
            WaitingFor::TargetSelection { .. } => {
                runner
                    .act(GameAction::ChooseTarget {
                        target: Some(TargetRef::Object(angel)),
                    })
                    .expect("Murder targets the Angel");
            }
            WaitingFor::ManaPayment { .. } => {
                runner
                    .act(GameAction::PassPriority)
                    .expect("pay Murder from the pool");
            }
            WaitingFor::TriggerTargetSelection {
                player,
                trigger_controller,
                target_slots,
                ..
            } => {
                assert_eq!(player, P0, "the prompt belongs to the trigger");
                assert_eq!(trigger_controller, Some(P0));
                let slot = target_slots.first().expect("one target slot");
                assert!(slot.optional, "up to one: the slot is optional");
                // The B1 seam: the event-relative chooser is resolved while the
                // trigger is still announcing. A guard firing before the
                // announcement would resolve no player, leaving the slot to
                // the trigger's controller (`None`).
                assert_eq!(
                    slot.chooser,
                    Some(P1),
                    "the slot's announcer is the dead Angel's controller"
                );
                runner
                    .act(GameAction::ChooseTarget {
                        target: Some(TargetRef::Object(host)),
                    })
                    .expect("P1 chooses the host enchantment");
                chose = true;
            }
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => break,
            WaitingFor::Priority { .. } => {
                runner.act(GameAction::PassPriority).expect("pass priority");
            }
            other => panic!("unexpected prompt: {other:?}"),
        }
    }

    assert!(chose, "the trigger reached target selection");
    assert_eq!(runner.state().objects[&angel].zone, Zone::Graveyard);
    assert_eq!(
        runner.state().objects[&host].zone,
        Zone::Graveyard,
        "the chosen permanent is destroyed"
    );
    assert!(runner.state().stack.is_empty());
    assert!(matches!(
        runner.state().waiting_for,
        WaitingFor::Priority { .. }
    ));
}
