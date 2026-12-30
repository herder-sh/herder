//! A card moving on the Tasks board (P43.8): when a task changes stage or lane, its card glides
//! from where it was to where it is now, and the cards around it close and open the gap. FLIP:
//! the cards' places are read before the board is drawn again and after, by their task, and
//! each card that moved is animated back from its old place with a transform. A redraw that
//! moves no card to another column or lane animates nothing, and reduced motion none at all.

use std::collections::HashMap;

use leptos::prelude::*;
use wasm_bindgen::{JsCast, JsValue};
use web_sys::Element;

/// How long a move takes, in milliseconds.
const MOVE_MS: f64 = 350.0;
/// Ease out, without overshoot.
const EASE_OUT: &str = "cubic-bezier(0.25, 1, 0.5, 1)";

/// Where a card was drawn: its box on screen, and its column and lane.
#[derive(Clone, Debug, PartialEq)]
pub struct Spot {
    x: f64,
    y: f64,
    place: (String, Option<String>),
}

/// The spot of every card under `board`, by its `data-card`: where it sits on the board, so
/// the page or the board scrolling is no move.
pub fn spots(board: &Element) -> HashMap<String, Spot> {
    let mut spots = HashMap::new();
    let origin = board.get_bounding_client_rect();
    let (left, top) = (
        origin.left() - f64::from(board.scroll_left()),
        origin.top() - f64::from(board.scroll_top()),
    );
    let Ok(cards) = board.query_selector_all("[data-card]") else {
        return spots;
    };
    for at in 0..cards.length() {
        let Some(card) = cards.item(at).and_then(|n| n.dyn_into::<Element>().ok()) else {
            continue;
        };
        let rect = card.get_bounding_client_rect();
        // A card in a folded lane has no place on screen.
        if rect.width() == 0.0 && rect.height() == 0.0 {
            continue;
        }
        let Some(key) = card.get_attribute("data-card") else {
            continue;
        };
        let lane = card
            .closest("[data-lane]")
            .ok()
            .flatten()
            .and_then(|lane| lane.get_attribute("data-lane"));
        let column = card.get_attribute("data-col").unwrap_or_default();
        spots.insert(
            key,
            Spot {
                x: rect.left() - left,
                y: rect.top() - top,
                place: (column, lane),
            },
        );
    }
    spots
}

/// Whether the person asked their system for less motion.
fn reduced_motion() -> bool {
    window()
        .match_media("(prefers-reduced-motion: reduce)")
        .ok()
        .flatten()
        .is_some_and(|query| query.matches())
}

/// Calls `el.method(args...)`, which `web-sys` keeps behind its unstable APIs.
fn call(el: &JsValue, method: &str, args: &js_sys::Array) -> Option<JsValue> {
    let f = js_sys::Reflect::get(el, &method.into())
        .ok()?
        .dyn_into::<js_sys::Function>()
        .ok()?;
    f.apply(el, args).ok()
}

/// Once the board under `board` is drawn again, moves each card that moved from its spot in
/// `before` to its new one, if any card went to another column or lane.
pub fn after_redraw(board: NodeRef<leptos::html::Div>, before: HashMap<String, Spot>) {
    if before.is_empty() || reduced_motion() {
        return;
    }
    // The new cards are in place once the effect drawing them returns.
    leptos::task::spawn_local(async move {
        let Some(board) = board.get_untracked() else {
            return;
        };
        let board: &Element = &board;
        let Ok(cards) = board.query_selector_all("[data-card]") else {
            return;
        };
        let cards: Vec<Element> = (0..cards.length())
            .filter_map(|at| cards.item(at))
            .filter_map(|node| node.dyn_into::<Element>().ok())
            .collect();
        // A redraw that moves no card to another column or lane leaves the cards, and any
        // still gliding, as they are.
        let moved = spots(board)
            .iter()
            .any(|(key, now)| before.get(key).is_some_and(|was| was.place != now.place));
        if !moved {
            return;
        }
        // A card still gliding from an earlier move is measured where it lands.
        for card in &cards {
            if let Some(running) = call(card, "getAnimations", &js_sys::Array::new()) {
                for animation in js_sys::Array::from(&running).iter() {
                    call(&animation, "cancel", &js_sys::Array::new());
                }
            }
        }
        let after = spots(board);
        for card in &cards {
            let Some(key) = card.get_attribute("data-card") else {
                continue;
            };
            let (Some(was), Some(now)) = (before.get(&key), after.get(&key)) else {
                continue;
            };
            let (dx, dy) = (was.x - now.x, was.y - now.y);
            if dx.abs() < 0.5 && dy.abs() < 0.5 {
                continue;
            }
            let from = js_sys::Object::new();
            let to = js_sys::Object::new();
            let _ = js_sys::Reflect::set(
                &from,
                &"transform".into(),
                &format!("translate({dx}px, {dy}px)").into(),
            );
            let _ = js_sys::Reflect::set(&to, &"transform".into(), &"none".into());
            let options = js_sys::Object::new();
            let _ = js_sys::Reflect::set(&options, &"duration".into(), &MOVE_MS.into());
            let _ = js_sys::Reflect::set(&options, &"easing".into(), &EASE_OUT.into());
            let frames = js_sys::Array::of2(&from, &to);
            call(card, "animate", &js_sys::Array::of2(&frames, &options));
        }
    });
}
