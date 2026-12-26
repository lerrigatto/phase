//! Wurmquake — "another one of those tokens" for each poisoned opponent.
//!
//! Oracle text (verbatim): "Corrupted — Create an X/X green Phyrexian Wurm
//! creature token with trample and toxic 1, where X is the amount of mana spent
//! to cast this spell. Then for each opponent with three or more poison
//! counters, you create another one of those tokens.\nFlashback {8}{G}{G} (You
//! may cast this card from your graveyard for its flashback cost. Then exile
//! it.)"
//!
//! CR 111.1 + CR 608.2c: the second instruction creates more tokens with the
//! first token's characteristics, one per opponent with three or more poison
//! counters (CR 122.1f), counted as the instruction is performed (CR 608.2h).
//! Ruling: the remaining tokens enter at the same time. Ruling: with flashback
//! the mana spent is ten, so every Wurm is 10/10 (CR 702.34a).

use engine::game::object_reads::Reader;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::types::actions::GameAction;
use engine::types::game_state::{CastPaymentMode, CastingVariant, GameState, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::keywords::Keyword;
use engine::types::mana::{ManaCost, ManaCostShard, ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

const P2: PlayerId = PlayerId(2);

const WURMQUAKE: &str = "Corrupted — Create an X/X green Phyrexian Wurm creature token with trample and toxic 1, where X is the amount of mana spent to cast this spell. Then for each opponent with three or more poison counters, you create another one of those tokens.\nFlashback {8}{G}{G} (You may cast this card from your graveyard for its flashback cost. Then exile it.)";

fn add_mana(runner: &mut GameRunner, mana: ManaType, count: usize) {
    for _ in 0..count {
        runner
            .state_mut()
            .add_mana_to_pool(P0, ManaUnit::new(mana, ObjectId(0), false, vec![]));
    }
}

/// Three players; Wurmquake in P0's hand (or graveyard), opponents poisoned as given.
fn board(zone: Zone, p1_poison: u32, p2_poison: u32) -> (GameRunner, ObjectId) {
    board_with(
        GameScenario::new_n_player(3, 42),
        zone,
        p1_poison,
        p2_poison,
    )
}

/// `board` on a scenario that may already hold other permanents.
fn board_with(
    mut scenario: GameScenario,
    zone: Zone,
    p1_poison: u32,
    p2_poison: u32,
) -> (GameRunner, ObjectId) {
    scenario.at_phase(Phase::PreCombatMain);
    let mut builder = if zone == Zone::Graveyard {
        scenario.add_spell_to_graveyard(P0, "Wurmquake", false)
    } else {
        scenario.add_spell_to_hand(P0, "Wurmquake", false)
    };
    builder
        .from_oracle_text_with_keywords(&["Flashback"], WURMQUAKE)
        .with_mana_cost(ManaCost::Cost {
            shards: vec![ManaCostShard::Green, ManaCostShard::Green],
            generic: 4,
        });
    let spell = builder.id();
    let mut runner = scenario.build();
    runner.state_mut().players[P1.0 as usize].poison_counters = p1_poison;
    runner.state_mut().players[P2.0 as usize].poison_counters = p2_poison;
    (runner, spell)
}

fn cast_from_hand(runner: &mut GameRunner, spell: ObjectId) {
    add_mana(runner, ManaType::Green, 6);
    let card_id = runner.state().objects[&spell].card_id;
    runner
        .act(GameAction::CastSpell {
            object_id: spell,
            card_id,
            targets: vec![],
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("cast Wurmquake");
    assert_eq!(
        runner.state().objects[&spell].zone,
        Zone::Stack,
        "reach: Wurmquake is on the stack"
    );
}

fn resolve(runner: &mut GameRunner) {
    for _ in 0..16 {
        match runner.state().waiting_for.clone() {
            WaitingFor::Priority { .. } if runner.state().stack.is_empty() => return,
            WaitingFor::Priority { .. } => {
                runner.act(GameAction::PassPriority).expect("pass priority");
            }
            other => panic!("unexpected prompt while resolving: {other:?}"),
        }
    }
    panic!("the stack did not empty");
}

fn wurms(state: &GameState) -> Vec<ObjectId> {
    state
        .battlefield
        .iter()
        .copied()
        .filter(|id| {
            let obj = &state.objects[id];
            obj.is_token && obj.name == "Phyrexian Wurm"
        })
        .collect()
}

fn assert_wurms(state: &GameState, count: usize, size: i32) {
    let wurms = wurms(state);
    assert!(!wurms.is_empty(), "reach: the first Wurm exists");
    assert_eq!(wurms.len(), count, "Wurm count");
    for id in wurms {
        let obj = &state.objects[&id];
        assert_eq!(obj.controller, P0);
        assert_eq!(
            (obj.power(Reader::Outside), obj.toughness(Reader::Outside)),
            (Some(size), Some(size))
        );
        assert!(
            obj.keywords.contains(&Keyword::Trample),
            "{:?}",
            obj.keywords
        );
        assert!(
            obj.keywords.contains(&Keyword::Toxic(1)),
            "{:?}",
            obj.keywords
        );
    }
}

/// W1: both opponents at three poison counters → the first Wurm plus two more,
/// all 6/6 with trample and toxic 1.
#[test]
fn two_poisoned_opponents_make_three_wurms() {
    let (mut runner, spell) = board(Zone::Hand, 3, 3);
    cast_from_hand(&mut runner, spell);
    resolve(&mut runner);
    assert_wurms(runner.state(), 3, 6);
}

/// W2: below the threshold no opponent counts → only the first Wurm.
#[test]
fn unpoisoned_opponents_make_only_the_first_wurm() {
    let (mut runner, spell) = board(Zone::Hand, 2, 0);
    cast_from_hand(&mut runner, spell);
    resolve(&mut runner);
    assert_wurms(runner.state(), 1, 6);
}

/// W3: CR 608.2h — the count is read as the instruction is performed, so an
/// opponent reaching three poison counters after the cast is counted.
#[test]
fn poison_gained_before_resolution_is_counted() {
    let (mut runner, spell) = board(Zone::Hand, 0, 0);
    cast_from_hand(&mut runner, spell);
    runner.state_mut().players[P1.0 as usize].poison_counters = 3;
    resolve(&mut runner);
    assert_wurms(runner.state(), 2, 6);
}

/// W5 — ruling: the tokens created for the poisoned opponents enter at the same
/// time, as one creation event. CR 614.1a + CR 614.5: Peregrin Took's replacement
/// ("If one or more tokens would be created under your control, those tokens
/// plus an additional Food token are created instead.") applies once to each
/// creation event, so two poisoned opponents yield three Wurms but only two
/// Food: one with the first Wurm, one with the remaining batch. Creating the
/// remaining Wurms one at a time would yield three Food.
#[test]
fn remaining_wurms_are_one_creation_event() {
    let db = crate::support::shared_card_db().expect("integration card fixture must load");
    let mut scenario = GameScenario::new_n_player(3, 42);
    scenario.add_real_card(P0, "Peregrin Took", Zone::Battlefield, db);
    let (mut runner, spell) = board_with(scenario, Zone::Hand, 3, 3);
    cast_from_hand(&mut runner, spell);
    resolve(&mut runner);

    let state = runner.state();
    assert_wurms(state, 3, 6);
    let food = state
        .battlefield
        .iter()
        .filter(|id| {
            let obj = &state.objects[id];
            obj.is_token && obj.name == "Food" && obj.controller == P0
        })
        .count();
    assert_eq!(food, 2, "one Food per creation event");
}

/// W4: flashback spends ten mana, so every Wurm is 10/10; Wurmquake is exiled.
#[test]
fn flashback_makes_ten_ten_wurms() {
    let (mut runner, spell) = board(Zone::Graveyard, 3, 0);
    add_mana(&mut runner, ManaType::Colorless, 8);
    add_mana(&mut runner, ManaType::Green, 2);
    let outcome = runner
        .cast(spell)
        .casting_variant(CastingVariant::Flashback)
        .resolve();
    assert_wurms(outcome.state(), 2, 10);
    assert_eq!(outcome.state().objects[&spell].zone, Zone::Exile);
}
