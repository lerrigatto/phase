//! Scroll Rack — the face-down hand exile, the controller's look at it, and the
//! owner's arrangement of the exiled cards.
//!
//! Oracle:
//!   "{1}, {T}: Exile any number of cards from your hand face down. Put that
//!    many cards from the top of your library into your hand. Then look at the
//!    exiled cards and put them on top of your library in any order."
//!
//! Ruling (2004-10-04): "If there are not enough cards in the library, you do
//! not lose. This is not a draw effect. You just get as many cards as are there,
//! even if there are zero cards in the library."
//!
//! CR 406.3: the cards are exiled face down, so no player may look at them
//! except as an instruction allows; "look at the exiled cards" lets the
//! ability's controller look (CR 701.20e). CR 401.4: the owner puts them on top
//! of the library in any order. CR 400.2 + CR 402.3: an opponent never learns
//! which hand cards were exiled. Summoner's Egg ("Imprint — When this creature
//! enters, you may exile a card from your hand face down. …") shows that a
//! face-down hand exile without a look instruction stays hidden from its own
//! controller.

use engine::database::CardDatabase;
use engine::game::log::resolve_log_entries;
use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::game::visibility::{
    filter_events_for_viewer, filter_state_for_viewer, HIDDEN_CARD_NAME,
};
use engine::types::ability::{EffectKind, LibraryPosition};
use engine::types::actions::GameAction;
use engine::types::events::GameEvent;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::log::{GameLogEntry, LogSegment};
use engine::types::mana::{ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::player::PlayerId;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

/// Upper bound on the actions one helper submits before it reports a stall.
const STEP_BUDGET: usize = 32;

/// Events and log entries collected while driving the board.
#[derive(Default)]
struct Trace {
    events: Vec<GameEvent>,
    log: Vec<GameLogEntry>,
}

/// A board with Scroll Rack on P0's battlefield, placeholder hand cards and a
/// placeholder library (`library` lists it top first).
struct RackBoard {
    runner: GameRunner,
    rack: ObjectId,
    hand: Vec<ObjectId>,
    library: Vec<ObjectId>,
}

fn db() -> &'static CardDatabase {
    shared_card_db().expect("the committed integration card fixture is required")
}

fn colorless(count: usize) -> Vec<ManaUnit> {
    (0..count)
        .map(|_| ManaUnit::new(ManaType::Colorless, ObjectId(0), false, vec![]))
        .collect()
}

/// Builds the board; `setup` adds further cards and returns what the test needs.
fn rack_board<T>(
    hand_count: usize,
    library_count: usize,
    setup: impl FnOnce(&mut GameScenario, &'static CardDatabase) -> T,
) -> (RackBoard, T) {
    let db = db();
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let rack = scenario.add_real_card(P0, "Scroll Rack", Zone::Battlefield, db);
    let hand: Vec<ObjectId> = (0..hand_count)
        .map(|i| scenario.add_card_to_hand(P0, &hand_name(i)))
        .collect();
    // Each call puts the card on top, so add the bottom card first.
    let mut library: Vec<ObjectId> = (0..library_count)
        .rev()
        .map(|i| scenario.add_card_to_library_top(P0, &library_name(i)))
        .collect();
    library.reverse();
    scenario.with_mana_pool(P0, colorless(1));
    let extra = setup(&mut scenario, db);
    let board = RackBoard {
        runner: scenario.build(),
        rack,
        hand,
        library,
    };
    (board, extra)
}

fn hand_name(i: usize) -> String {
    format!("Hand {i}")
}

fn library_name(i: usize) -> String {
    format!("Library {i}")
}

fn act(runner: &mut GameRunner, action: GameAction, trace: &mut Trace) {
    let before = runner.state().clone();
    let result = runner
        .act(action.clone())
        .unwrap_or_else(|error| panic!("{action:?} was rejected: {error:?}"));
    trace
        .log
        .extend(resolve_log_entries(&result.events, &before, runner.state()));
    trace.events.extend(result.events);
}

/// CR 602.2: activates Rack's ability, paying {1} from the pool, and stops at
/// the priority window with the ability on the stack.
fn activate_rack(board: &mut RackBoard, trace: &mut Trace) {
    act(
        &mut board.runner,
        GameAction::ActivateAbility {
            source_id: board.rack,
            ability_index: 0,
            payment_mode: CastPaymentMode::Auto,
        },
        trace,
    );
    if matches!(
        board.runner.state().waiting_for,
        WaitingFor::ManaPayment { .. }
    ) {
        act(&mut board.runner, GameAction::PassPriority, trace);
    }
    assert_eq!(
        board.runner.state().waiting_for,
        WaitingFor::Priority { player: P0 },
        "Rack's ability waits for priority passes"
    );
    assert_eq!(
        board.runner.state().stack.len(),
        1,
        "Rack's ability is on the stack"
    );
}

/// Passes priority while the stack holds something, until a choice prompt or an
/// empty stack. Any other prompt (a target prompt included) is a failure.
fn pass_to_prompt(runner: &mut GameRunner, trace: &mut Trace) {
    for _ in 0..STEP_BUDGET {
        match &runner.state().waiting_for {
            WaitingFor::Priority { .. } if !runner.state().stack.is_empty() => {
                act(runner, GameAction::PassPriority, trace);
            }
            WaitingFor::Priority { .. } | WaitingFor::EffectZoneChoice { .. } => return,
            other => panic!("unexpected prompt while passing priority: {other:?}"),
        }
    }
    panic!(
        "priority passes reached no prompt within {STEP_BUDGET} steps: {:?}",
        runner.state().waiting_for
    );
}

/// Resolves Rack's ability up to its hand-exile prompt and exiles `cards`.
fn exile_from_hand(board: &mut RackBoard, cards: &[ObjectId], trace: &mut Trace) {
    pass_to_prompt(&mut board.runner, trace);
    let hand_size = board.runner.state().players[0].hand.len();
    match &board.runner.state().waiting_for {
        WaitingFor::EffectZoneChoice {
            player: P0,
            zone: Zone::Hand,
            effect_kind: EffectKind::ChangeZone,
            up_to: true,
            min_count: 0,
            count,
            ..
        } if *count == hand_size => {}
        other => panic!("expected Rack's hand-exile prompt, got {other:?}"),
    }
    act(
        &mut board.runner,
        GameAction::SelectCards {
            cards: cards.to_vec(),
        },
        trace,
    );
}

/// Asserts the CR 401.4 arrangement prompt for exactly `exiled` is open.
fn assert_arrangement_prompt(runner: &GameRunner, exiled: &[ObjectId]) {
    match &runner.state().waiting_for {
        WaitingFor::EffectZoneChoice {
            player: P0,
            effect_kind: EffectKind::PutAtLibraryPosition,
            library_position: Some(LibraryPosition::Top),
            up_to: false,
            count,
            min_count,
            cards,
            ..
        } if *count == exiled.len() && *min_count == exiled.len() => {
            assert_eq!(
                sorted(cards),
                sorted(exiled),
                "the prompt orders the exiled cards"
            );
        }
        other => panic!("arrangement prompt never opened: {other:?}"),
    }
}

/// Answers the open arrangement prompt with `order` (top to bottom).
fn arrange(runner: &mut GameRunner, order: &[ObjectId], trace: &mut Trace) {
    assert_arrangement_prompt(runner, order);
    act(
        runner,
        GameAction::SelectCards {
            cards: order.to_vec(),
        },
        trace,
    );
}

fn assert_settled(runner: &GameRunner) {
    let state = runner.state();
    assert!(
        state.stack.is_empty(),
        "Rack's ability resolved: {:?}",
        state.stack
    );
    assert_eq!(state.waiting_for, WaitingFor::Priority { player: P0 });
}

fn sorted(ids: &[ObjectId]) -> Vec<ObjectId> {
    let mut ids = ids.to_vec();
    ids.sort();
    ids
}

fn library_top(runner: &GameRunner, count: usize) -> Vec<ObjectId> {
    runner.state().players[0]
        .library
        .iter()
        .take(count)
        .copied()
        .collect()
}

fn name_seen_by(runner: &GameRunner, viewer: PlayerId, id: ObjectId) -> String {
    filter_state_for_viewer(runner.state(), viewer).objects[&id]
        .name
        .clone()
}

fn object_name(runner: &GameRunner, id: ObjectId) -> String {
    runner.state().objects[&id].name.clone()
}

fn log_names_card(log: &[GameLogEntry], name: &str) -> bool {
    log.iter()
        .flat_map(|entry| entry.segments.iter())
        .any(|segment| match segment {
            LogSegment::CardName { name: shown, .. } => shown == name,
            LogSegment::Text(text) => text.contains(name),
            _ => false,
        })
}

fn is_hand_exile_of(event: &GameEvent, card: ObjectId) -> bool {
    matches!(
        event,
        GameEvent::ZoneChanged {
            object_id,
            from: Some(Zone::Hand),
            to: Zone::Exile,
            ..
        } if *object_id == card
    )
}

fn zone_change_names(events: &[GameEvent], name: &str) -> bool {
    events
        .iter()
        .any(|event| matches!(event, GameEvent::ZoneChanged { record, .. } if record.name == name))
}

/// Rack exiles the first `exile_count` hand cards and, for two or more, answers
/// the arrangement in exile order. Checks the hand, the library and that P0 has
/// not lost (CR 121.5: this is not a draw).
fn count_row(row: &str, hand_count: usize, library_count: usize, exile_count: usize) {
    let (mut board, ()) = rack_board(hand_count, library_count, |_, _| ());
    let exiled: Vec<ObjectId> = board.hand[..exile_count].to_vec();
    let mut trace = Trace::default();
    activate_rack(&mut board, &mut trace);
    exile_from_hand(&mut board, &exiled, &mut trace);
    if exile_count >= 2 {
        arrange(&mut board.runner, &exiled, &mut trace);
    }
    assert_settled(&board.runner);

    let taken = exile_count.min(library_count);
    let state = board.runner.state();
    let player = &state.players[0];
    let hand: Vec<ObjectId> = player.hand.iter().copied().collect();
    let expected_hand: Vec<ObjectId> = board.hand[exile_count..]
        .iter()
        .chain(board.library[..taken].iter())
        .copied()
        .collect();
    assert_eq!(
        sorted(&hand),
        sorted(&expected_hand),
        "{row}: the hand gains the original top {taken} library cards"
    );
    let library: Vec<ObjectId> = player.library.iter().copied().collect();
    let expected_library: Vec<ObjectId> = exiled
        .iter()
        .chain(board.library[taken..].iter())
        .copied()
        .collect();
    assert_eq!(
        library, expected_library,
        "{row}: every exiled card is back on top of the library"
    );
    assert!(
        !player.is_eliminated && !player.drew_from_empty_library,
        "{row}: a short library is not a draw, so P0 has not lost"
    );
}

/// CR 608.2c + CR 121.5: "that many" counts the exiled cards, a short or empty
/// library only gives what is there, and the exiled cards go back on top.
#[test]
fn scroll_rack_counts_and_short_libraries() {
    count_row("zero_exiled", 2, 3, 0);
    count_row("one_of_two", 2, 3, 1);
    count_row("all_exiled", 3, 4, 3);
    count_row("short_library", 3, 1, 3);
    count_row("empty_library", 2, 0, 2);
}

/// CR 406.3 + CR 701.20e: at the arrangement prompt the opponent sees neither
/// the exiled cards nor which ones are being ordered, while the controller,
/// told to look at them, sees them. CR 401.4: the owner orders them.
#[test]
fn prompt_hides_pile_from_opponent_and_shows_controller() {
    let (mut board, ()) = rack_board(3, 4, |_, _| ());
    let exiled = board.hand.clone();
    let mut trace = Trace::default();
    activate_rack(&mut board, &mut trace);
    exile_from_hand(&mut board, &exiled, &mut trace);
    assert_arrangement_prompt(&board.runner, &exiled);

    let p0_view = filter_state_for_viewer(board.runner.state(), P0);
    let p1_view = filter_state_for_viewer(board.runner.state(), P1);
    for (i, &card) in exiled.iter().enumerate() {
        let object = &board.runner.state().objects[&card];
        assert!(
            object.zone == Zone::Exile && object.face_down,
            "reach guard: {card:?} waits in exile face down"
        );
        assert_eq!(
            p1_view.objects[&card].name, HIDDEN_CARD_NAME,
            "the opponent sees a face-down exiled card"
        );
        assert_eq!(
            p0_view.objects[&card].name,
            hand_name(i),
            "controller cannot see the cards they are ordering"
        );
    }
    match &p1_view.waiting_for {
        WaitingFor::EffectZoneChoice { cards, .. } => assert!(
            cards.iter().all(|card| !exiled.contains(card)),
            "the opponent's copy of the prompt names no exiled card: {cards:?}"
        ),
        other => panic!("the opponent sees the arrangement prompt, got {other:?}"),
    }
    match &p0_view.waiting_for {
        WaitingFor::EffectZoneChoice { cards, .. } => {
            assert_eq!(
                sorted(cards),
                sorted(&exiled),
                "P0's prompt offers the pile"
            )
        }
        other => panic!("P0 sees the arrangement prompt, got {other:?}"),
    }

    let order = [exiled[2], exiled[0], exiled[1]];
    arrange(&mut board.runner, &order, &mut trace);
    assert_settled(&board.runner);
    assert_eq!(library_top(&board.runner, 3), order.to_vec());
    for i in 0..exiled.len() {
        assert!(
            !log_names_card(&trace.log, &hand_name(i)),
            "no log entry names the exiled card {}",
            hand_name(i)
        );
    }
}

/// CR 401.4: the owner's answer is the top-to-bottom order of the cards.
#[test]
fn controller_order_is_applied_both_ways() {
    for pick in [[1, 2, 0], [2, 0, 1]] {
        let (mut board, ()) = rack_board(3, 4, |_, _| ());
        let exiled = board.hand.clone();
        let mut trace = Trace::default();
        activate_rack(&mut board, &mut trace);
        exile_from_hand(&mut board, &exiled, &mut trace);
        let order: Vec<ObjectId> = pick.iter().map(|&i| exiled[i]).collect();
        let mut delivery = Trace::default();
        arrange(&mut board.runner, &order, &mut delivery);
        assert_settled(&board.runner);
        assert_eq!(
            library_top(&board.runner, 3),
            order,
            "the library top follows the chosen order {pick:?}"
        );
        let p1_events = filter_events_for_viewer(&delivery.events, board.runner.state(), P1);
        for i in 0..exiled.len() {
            assert!(
                !zone_change_names(&p1_events, &hand_name(i)),
                "the opponent's delivery events name no exiled card"
            );
        }
    }
}

/// CR 400.2 + CR 406.3 + CR 402.3: a lone exiled card goes back on top within
/// the same resolution (no prompt), and its face-down hand exile still reaches
/// only its owner.
#[test]
fn single_exiled_card_event_stays_private() {
    let (mut board, ()) = rack_board(2, 3, |_, _| ());
    let exiled = board.hand[0];
    let mut trace = Trace::default();
    activate_rack(&mut board, &mut trace);
    exile_from_hand(&mut board, &[exiled], &mut trace);
    assert_settled(&board.runner);
    assert_eq!(library_top(&board.runner, 1), vec![exiled]);

    let exile_event = trace
        .events
        .iter()
        .find(|event| is_hand_exile_of(event, exiled))
        .expect("reach guard: the ability exiled the card from hand");
    let GameEvent::ZoneChanged { record, .. } = exile_event else {
        unreachable!("is_hand_exile_of matched a ZoneChanged event");
    };
    assert!(
        record
            .trigger_source_context
            .as_ref()
            .is_some_and(|context| context.face_down),
        "reach guard: the exile is marked face down at event time"
    );

    let p1_events = filter_events_for_viewer(&trace.events, board.runner.state(), P1);
    assert!(
        !p1_events
            .iter()
            .any(|event| is_hand_exile_of(event, exiled))
            && !zone_change_names(&p1_events, &hand_name(0)),
        "opponent learned the exiled card's name"
    );
    let p0_events = filter_events_for_viewer(&trace.events, board.runner.state(), P0);
    assert!(
        p0_events.iter().any(|event| matches!(
            event,
            GameEvent::ZoneChanged { object_id, from: Some(Zone::Hand), to: Zone::Exile, record }
                if *object_id == exiled && record.name == hand_name(0)
        )),
        "the owner, who held the card, keeps its exile event"
    );
    assert!(
        !log_names_card(&trace.log, &hand_name(0)),
        "no log entry names the exiled card"
    );
}

/// CR 113.7a + CR 406.3: Shatter ("Destroy target artifact.") destroys Rack in
/// response. The ability still resolves; its controller still looks at the
/// cards it exiled (its linked-exile LKI, CR 608.2c + CR 113.7a) and arranges them.
#[test]
fn rack_destroyed_in_response_still_resolves() {
    let (mut board, shatter) = rack_board(2, 3, |scenario, db| {
        let shatter = scenario.add_real_card(P1, "Shatter", Zone::Hand, db);
        scenario.with_mana_pool(
            P1,
            vec![
                ManaUnit::new(ManaType::Red, ObjectId(0), false, vec![]),
                ManaUnit::new(ManaType::Colorless, ObjectId(0), false, vec![]),
            ],
        );
        shatter
    });
    let exiled = board.hand.clone();
    let mut trace = Trace::default();
    activate_rack(&mut board, &mut trace);
    act(&mut board.runner, GameAction::PassPriority, &mut trace);
    assert_eq!(
        board.runner.state().waiting_for,
        WaitingFor::Priority { player: P1 },
        "P1 may respond to Rack's ability"
    );
    let rack = board.rack;
    let committed = board.runner.cast(shatter).target_object(rack).commit();
    trace.events.extend(committed.events().iter().cloned());
    assert_eq!(
        committed.state().stack.len(),
        2,
        "Shatter is above Rack's ability"
    );
    drop(committed);

    exile_from_hand(&mut board, &exiled, &mut trace);
    assert_eq!(
        board.runner.state().objects[&rack].zone,
        Zone::Graveyard,
        "reach guard: Shatter destroyed Rack before its ability resolved"
    );
    assert_arrangement_prompt(&board.runner, &exiled);
    for (i, &card) in exiled.iter().enumerate() {
        assert_eq!(
            name_seen_by(&board.runner, P0, card),
            hand_name(i),
            "controller can't see the pile after Rack left"
        );
        assert_eq!(name_seen_by(&board.runner, P1, card), HIDDEN_CARD_NAME);
    }
    let order = [exiled[1], exiled[0]];
    arrange(&mut board.runner, &order, &mut trace);
    assert_settled(&board.runner);
    assert_eq!(library_top(&board.runner, 2), order.to_vec());
    let hand: Vec<ObjectId> = board.runner.state().players[0]
        .hand
        .iter()
        .copied()
        .collect();
    assert_eq!(
        sorted(&hand),
        sorted(&board.library[..2]),
        "the hand gained the top two library cards"
    );
}

/// Casts Summoner's Egg and exiles `card` with its "you may exile a card from
/// your hand face down" trigger, accepting the optional trigger.
fn cast_egg_exiling(runner: &mut GameRunner, egg: ObjectId, card: ObjectId, trace: &mut Trace) {
    let committed = runner.cast(egg).commit();
    trace.events.extend(committed.events().iter().cloned());
    drop(committed);
    let mut answered = false;
    for _ in 0..STEP_BUDGET {
        let state = runner.state();
        let action = match &state.waiting_for {
            WaitingFor::Priority { .. } if state.stack.is_empty() => {
                assert!(
                    answered,
                    "Summoner's Egg's trigger never asked for a hand card"
                );
                return;
            }
            WaitingFor::Priority { .. } => GameAction::PassPriority,
            WaitingFor::OptionalEffectChoice { .. } => {
                GameAction::DecideOptionalEffect { accept: true }
            }
            WaitingFor::EffectZoneChoice {
                player: P0,
                zone: Zone::Hand,
                cards,
                ..
            } if !answered && cards.contains(&card) => {
                answered = true;
                GameAction::SelectCards { cards: vec![card] }
            }
            other => panic!("unexpected prompt while resolving Summoner's Egg: {other:?}"),
        };
        act(runner, action, trace);
    }
    panic!(
        "Summoner's Egg did not resolve within {STEP_BUDGET} steps: {:?}",
        runner.state().waiting_for
    );
}

/// CR 406.3: Rack's look covers only the cards Rack exiled. Summoner's Egg's
/// face-down card stays hidden from its own controller, as the Egg's ruling
/// says ("you can't look at the card once it's imprinted").
#[test]
fn other_face_down_exile_stays_hidden_from_its_controller() {
    let (mut board, (egg, egg_card)) = rack_board(2, 3, |scenario, db| {
        let egg = scenario.add_real_card(P0, "Summoner's Egg", Zone::Hand, db);
        let egg_card = scenario.add_card_to_hand(P0, "Imprinted Card");
        scenario.with_mana_pool(P0, colorless(4));
        (egg, egg_card)
    });
    let rack_cards = board.hand.clone();
    let mut trace = Trace::default();
    cast_egg_exiling(&mut board.runner, egg, egg_card, &mut trace);
    let imprinted = &board.runner.state().objects[&egg_card];
    assert!(
        imprinted.zone == Zone::Exile && imprinted.face_down,
        "reach guard: Summoner's Egg exiled the card face down"
    );

    activate_rack(&mut board, &mut trace);
    exile_from_hand(&mut board, &rack_cards, &mut trace);
    assert_arrangement_prompt(&board.runner, &rack_cards);
    for (i, &card) in rack_cards.iter().enumerate() {
        assert_eq!(name_seen_by(&board.runner, P0, card), hand_name(i));
        assert_eq!(name_seen_by(&board.runner, P1, card), HIDDEN_CARD_NAME);
    }
    assert_eq!(
        object_name(&board.runner, egg_card),
        "Imprinted Card",
        "reach guard: the imprinted card keeps its real name"
    );
    for viewer in [P0, P1] {
        assert_eq!(
            name_seen_by(&board.runner, viewer, egg_card),
            HIDDEN_CARD_NAME,
            "{viewer:?} must not see the card Summoner's Egg exiled face down"
        );
    }
    arrange(&mut board.runner, &rack_cards, &mut trace);
    assert_settled(&board.runner);
    assert_eq!(library_top(&board.runner, 2), rack_cards);
    assert_eq!(
        board.runner.state().objects[&egg_card].zone,
        Zone::Exile,
        "Rack put back only the cards it exiled"
    );
}
