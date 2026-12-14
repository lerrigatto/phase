//! Norn's Decree end to end through the real attack and combat pipeline.
//!
//! Oracle text: "Whenever one or more creatures an opponent controls deal
//! combat damage to you, that opponent gets a poison counter.\nWhenever a
//! player attacks, if one or more players being attacked are poisoned, the
//! attacking player draws a card."
//!
//! CR references (verified against docs/MagicCompRules.txt):
//!   - CR 122.1f: a player with one or more poison counters is "poisoned".
//!   - CR 508.1b + CR 508.6: a player is being attacked when a creature is
//!     declared attacking that player; attacking a planeswalker does not attack
//!     its controller.
//!   - CR 508.3d: "Whenever [a player] attacks" triggers once per declaration;
//!     "the attacking player" is the player who declared the attackers.
//!   - CR 603.4: the intervening "if" is checked when the trigger event occurs
//!     and again as the ability resolves.
//!   - CR 120.1 + CR 510.2 + CR 603.2c: simultaneous combat damage to a player
//!     is one batched event; "that opponent" is the controller of the creatures
//!     that dealt it.

use engine::game::combat::AttackTarget;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::types::actions::GameAction;
use engine::types::game_state::WaitingFor;
use engine::types::identifiers::ObjectId;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;

const P2: PlayerId = PlayerId(2);

const NORNS_DECREE_ORACLE: &str = "Whenever one or more creatures an opponent controls deal \
combat damage to you, that opponent gets a poison counter.\nWhenever a player attacks, if one or \
more players being attacked are poisoned, the attacking player draws a card.";

const JACE_BELEREN_ORACLE: &str = "[+2]: Each player draws a card.\n[\u{2212}1]: Target player \
draws a card.\n[\u{2212}10]: Target player mills twenty cards.";

/// A `player_count`-player game at P0's precombat main with Norn's Decree on
/// `decree_controller`'s battlefield, a library for every player, and
/// `attacker_count` textless Bears for P1.
fn build(
    player_count: u8,
    decree_controller: PlayerId,
    attacker_count: usize,
) -> (GameScenario, Vec<ObjectId>) {
    let mut scenario = GameScenario::new_n_player(player_count, 42);
    scenario.at_phase(Phase::PreCombatMain);
    for seat in 0..player_count {
        scenario.with_library_top(PlayerId(seat), &["Library card A", "Library card B"]);
    }
    scenario.add_enchantment_from_oracle(decree_controller, "Norn's Decree", NORNS_DECREE_ORACLE);
    let attackers = (0..attacker_count)
        .map(|_| scenario.add_creature(P1, "Bear", 2, 2).id())
        .collect();
    (scenario, attackers)
}

fn set_poison(runner: &mut GameRunner, player: PlayerId, counters: u32) {
    runner
        .state_mut()
        .players
        .iter_mut()
        .find(|seat| seat.id == player)
        .expect("seat")
        .poison_counters = counters;
}

fn poison(runner: &GameRunner, player: PlayerId) -> u32 {
    runner
        .state()
        .players
        .iter()
        .find(|seat| seat.id == player)
        .expect("seat")
        .poison_counters
}

fn hand_sizes(runner: &GameRunner) -> Vec<usize> {
    runner
        .state()
        .players
        .iter()
        .map(|seat| seat.hand.len())
        .collect()
}

/// Hand the turn to P1 and pass priority until it declares attackers.
fn reach_p1_attack_declaration(runner: &mut GameRunner) {
    runner.state_mut().active_player = P1;
    runner.state_mut().priority_player = P1;
    runner.state_mut().waiting_for = WaitingFor::Priority { player: P1 };
    for _ in 0..16 {
        if let WaitingFor::DeclareAttackers { player, .. } = &runner.state().waiting_for {
            assert_eq!(*player, P1, "P1 declares attackers");
            return;
        }
        runner
            .act(GameAction::PassPriority)
            .expect("pass priority to declare attackers");
    }
    panic!(
        "did not reach attacker declaration: {:?}",
        runner.state().waiting_for
    );
}

fn declare(runner: &mut GameRunner, attacks: &[(ObjectId, AttackTarget)]) {
    reach_p1_attack_declaration(runner);
    runner
        .declare_attackers(attacks)
        .expect("P1's attack declaration should succeed");
}

/// Resolve every trigger the declaration put on the stack, then assert the
/// game is back at a priority window with nothing pending.
fn settle(runner: &mut GameRunner) {
    runner.advance_until_stack_empty();
    assert!(runner.state().stack.is_empty(), "the stack drains");
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::Priority { .. }),
        "no stuck prompt: {:?}",
        runner.state().waiting_for
    );
}

/// Drive the rest of combat with no blocks until the combat damage triggers
/// have resolved.
fn resolve_combat(runner: &mut GameRunner) {
    for _ in 0..60 {
        if runner.state().phase == Phase::PostCombatMain && runner.state().stack.is_empty() {
            break;
        }
        match runner.state().waiting_for.clone() {
            WaitingFor::DeclareBlockers { .. } => {
                runner
                    .act(GameAction::DeclareBlockers {
                        assignments: vec![],
                    })
                    .expect("no blocks");
            }
            WaitingFor::OrderTriggers { triggers, .. } => {
                runner
                    .act(GameAction::OrderTriggers {
                        order: (0..triggers.len()).collect(),
                    })
                    .expect("order triggers");
            }
            _ => {
                if runner.act(GameAction::PassPriority).is_err() {
                    break;
                }
            }
        }
    }
    runner.advance_until_stack_empty();
}

/// R1: P1 attacks a poisoned P0 in a three-player game; Norn's Decree belongs
/// to P2. The attacking player (P1) draws exactly one card; nobody else does.
#[test]
fn norns_decree_attacking_a_poisoned_player_draws_the_attacker_a_card() {
    let (scenario, attackers) = build(3, P2, 1);
    let mut runner = scenario.build();
    set_poison(&mut runner, P0, 1);
    let before = hand_sizes(&runner);

    declare(&mut runner, &[(attackers[0], AttackTarget::Player(P0))]);
    settle(&mut runner);

    let after = hand_sizes(&runner);
    assert_eq!(after[1], before[1] + 1, "the attacking player draws a card");
    assert_eq!(after[0], before[0], "the attacked player does not draw");
    assert_eq!(after[2], before[2], "the Decree's controller does not draw");
}

/// R2: two attackers in one declaration is still one attack by one player
/// (CR 508.3d): P1 draws exactly one card, and the batch names P1 as the
/// attacking player.
#[test]
fn norns_decree_two_attackers_draw_the_attacking_player_exactly_one_card() {
    let (scenario, attackers) = build(3, P2, 2);
    let mut runner = scenario.build();
    set_poison(&mut runner, P0, 2);
    let before = hand_sizes(&runner);

    declare(
        &mut runner,
        &[
            (attackers[0], AttackTarget::Player(P0)),
            (attackers[1], AttackTarget::Player(P0)),
        ],
    );
    settle(&mut runner);

    let after = hand_sizes(&runner);
    assert_eq!(after[1], before[1] + 1, "the attacking player draws once");
    assert_eq!(after[0], before[0], "the attacked player does not draw");
    assert_eq!(after[2], before[2], "the Decree's controller does not draw");
}

/// R3: the poisoned player must be one of the players being attacked. P2 is
/// poisoned but not attacked: no draw. Paired: P1 attacks the poisoned P2
/// while P0 is unpoisoned: P1 draws.
#[test]
fn norns_decree_requires_the_poisoned_player_to_be_attacked() {
    let (scenario, attackers) = build(3, P2, 1);
    let mut runner = scenario.build();
    set_poison(&mut runner, P2, 3);
    let before = hand_sizes(&runner);
    declare(&mut runner, &[(attackers[0], AttackTarget::Player(P0))]);
    settle(&mut runner);
    assert_eq!(
        hand_sizes(&runner),
        before,
        "an unpoisoned attacked player draws the attacker nothing"
    );

    let (scenario, attackers) = build(3, P2, 1);
    let mut runner = scenario.build();
    set_poison(&mut runner, P2, 3);
    let before = hand_sizes(&runner);
    declare(&mut runner, &[(attackers[0], AttackTarget::Player(P2))]);
    settle(&mut runner);
    let after = hand_sizes(&runner);
    assert_eq!(
        after[1],
        before[1] + 1,
        "attacking the poisoned player draws the attacker a card"
    );
    assert_eq!(after[0], before[0]);
    assert_eq!(after[2], before[2]);
}

/// R4: attacking only a planeswalker does not attack its controller
/// (CR 508.6). P0 is poisoned and controls Jace Beleren; P1 attacks only the
/// planeswalker: no player is being attacked, so nobody draws.
#[test]
fn norns_decree_planeswalker_only_attack_does_not_count_its_controller() {
    let (mut scenario, attackers) = build(3, P2, 1);
    let jace = scenario
        .add_planeswalker_from_oracle(P0, "Jace Beleren", "Jace", 3, JACE_BELEREN_ORACLE)
        .id();
    let mut runner = scenario.build();
    set_poison(&mut runner, P0, 1);
    let before = hand_sizes(&runner);

    declare(
        &mut runner,
        &[(attackers[0], AttackTarget::Planeswalker(jace))],
    );
    settle(&mut runner);

    assert_eq!(
        hand_sizes(&runner),
        before,
        "a planeswalker-only attack attacks no poisoned player"
    );
}

/// R5: the intervening-if is rechecked on resolution (CR 603.4). The trigger
/// goes on the stack while P0 is poisoned; P0 loses every poison counter
/// before it resolves, so P1 draws nothing.
#[test]
fn norns_decree_rechecks_the_poisoned_condition_on_resolution() {
    let (scenario, attackers) = build(3, P2, 1);
    let mut runner = scenario.build();
    set_poison(&mut runner, P0, 1);
    let before = hand_sizes(&runner);

    declare(&mut runner, &[(attackers[0], AttackTarget::Player(P0))]);
    assert_eq!(
        runner.stack_names(),
        vec!["Norn's Decree".to_string()],
        "reach guard: the attack trigger fired while P0 was poisoned"
    );
    set_poison(&mut runner, P0, 0);
    settle(&mut runner);

    assert_eq!(
        hand_sizes(&runner),
        before,
        "the condition is false on resolution, so the ability does nothing"
    );
}

/// R6: the two-player game: P1 attacks the poisoned P0, who controls the
/// Decree, and P1 draws.
#[test]
fn norns_decree_two_player_attack_on_poisoned_opponent_draws() {
    let (scenario, attackers) = build(2, P0, 1);
    let mut runner = scenario.build();
    set_poison(&mut runner, P0, 1);
    let before = hand_sizes(&runner);

    declare(&mut runner, &[(attackers[0], AttackTarget::Player(P0))]);
    settle(&mut runner);

    let after = hand_sizes(&runner);
    assert_eq!(after[1], before[1] + 1, "the attacking player draws");
    assert_eq!(after[0], before[0]);
}

/// R7: the first trigger. Two of P1's creatures deal combat damage to P0, the
/// Decree's controller, in one combat damage step: one batched event, so P1
/// ("that opponent") gets exactly one poison counter and nobody else gets any.
#[test]
fn norns_decree_combat_damage_poisons_the_attacking_opponent_once() {
    let (scenario, attackers) = build(3, P0, 2);
    let mut runner = scenario.build();
    let p0_life = runner.life(P0);

    declare(
        &mut runner,
        &[
            (attackers[0], AttackTarget::Player(P0)),
            (attackers[1], AttackTarget::Player(P0)),
        ],
    );
    resolve_combat(&mut runner);

    assert_eq!(
        runner.life(P0),
        p0_life - 4,
        "reach guard: both attackers dealt combat damage to P0"
    );
    assert_eq!(poison(&runner, P1), 1, "the damage sources' controller");
    assert_eq!(poison(&runner, P0), 0, "never the damaged player");
    assert_eq!(poison(&runner, P2), 0, "never an uninvolved player");
}
