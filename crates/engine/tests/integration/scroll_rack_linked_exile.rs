//! Scroll Rack — "the exiled cards" after Scroll Rack was blinked in response.
//!
//! Oracle:
//!   "{1}, {T}: Exile any number of cards from your hand face down. Put that
//!    many cards from the top of your library into your hand. Then look at the
//!    exiled cards and put them on top of your library in any order."
//!
//! CR 113.7a: the activated ability exists independently of Scroll Rack, so it
//! still resolves after Ghostly Flicker returned Rack as a new object (CR 400.7).
//! CR 607.2a: "that many" and "the exiled cards" are the cards this ability's
//! own instruction exiled, which it finds in the same resolution.

use engine::game::scenario::{GameScenario, P0};
use engine::game::visibility::filter_state_for_viewer;
use engine::types::ability::EffectKind;
use engine::types::actions::GameAction;
use engine::types::events::GameEvent;
use engine::types::game_state::CastPaymentMode;
use engine::types::game_state::WaitingFor;
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaCost, ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

const SCROLL_RACK: &str = "{1}, {T}: Exile any number of cards from your hand face down. Put that \
     many cards from the top of your library into your hand. Then look at the exiled cards and \
     put them on top of your library in any order.";

const GHOSTLY_FLICKER: &str = "Exile two target artifacts, creatures, and/or lands you control, \
     then return those cards to the battlefield under your control.";

/// CR 113.7a + CR 607.2a: Rack's ability resolves after Ghostly Flicker
/// returned Rack. It exiles both hand cards, puts the top two library cards into
/// hand, lets its controller look at the two exiled cards, and puts them back on
/// top of the library in the order the owner chooses (CR 401.4).
#[test]
fn blinked_scroll_rack_still_returns_the_cards_it_exiled() {
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let rack = scenario
        .add_artifact_from_oracle(P0, "Scroll Rack", SCROLL_RACK)
        .id();
    let land = scenario.add_land_from_oracle(P0, "Blank Land", "").id();
    let flicker = scenario
        .add_spell_to_hand_from_oracle(P0, "Ghostly Flicker", true, GHOSTLY_FLICKER)
        .with_mana_cost(ManaCost::zero())
        .id();
    let hand_cards = [
        scenario.add_spell_to_hand(P0, "Hand One", true).id(),
        scenario.add_spell_to_hand(P0, "Hand Two", true).id(),
    ];
    // Added bottom first: the last two end up on top of the library.
    let library: Vec<ObjectId> = (0..4)
        .map(|i| {
            scenario
                .add_spell_to_library_top(P0, &format!("Library {i}"), true)
                .id()
        })
        .collect();
    scenario.with_mana_pool(
        P0,
        vec![ManaUnit::new(
            ManaType::Colorless,
            ObjectId(0),
            false,
            vec![],
        )],
    );
    let mut runner = scenario.build();
    let incarnation_before = runner.state().objects[&rack].incarnation;

    runner
        .act(GameAction::ActivateAbility {
            source_id: rack,
            ability_index: 0,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("activate Scroll Rack");
    if matches!(runner.state().waiting_for, WaitingFor::ManaPayment { .. }) {
        runner
            .act(GameAction::PassPriority)
            .expect("pay {1} from the pool");
    }
    assert_eq!(runner.state().stack.len(), 1, "Rack's ability waits");

    let committed = runner.cast(flicker).target_objects(&[rack, land]).commit();
    let mut events: Vec<GameEvent> = committed.events().to_vec();
    drop(committed);

    // Pass priority until Flicker and then Rack's ability resolve; answer
    // Rack's hand-exile prompt and stop at its arrangement prompt.
    let mut exiled_from_hand = false;
    let mut arranging = false;
    for _ in 0..32 {
        let action = match &runner.state().waiting_for {
            WaitingFor::Priority { .. } if !runner.state().stack.is_empty() => {
                GameAction::PassPriority
            }
            WaitingFor::EffectZoneChoice {
                player: P0,
                zone: Zone::Hand,
                effect_kind: EffectKind::ChangeZone,
                ..
            } if !exiled_from_hand => {
                exiled_from_hand = true;
                GameAction::SelectCards {
                    cards: hand_cards.to_vec(),
                }
            }
            WaitingFor::EffectZoneChoice {
                player: P0,
                effect_kind: EffectKind::PutAtLibraryPosition,
                up_to: false,
                count: 2,
                min_count: 2,
                ..
            } if exiled_from_hand => {
                arranging = true;
                break;
            }
            other => panic!("unexpected prompt before Rack's arrangement: {other:?}"),
        };
        let result = runner
            .act(action.clone())
            .unwrap_or_else(|error| panic!("{action:?} was rejected: {error:?}"));
        events.extend(result.events);
    }
    assert!(arranging, "arrangement prompt never opened");

    // CR 406.3 + CR 701.20e: the controller looks at the cards it exiled, even
    // after Rack came back as a new object (CR 400.7).
    let p0_view = filter_state_for_viewer(runner.state(), P0);
    for (card, name) in hand_cards.iter().zip(["Hand One", "Hand Two"]) {
        assert_eq!(
            p0_view.objects[card].name, name,
            "the controller sees the exiled card {card:?} it is ordering"
        );
    }
    // CR 401.4: the owner orders them; the answer is top to bottom.
    let order = vec![hand_cards[1], hand_cards[0]];
    let result = runner
        .act(GameAction::SelectCards {
            cards: order.clone(),
        })
        .expect("the arrangement is accepted");
    events.extend(result.events);

    let state = runner.state();
    assert!(state.stack.is_empty(), "Rack's ability resolved");
    assert_eq!(state.waiting_for, WaitingFor::Priority { player: P0 });
    assert_ne!(
        state.objects[&rack].incarnation, incarnation_before,
        "reach-guard: Rack came back as a new object before its ability resolved"
    );
    for card in hand_cards {
        assert!(
            events.iter().any(|event| matches!(
                event,
                GameEvent::ZoneChanged { object_id, from: Some(Zone::Hand), to: Zone::Exile, .. }
                    if *object_id == card
            )),
            "reach-guard: the ability exiled {card:?} from hand"
        );
    }
    let top_two: Vec<ObjectId> = state.players[0].library.iter().take(2).copied().collect();
    assert_eq!(
        top_two, order,
        "the exiled cards are back on top of the library in the chosen order"
    );
    for card in &library[2..] {
        assert_eq!(
            state.objects[card].zone,
            Zone::Hand,
            "\"that many\" drew the top two library cards"
        );
    }
}
