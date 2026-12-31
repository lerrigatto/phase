//! PROBE (temporary): observe what printed Scroll Rack does today.

use engine::game::scenario::{GameRunner, GameScenario, P0, P1};
use engine::game::scenario_db::GameScenarioDbExt;
use engine::game::visibility::{filter_events_for_viewer, filter_state_for_viewer};
use engine::types::actions::{GameAction, LibraryTopArrangement};
use engine::types::events::GameEvent;
use engine::types::game_state::{CastPaymentMode, WaitingFor};
use engine::types::identifiers::ObjectId;
use engine::types::mana::{ManaType, ManaUnit};
use engine::types::phase::Phase;
use engine::types::zones::Zone;

use crate::support::shared_card_db;

struct Board {
    runner: GameRunner,
    rack: ObjectId,
    hand: Vec<ObjectId>,
    library_top_first: Vec<ObjectId>,
    shatter: Option<ObjectId>,
}

fn board(hand_n: usize, library_n: usize, with_shatter: bool) -> Board {
    let db = shared_card_db().expect("fixture");
    let mut scenario = GameScenario::new();
    scenario.at_phase(Phase::PreCombatMain);
    let rack = scenario.add_real_card(P0, "Scroll Rack", Zone::Battlefield, db);
    let hand: Vec<ObjectId> = (0..hand_n)
        .map(|i| scenario.add_card_to_hand(P0, &format!("Hand {i}")))
        .collect();
    let mut library: Vec<ObjectId> = (0..library_n)
        .map(|i| scenario.add_card_to_library_top(P0, &format!("Library {i}")))
        .collect();
    library.reverse();
    let shatter = with_shatter.then(|| scenario.add_real_card(P1, "Shatter", Zone::Hand, db));
    if with_shatter {
        scenario.with_mana_pool(
            P1,
            vec![
                ManaUnit::new(ManaType::Red, ObjectId(0), false, vec![]),
                ManaUnit::new(ManaType::Colorless, ObjectId(0), false, vec![]),
            ],
        );
    }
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
    {
        let obj = runner.state_mut().objects.get_mut(&rack).unwrap();
        std::sync::Arc::make_mut(&mut obj.abilities)[0].face_down_in_exile =
            engine::types::ability::ExileConcealment::FaceDown;
        std::sync::Arc::make_mut(&mut obj.base_abilities)[0].face_down_in_exile =
            engine::types::ability::ExileConcealment::FaceDown;
    }
    Board {
        runner,
        rack,
        hand,
        library_top_first: library,
        shatter,
    }
}

fn wf_name(wf: &WaitingFor) -> String {
    format!("{wf:?}").chars().take(220).collect()
}

/// Drives the activation; `exile` = cards to choose; `order` = top-first order for arrangement.
fn drive(
    b: &mut Board,
    label: &str,
    exile: &[ObjectId],
    order: Option<&[ObjectId]>,
) -> Vec<GameEvent> {
    let mut events = Vec::new();
    let r = b
        .runner
        .act(GameAction::ActivateAbility {
            source_id: b.rack,
            ability_index: 0,
            payment_mode: CastPaymentMode::Auto,
        })
        .expect("activate");
    events.extend(r.events);
    let mut shattered = false;
    for step in 0..80 {
        let wf = b.runner.state().waiting_for.clone();
        eprintln!("[{label}] step {step}: {}", wf_name(&wf));
        let result = match wf {
            WaitingFor::ManaPayment { .. } => b.runner.act(GameAction::PassPriority),
            WaitingFor::Priority { player } => {
                if b.runner.state().stack.is_empty() {
                    break;
                }
                if player == P1 && !shattered {
                    if let Some(s) = b.shatter {
                        shattered = true;
                        let _ = b
                            .runner
                            .act(GameAction::CastSpell {
                                object_id: s,
                                card_id: b.runner.state().objects[&s].card_id,
                                targets: vec![],
                                payment_mode: CastPaymentMode::Auto,
                            })
                            .map(|r| {
                                events.extend(r.events.clone());
                                r
                            });
                        continue;
                    }
                }
                b.runner.act(GameAction::PassPriority)
            }
            WaitingFor::EffectZoneChoice { ref cards, .. } => {
                let p1_view = filter_state_for_viewer(b.runner.state(), P1);
                eprintln!(
                    "[{label}] EZC offered {cards:?}; P1 sees waiting_for {}",
                    wf_name(&p1_view.waiting_for)
                );
                b.runner.act(GameAction::SelectCards {
                    cards: exile.to_vec(),
                })
            }
            WaitingFor::LibraryTopArrangement { ref sets, chooser } => {
                let state = b.runner.state();
                for set in sets {
                    for id in &set.cards {
                        let o = &state.objects[id];
                        let v = filter_state_for_viewer(state, P1);
                        let pv = v.objects.get(id);
                        eprintln!(
                            "[{label}] arrange card {id:?} zone={:?} face_down={} | P1 view: {:?}",
                            o.zone,
                            o.face_down,
                            pv.map(|o| (o.name.clone(), o.face_down, o.zone))
                        );
                    }
                }
                eprintln!(
                    "[{label}] private_look {:?} {:?}",
                    state.private_look_ids, state.private_look_player
                );
                let top = order
                    .map(|o| o.to_vec())
                    .unwrap_or_else(|| sets[0].cards.clone());
                b.runner.act(GameAction::ArrangeLibraryTop {
                    arrangements: vec![LibraryTopArrangement {
                        holder: chooser,
                        top,
                        bottom: vec![],
                    }],
                })
            }
            WaitingFor::TargetSelection { .. } | WaitingFor::TriggerTargetSelection { .. } => {
                let rack = b.rack;
                b.runner.act(GameAction::SelectTargets {
                    targets: vec![engine::types::ability::TargetRef::Object(rack)],
                })
            }
            other => panic!("[{label}] unexpected prompt {other:?}"),
        };
        match result {
            Ok(r) => {
                // Snapshot exiled cards right after each step.
                let state = b.runner.state();
                for id in exile {
                    if state.objects.get(id).map(|o| o.zone) == Some(Zone::Exile) {
                        let v = filter_state_for_viewer(state, P1);
                        eprintln!(
                            "[{label}]   exiled {id:?} face_down={} P1 view={:?} P0 view={:?}",
                            state.objects[id].face_down,
                            v.objects.get(id).map(|o| (o.name.clone(), o.face_down)),
                            filter_state_for_viewer(state, P0)
                                .objects
                                .get(id)
                                .map(|o| (o.name.clone(), o.face_down)),
                        );
                    }
                }
                for e in filter_events_for_viewer(&r.events, state, P0) {
                    if let GameEvent::ZoneChanged {
                        object_id,
                        from,
                        to,
                        record,
                    } = &e
                    {
                        if exile.contains(object_id) {
                            eprintln!("[{label}]   P0 event {object_id:?} {from:?}->{to:?} record.name={:?}", record.name);
                        }
                    }
                }
                let p1_events = filter_events_for_viewer(&r.events, state, P1);
                for e in &p1_events {
                    if let GameEvent::ZoneChanged {
                        object_id,
                        from,
                        to,
                        record,
                    } = e
                    {
                        if exile.contains(object_id) {
                            eprintln!("[{label}]   P1 event {object_id:?} {from:?}->{to:?} record.name={:?}", record.name);
                        }
                    }
                }
                for le in &r.log_entries {
                    eprintln!("[{label}]   log {le:?}");
                }
                events.extend(r.events);
            }
            Err(e) => panic!("[{label}] action error {e:?}"),
        }
    }
    let s = b.runner.state();
    eprintln!(
        "[{label}] END waiting={} stack={} hand={:?} library={:?} exile={:?} rack_zone={:?}",
        wf_name(&s.waiting_for),
        s.stack.len(),
        s.players[0].hand,
        s.players[0].library.iter().take(8).collect::<Vec<_>>(),
        s.exile,
        s.objects.get(&b.rack).map(|o| o.zone)
    );
    let order_log: Vec<String> = events
        .iter()
        .filter_map(|e| match e {
            GameEvent::ZoneChanged {
                object_id,
                from,
                to,
                ..
            } => Some(format!("{object_id:?}:{from:?}->{to:?}")),
            _ => None,
        })
        .collect();
    eprintln!("[{label}] zone order {order_log:?}");
    events
}

#[test]
fn probe2_scroll_rack_runtime() {
    // A: exile zero.
    let mut b = board(2, 3, false);
    eprintln!("[A] hand {:?} lib {:?}", b.hand, b.library_top_first);
    drive(&mut b, "A-zero", &[], None);

    // B: exile one of two.
    let mut b = board(2, 3, false);
    let h = b.hand.clone();
    eprintln!("[B] hand {:?} lib {:?}", b.hand, b.library_top_first);
    drive(&mut b, "B-one", &h[..1], None);

    // C: exile all three, reversed order.
    let mut b = board(3, 5, false);
    let h = b.hand.clone();
    let rev: Vec<ObjectId> = h.iter().rev().copied().collect();
    eprintln!("[C] hand {:?} lib {:?}", b.hand, b.library_top_first);
    drive(&mut b, "C-all-rev", &h, Some(&rev));

    // C2: exile all three, given order.
    let mut b = board(3, 5, false);
    let h = b.hand.clone();
    let ord = vec![h[1], h[2], h[0]];
    eprintln!("[C2] hand {:?} lib {:?}", b.hand, b.library_top_first);
    drive(&mut b, "C2-order", &h, Some(&ord));

    // D: exile three, library has one.
    let mut b = board(3, 1, false);
    let h = b.hand.clone();
    eprintln!("[D] hand {:?} lib {:?}", b.hand, b.library_top_first);
    drive(&mut b, "D-short", &h, None);

    // E: library empty.
    let mut b = board(2, 0, false);
    let h = b.hand.clone();
    drive(&mut b, "E-empty", &h, None);

    // F: Shatter in response.
    let mut b = board(2, 3, true);
    let h = b.hand.clone();
    eprintln!("[F] hand {:?} lib {:?}", b.hand, b.library_top_first);
    drive(&mut b, "F-shatter", &h, None);
}
