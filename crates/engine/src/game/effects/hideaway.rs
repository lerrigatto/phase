//! Hideaway conceal step (CR 702.75a).
//!
//! The chosen card has just been exiled (face up) by the preceding `Effect::Dig`
//! step of a Hideaway ETB ability (`database/hideaway.rs`); the `DigChoice`
//! resolution bound that card onto this sub-ability's targets. This resolver
//! finishes CR 702.75a's exile clause by:
//!
//! - turning the exiled card **face down** (CR 406.3 — a card exiled face down
//!   can't be examined by any player except where an instruction allows it), and
//! - **linking it to the source** in the persistent `exile_links` pool
//!   (CR 607.2a / CR 406.6) so the card's companion "you may play the exiled
//!   card …" ability (`TargetFilter::ExiledBySource`) can later play it, and so
//!   `visibility.rs` lets the link's live rule and its CR 406.3 latch of every
//!   player once admitted look at the card.
//!
//! This is a continuation step, never announced as a targeted effect: its target
//! is `TargetFilter::ParentTarget`, inherited from the `Dig` continuation — or
//! the just-published set sentinel after a look-then-exile-all `ExileTop`
//! rewrite, which publishes a set but binds no targets.
//!
//! The effect's `face_down` field selects the mode. `ExileConcealment::FaceDown`
//! is the conceal step above. `ExileConcealment::Public` is an instruction to
//! look at the exiled cards ("Then look at the exiled cards", Scroll Rack —
//! target `TargetFilter::ExiledBySource`, grantee `AbilityController`): it
//! leaves each card's face as it is and latches the grantee's CR 406.3 look only
//! on the face-down cards; a face-up exiled card may already be examined by any
//! player (CR 406.3). The target only says which cards the step reads.

use crate::game::effects::grant_permission;
use crate::game::targeting::resolved_object_ids_for_filter;
use crate::types::ability::{Effect, EffectError, EffectKind, ResolvedAbility, TargetFilter};
use crate::types::events::GameEvent;
use crate::types::game_state::{GameState, LookGrant};
use crate::types::zones::Zone;

/// CR 702.75a: Conceal the just-exiled card — turn it face down and link it to
/// the Hideaway source. CR 406.3: with `face_down: Public` (a look instruction),
/// latch the grantee's look on the face-down cards without changing any card's
/// face.
pub fn resolve(
    state: &mut GameState,
    ability: &ResolvedAbility,
    events: &mut Vec<GameEvent>,
) -> Result<(), EffectError> {
    let Effect::HideawayConceal {
        target,
        grantee,
        face_down,
    } = &ability.effect
    else {
        return Err(EffectError::MissingParam("HideawayConceal".to_string()));
    };

    // CR 608.2c + CR 113.7a: "the exiled cards" are the cards this ability's earlier
    // instruction exiled, read from the source's linked pile (live links of the acting
    // incarnation, else its linked-exile LKI), never an announced target.
    let exiled = match target {
        TargetFilter::ExiledBySource => {
            super::put_on_top::cards_exiled_with_source_now(state, ability.source_id)
        }
        other => resolved_object_ids_for_filter(state, ability, other),
    };
    // CR 406.3: exiled cards are face up unless an instruction says otherwise.
    // The conceal step exiles its card face down; a look instruction leaves
    // each card's face as it is.
    let conceals = face_down.is_face_down();
    for obj_id in exiled {
        // CR 406.3: only a card actually in exile (placed there by the preceding
        // Dig) is concealed; guard against a card that left exile via a
        // replacement before this step resolves. A single mutable lookup serves
        // the zone guard, the face-down flip and the face check; the borrow ends
        // before the exile-link push below re-borrows `state`.
        match state.objects.get_mut(&obj_id) {
            Some(obj) if obj.zone == Zone::Exile && conceals => obj.face_down = true,
            // CR 406.3: a look instruction admits the player only to a face-down
            // card; a face-up exiled card may already be examined by any player,
            // so it gets no look link.
            Some(obj) if obj.zone == Zone::Exile && obj.face_down => {}
            _ => continue,
        }
        // CR 406.3 + CR 608.2c: the player admitted to look. With no grantee
        // the source's controller may (CR 702.75a); otherwise whoever the
        // grantee names — usually the controller, but a subject-performed
        // exile (Vulcan Mind-Meld) admits its exiler. A grantee that names no
        // player records no look link for the card.
        let (grant, looker) = match grantee {
            Some(grantee) => {
                match grant_permission::resolve_grantee(state, ability, *grantee, obj_id) {
                    Some(player) => (LookGrant::Player { player }, player),
                    None => continue,
                }
            }
            None => (LookGrant::SourceController, ability.controller),
        };
        crate::game::exile_links::push_look_link(state, obj_id, ability.source_id, grant, looker);
    }

    events.push(GameEvent::EffectResolved {
        kind: EffectKind::HideawayConceal,
        source_id: ability.source_id,
        subject: None,
    });
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game::exile_links::push_tracked_by_source;
    use crate::game::zones::create_object;
    use crate::types::ability::{ExileConcealment, PermissionGrantee};
    use crate::types::game_state::ExileLinkKind;
    use crate::types::identifiers::{CardId, ObjectId};
    use crate::types::player::PlayerId;

    fn link_kind(state: &GameState, exiled_id: ObjectId, source_id: ObjectId) -> &ExileLinkKind {
        &state
            .exile_links
            .iter()
            .find(|link| link.exiled_id == exiled_id && link.source_id == source_id)
            .expect("exiled card lost its link to the source")
            .kind
    }

    /// A linked pile of one face-up and one face-down exiled card.
    struct LinkedPile {
        state: GameState,
        source: ObjectId,
        face_up: ObjectId,
        face_down: ObjectId,
    }

    fn linked_pile() -> LinkedPile {
        let mut state = GameState::new_two_player(7);
        let source = create_object(
            &mut state,
            CardId(1),
            PlayerId(0),
            "Linked-exile source".into(),
            Zone::Battlefield,
        );
        let face_up = create_object(
            &mut state,
            CardId(2),
            PlayerId(0),
            "Face-up exiled card".into(),
            Zone::Exile,
        );
        let face_down = create_object(
            &mut state,
            CardId(3),
            PlayerId(0),
            "Face-down exiled card".into(),
            Zone::Exile,
        );
        state
            .objects
            .get_mut(&face_down)
            .expect("face-down card exists")
            .face_down = true;
        push_tracked_by_source(&mut state, face_up, source);
        push_tracked_by_source(&mut state, face_down, source);
        LinkedPile {
            state,
            source,
            face_up,
            face_down,
        }
    }

    fn linked_pile_ability(source: ObjectId, face_down: ExileConcealment) -> ResolvedAbility {
        ResolvedAbility::new(
            Effect::HideawayConceal {
                target: TargetFilter::ExiledBySource,
                grantee: Some(PermissionGrantee::AbilityController),
                face_down,
            },
            vec![],
            source,
            PlayerId(0),
        )
    }

    /// CR 702.75a + CR 406.3: the mode is the `face_down` field, not the target —
    /// a conceal step reading the linked pile turns its face-up card face down.
    #[test]
    fn conceal_step_reading_linked_pile_turns_face_up_card_face_down() {
        // Arrange
        let LinkedPile {
            mut state,
            source,
            face_up,
            face_down,
        } = linked_pile();
        let ability = linked_pile_ability(source, ExileConcealment::FaceDown);
        let mut events = Vec::new();

        // Act
        resolve(&mut state, &ability, &mut events).expect("conceal step resolves");

        // Assert
        assert!(
            state.objects[&face_up].face_down,
            "conceal step on the linked pile left a face-up exiled card face up"
        );
        assert!(
            state.objects[&face_down].face_down,
            "conceal step on the linked pile turned a face-down exiled card face up"
        );
        assert!(
            matches!(
                link_kind(&state, face_up, source),
                ExileLinkKind::HideawayLookable {
                    grant: LookGrant::Player { player: PlayerId(0) },
                    lookers,
                    ..
                } if lookers.contains(&PlayerId(0))
            ),
            "conceal step did not let its controller look at the card it turned face down"
        );
    }

    /// CR 406.3: a look instruction ("look at the exiled cards") leaves each
    /// linked card's face as it is and latches the look only on face-down cards.
    #[test]
    fn look_instruction_keeps_faces_and_latches_look_only_on_face_down_cards() {
        // Arrange
        let LinkedPile {
            mut state,
            source,
            face_up,
            face_down,
        } = linked_pile();
        let ability = linked_pile_ability(source, ExileConcealment::Public);
        let mut events = Vec::new();

        // Act
        resolve(&mut state, &ability, &mut events).expect("look instruction resolves");

        // Assert
        assert!(
            state.objects[&face_down].face_down,
            "look instruction turned a face-down exiled card face up"
        );
        assert!(
            matches!(
                link_kind(&state, face_down, source),
                ExileLinkKind::HideawayLookable {
                    grant: LookGrant::Player { player: PlayerId(0) },
                    lookers,
                    ..
                } if lookers.contains(&PlayerId(0))
            ),
            "look instruction did not let its controller look at the face-down exiled card"
        );
        assert!(
            !state.objects[&face_up].face_down,
            "look instruction turned a face-up exiled card face down"
        );
        assert_eq!(
            link_kind(&state, face_up, source),
            &ExileLinkKind::TrackedBySource,
            "look instruction changed the link kind of a face-up exiled card"
        );
    }
}
