//! CR 510.2 + CR 603.2c + CR 120.1: "Whenever one or more creatures you control
//! deal combat damage to one or more players" triggers once per combat damage
//! step in which at least one creature its controller controls deals combat
//! damage to at least one player — however many players were hit — and never on
//! combat damage dealt only to creatures or planeswalkers.
//!
//! Both printed members of the class are loaded from the card database with
//! `add_real_card`, so the parsed trigger under test is the production parse.
//! Verbatim Oracle text (Scryfall):
//!
//!   Contaminant Grafter: "Trample, toxic 1 / Whenever one or more creatures
//!     you control deal combat damage to one or more players, proliferate. /
//!     Corrupted — At the beginning of your end step, if an opponent has three
//!     or more poison counters, draw a card, then you may put a land card from
//!     your hand onto the battlefield."
//!   The Destined Thief: "The Destined Thief can't be blocked. / {U}, {T}:
//!     Another target creature you control can't be blocked this turn. /
//!     Whenever one or more creatures you control deal combat damage to one or
//!     more players, draw a card, then discard a card. If you have a full
//!     party, instead draw three cards."
//!
//! Every other creature and the planeswalker are textless bodies.
//!
//! Trample audit (CR 702.19b): Contaminant Grafter is a 5/5 trampler, so a
//! blocked Grafter could still assign excess damage to a player and correctly
//! fire. No test blocks Grafter or sends it at a planeswalker; every negative
//! leg's attacker is a vanilla creature without trample.

use engine::database::card_db::CardDatabase;
use engine::game::combat::AttackTarget;
use engine::game::object_reads::Reader;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::game::triggers::drain_order_triggers_with_identity;
use engine::types::ability::TargetRef;
use engine::types::actions::GameAction;
use engine::types::counter::CounterType;
use engine::types::game_state::WaitingFor;
use engine::types::identifiers::ObjectId;
use engine::types::keywords::Keyword;
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

const P2: PlayerId = PlayerId(2);
const CONTAMINANT_GRAFTER: &str = "Contaminant Grafter";
const THE_DESTINED_THIEF: &str = "The Destined Thief";

fn db() -> &'static CardDatabase {
    shared_card_db().expect("the committed integration card fixture must be present")
}

/// A game at P0's precombat main phase with `players` seats and a stocked P0
/// library (The Destined Thief draws).
fn board(players: u8) -> GameScenario {
    let mut scenario = GameScenario::new_n_player(players, 12_140);
    scenario.at_phase(Phase::PreCombatMain);
    let names: Vec<String> = (0..10).map(|i| format!("P0 Library Card {i}")).collect();
    scenario.with_library_top(P0, &names.iter().map(String::as_str).collect::<Vec<_>>());
    scenario
}

fn firings(runner: &GameRunner, source: ObjectId) -> usize {
    runner
        .state()
        .stack
        .iter()
        .filter(|entry| entry.source_id == source)
        .count()
}

fn poison(runner: &GameRunner, player: PlayerId) -> u32 {
    runner.state().players[player.0 as usize].poison_counters
}

fn counters(runner: &GameRunner, id: ObjectId, kind: CounterType) -> u32 {
    runner.state().objects[&id]
        .counters(Reader::Outside)
        .get(&kind)
        .copied()
        .unwrap_or(0)
}

/// Pass priority, declaring no attackers or blockers, until `stop`.
fn drive_until(runner: &mut GameRunner, stop: impl Fn(&GameRunner) -> bool) {
    for _ in 0..400 {
        if stop(runner) {
            return;
        }
        match runner.state().waiting_for.clone() {
            WaitingFor::OrderTriggers { .. } => {
                drain_order_triggers_with_identity(runner.state_mut());
            }
            WaitingFor::DeclareAttackers { .. } => {
                runner.declare_attackers(&[]).expect("no attackers");
            }
            WaitingFor::DeclareBlockers { .. } => {
                runner
                    .act(GameAction::DeclareBlockers {
                        assignments: vec![],
                    })
                    .expect("no blockers");
            }
            WaitingFor::Priority { .. } => {
                runner.act(GameAction::PassPriority).expect("pass priority");
            }
            other => panic!("unexpected decision: {other:?}"),
        }
    }
    panic!(
        "never reached the stop condition: phase={:?} waiting_for={:?}",
        runner.state().phase,
        runner.state().waiting_for
    );
}

/// Declare `attacks` at the first attack declaration.
fn declare(runner: &mut GameRunner, attacks: &[(ObjectId, AttackTarget)]) {
    drive_until(runner, |r| {
        matches!(r.state().waiting_for, WaitingFor::DeclareAttackers { .. })
    });
    runner
        .declare_attackers(attacks)
        .expect("declare attackers");
}

/// Continue combat — answering each block declaration with the `blocks`
/// (blocker, attacker) pairs whose blocker that player controls — until
/// `source` has a firing on the stack (returns its count) or combat is over
/// (returns 0).
fn collect(runner: &mut GameRunner, blocks: &[(ObjectId, ObjectId)], source: ObjectId) -> usize {
    for _ in 0..64 {
        let fired = firings(runner, source);
        if fired > 0 {
            return fired;
        }
        match runner.state().waiting_for.clone() {
            WaitingFor::OrderTriggers { .. } => {
                drain_order_triggers_with_identity(runner.state_mut());
            }
            WaitingFor::DeclareBlockers { player, .. } => {
                let assignments = blocks
                    .iter()
                    .copied()
                    .filter(|(blocker, _)| runner.state().objects[blocker].controller == player)
                    .collect();
                runner
                    .act(GameAction::DeclareBlockers { assignments })
                    .expect("declare blockers");
            }
            WaitingFor::Priority { .. }
                if matches!(
                    runner.state().phase,
                    Phase::EndCombat | Phase::PostCombatMain
                ) =>
            {
                return 0;
            }
            WaitingFor::Priority { .. } => {
                runner.act(GameAction::PassPriority).expect("pass priority");
            }
            other => panic!("unexpected decision: {other:?}"),
        }
    }
    panic!("combat never finished");
}

/// Resolve the stack, proliferating onto `proliferate_pick` and discarding the
/// first offered card at each discard prompt.
fn settle(runner: &mut GameRunner, proliferate_pick: &[ObjectId]) {
    for _ in 0..64 {
        match runner.state().waiting_for.clone() {
            WaitingFor::OrderTriggers { .. } => {
                drain_order_triggers_with_identity(runner.state_mut());
            }
            WaitingFor::ProliferateChoice { .. } => {
                runner
                    .act(GameAction::SelectTargets {
                        targets: proliferate_pick
                            .iter()
                            .map(|id| TargetRef::Object(*id))
                            .collect(),
                    })
                    .expect("proliferate choice");
            }
            WaitingFor::DiscardChoice { cards, count, .. } => {
                runner
                    .act(GameAction::SelectCards {
                        cards: cards.into_iter().take(count).collect(),
                    })
                    .expect("discard");
            }
            WaitingFor::Priority { .. } if !runner.state().stack.is_empty() => {
                runner.act(GameAction::PassPriority).expect("pass priority");
            }
            _ => break,
        }
    }
    assert!(runner.state().stack.is_empty(), "the stack must settle");
    assert!(
        matches!(runner.state().waiting_for, WaitingFor::Priority { .. }),
        "settled at {:?}",
        runner.state().waiting_for
    );
}

/// V1. CR 510.2 + CR 603.2c: combat damage to two opponents in one step is one
/// trigger event, so Contaminant Grafter fires once and proliferates once.
/// Control: both attackers at the same opponent also fire once.
#[test]
fn grafter_fires_once_when_two_players_are_hit_in_one_step() {
    for (vanilla_defender, label) in [(P2, "two players hit"), (P1, "one player hit twice")] {
        let mut scenario = board(3);
        let grafter = scenario.add_real_card(P0, CONTAMINANT_GRAFTER, Zone::Battlefield, db());
        let vanilla = scenario.add_creature(P0, "Vanilla Attacker", 2, 2).id();
        let holder = scenario.add_creature(P0, "Counter Holder", 1, 1).id();
        scenario.with_counter(holder, CounterType::Plus1Plus1, 1);
        let mut runner = scenario.build();
        let (p1_life, p2_life) = (runner.life(P1), runner.life(P2));

        declare(
            &mut runner,
            &[
                (grafter, AttackTarget::Player(P1)),
                (vanilla, AttackTarget::Player(vanilla_defender)),
            ],
        );
        assert_eq!(collect(&mut runner, &[], grafter), 1, "{label}");

        // CR 702.164c + ruling: toxic doesn't change the damage dealt; the
        // reach guard proves Grafter's combat damage reached P1.
        assert_eq!(poison(&runner, P1), 1, "{label}");
        if vanilla_defender == P2 {
            assert_eq!(runner.life(P1), p1_life - 5, "{label}");
            assert_eq!(runner.life(P2), p2_life - 2, "{label}");
        } else {
            assert_eq!(runner.life(P1), p1_life - 7, "{label}");
        }

        // CR 701.34a: one proliferate adds exactly one counter of each kind.
        settle(&mut runner, &[holder]);
        assert_eq!(
            counters(&runner, holder, CounterType::Plus1Plus1),
            2,
            "{label}"
        );
        assert_eq!(firings(&runner, grafter), 0, "{label}");
    }
}

// V2. CR 120.1: combat damage dealt only to a creature or a planeswalker is not
// damage to a player, so Contaminant Grafter does not fire. Grafter stays home
// in the negative legs: under CR 702.19b a blocked 5/5 trampler would assign
// its excess damage to the player and correctly fire. Each leg is its own test
// so each witnesses its own regression; leg (c) is the paired positive.

/// V2(a). The vanilla attacker is blocked by a textless 2/2 that dies: its
/// only combat damage is dealt to a creature.
#[test]
fn grafter_ignores_combat_damage_dealt_only_to_a_blocker() {
    let mut scenario = board(2);
    let grafter = scenario.add_real_card(P0, CONTAMINANT_GRAFTER, Zone::Battlefield, db());
    let vanilla = scenario.add_creature(P0, "Vanilla Attacker", 2, 2).id();
    let blocker = scenario.add_creature(P1, "Textless Blocker", 2, 2).id();
    let mut runner = scenario.build();
    let p1_life = runner.life(P1);

    declare(&mut runner, &[(vanilla, AttackTarget::Player(P1))]);
    assert_eq!(collect(&mut runner, &[(blocker, vanilla)], grafter), 0);
    assert_eq!(runner.state().objects[&blocker].zone, Zone::Graveyard);
    assert_eq!(runner.life(P1), p1_life);
    assert_eq!(poison(&runner, P1), 0);
    assert!(runner.state().stack.is_empty());
}

/// V2(b). The vanilla attacker hits P1's textless planeswalker, unblocked. It
/// has no trample, so none of its damage can be assigned to the defending
/// player (CR 702.19f), and CR 306.8 turns the damage into loyalty loss.
#[test]
fn grafter_ignores_combat_damage_dealt_only_to_a_planeswalker() {
    let mut scenario = board(2);
    let grafter = scenario.add_real_card(P0, CONTAMINANT_GRAFTER, Zone::Battlefield, db());
    let vanilla = scenario.add_creature(P0, "Vanilla Attacker", 2, 2).id();
    let walker = scenario
        .add_planeswalker_from_oracle(P1, "Textless Walker", "Jace", 3, "")
        .id();
    let mut runner = scenario.build();
    let p1_life = runner.life(P1);

    declare(
        &mut runner,
        &[(vanilla, AttackTarget::Planeswalker(walker))],
    );
    assert_eq!(collect(&mut runner, &[], grafter), 0);
    assert_eq!(counters(&runner, walker, CounterType::Loyalty), 1);
    assert_eq!(runner.life(P1), p1_life);
    assert_eq!(poison(&runner, P1), 0);
    assert!(runner.state().stack.is_empty());
}

/// V2(c). Paired positive: Grafter hits P1 unblocked and fires once.
#[test]
fn grafter_fires_when_it_hits_a_player_unblocked() {
    let mut scenario = board(2);
    let grafter = scenario.add_real_card(P0, CONTAMINANT_GRAFTER, Zone::Battlefield, db());
    let mut runner = scenario.build();
    let p1_life = runner.life(P1);

    declare(&mut runner, &[(grafter, AttackTarget::Player(P1))]);
    assert_eq!(collect(&mut runner, &[], grafter), 1);
    assert_eq!(runner.life(P1), p1_life - 5);
    assert_eq!(poison(&runner, P1), 1);
}

/// V3. "Creatures you control" deal combat damage on the opponent's turn only
/// as blockers, and damage to an attacking creature is not damage to a player
/// (CR 120.1): Grafter, at home and not in combat, does not fire. Leg (b): the
/// opponent's unblocked creature hits Grafter's controller — a player, but not
/// dealt damage by a creature Grafter's controller controls — and Grafter does
/// not fire either. Trample has no effect for a blocker (CR 702.19a).
#[test]
fn grafter_ignores_its_controllers_blocks_and_the_opponents_hits() {
    for blocked in [true, false] {
        let mut scenario = board(2);
        let grafter = scenario.add_real_card(P0, CONTAMINANT_GRAFTER, Zone::Battlefield, db());
        let defender = scenario.add_creature(P0, "Vanilla Defender", 3, 3).id();
        let attacker = scenario.add_creature(P1, "Opposing Attacker", 2, 2).id();
        let mut runner = scenario.build();
        {
            let state = runner.state_mut();
            state.active_player = P1;
            state.priority_player = P1;
            state.waiting_for = WaitingFor::Priority { player: P1 };
        }
        let p0_life = runner.life(P0);

        declare(&mut runner, &[(attacker, AttackTarget::Player(P0))]);
        let blocks: &[(ObjectId, ObjectId)] = if blocked {
            &[(defender, attacker)]
        } else {
            &[]
        };
        assert_eq!(
            collect(&mut runner, blocks, grafter),
            0,
            "blocked={blocked}"
        );
        if blocked {
            assert_eq!(runner.state().objects[&attacker].zone, Zone::Graveyard);
            assert_eq!(runner.life(P0), p0_life);
        } else {
            assert_eq!(runner.life(P0), p0_life - 2);
        }
        assert!(runner.state().stack.is_empty());
    }
}

/// V4. CR 510.4: with a first or double striker in combat there are two combat
/// damage steps, each its own trigger event — one Grafter firing per step.
#[test]
fn grafter_fires_once_in_each_combat_damage_step() {
    let mut scenario = board(3);
    let grafter = scenario.add_real_card(P0, CONTAMINANT_GRAFTER, Zone::Battlefield, db());
    let striker = scenario
        .add_creature(P0, "Vanilla Double Striker", 2, 2)
        .with_keyword(Keyword::DoubleStrike)
        .id();
    let holder = scenario.add_creature(P0, "Counter Holder", 1, 1).id();
    scenario.with_counter(holder, CounterType::Plus1Plus1, 1);
    let mut runner = scenario.build();
    let (p1_life, p2_life) = (runner.life(P1), runner.life(P2));

    declare(
        &mut runner,
        &[
            (striker, AttackTarget::Player(P1)),
            (grafter, AttackTarget::Player(P2)),
        ],
    );
    assert_eq!(collect(&mut runner, &[], grafter), 1, "first-strike step");
    assert_eq!(runner.life(P1), p1_life - 2);
    assert_eq!(runner.life(P2), p2_life);
    settle(&mut runner, &[holder]);
    assert_eq!(counters(&runner, holder, CounterType::Plus1Plus1), 2);

    assert_eq!(collect(&mut runner, &[], grafter), 1, "regular step");
    assert_eq!(runner.life(P1), p1_life - 4);
    assert_eq!(runner.life(P2), p2_life - 5);
    settle(&mut runner, &[holder]);
    assert_eq!(counters(&runner, holder, CounterType::Plus1Plus1), 3);
}

/// V5. The class's second member, The Destined Thief: one loot for a step that
/// hits two players, and no firing for a step whose only combat damage is dealt
/// to a blocker. Its own type line is one party member, below a full party, so
/// the "instead draw three" branch is out of reach.
#[test]
fn destined_thief_loots_once_per_step_and_ignores_blocked_damage() {
    {
        let mut scenario = board(3);
        let thief = scenario.add_real_card(P0, THE_DESTINED_THIEF, Zone::Battlefield, db());
        let vanilla = scenario.add_creature(P0, "Vanilla Attacker", 2, 2).id();
        let mut runner = scenario.build();
        let library = runner.state().players[0].library.len();
        let graveyard = runner.state().players[0].graveyard.len();

        declare(
            &mut runner,
            &[
                (thief, AttackTarget::Player(P1)),
                (vanilla, AttackTarget::Player(P2)),
            ],
        );
        assert_eq!(collect(&mut runner, &[], thief), 1);
        settle(&mut runner, &[]);
        assert_eq!(runner.state().players[0].library.len(), library - 1);
        assert_eq!(runner.state().players[0].graveyard.len(), graveyard + 1);
    }
    {
        let mut scenario = board(2);
        let thief = scenario.add_real_card(P0, THE_DESTINED_THIEF, Zone::Battlefield, db());
        let vanilla = scenario.add_creature(P0, "Vanilla Attacker", 2, 2).id();
        let blocker = scenario.add_creature(P1, "Textless Blocker", 2, 2).id();
        let mut runner = scenario.build();

        declare(&mut runner, &[(vanilla, AttackTarget::Player(P1))]);
        assert_eq!(collect(&mut runner, &[(blocker, vanilla)], thief), 0);
        assert_eq!(runner.state().objects[&blocker].zone, Zone::Graveyard);
        assert!(runner.state().stack.is_empty());
    }
}
