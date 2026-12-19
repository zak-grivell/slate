use crate::{AppRoute, theme::Base16Theme};
use dioxus::prelude::*;
use slate_api::{grade_review, review_deck, review_history, review_settings, save_review_settings};
use slate_shared::{Flashcard, Grade, ReviewDeck, ReviewHistory, ReviewMode, ReviewSettings, TypstFilePath};
use std::collections::{BTreeSet, VecDeque};

fn duration_label(seconds: u64) -> String {
    if seconds % 86400 == 0 {
        format!("{}d", seconds / 86400)
    } else if seconds % 3600 == 0 {
        format!("{}h", seconds / 3600)
    } else if seconds % 60 == 0 {
        format!("{}m", seconds / 60)
    } else {
        format!("{}m {}s", seconds / 60, seconds % 60)
    }
}

#[cfg(target_arch = "wasm32")]
fn now() -> u64 {
    (js_sys::Date::now() / 1000.0) as u64
}

#[cfg(not(target_arch = "wasm32"))]
fn now() -> u64 {
    std::time::SystemTime::UNIX_EPOCH
        .elapsed()
        .unwrap_or_default()
        .as_secs()
}

fn session_queue(total: usize) -> VecDeque<usize> {
    let mut order: Vec<_> = (0..total).collect();
    #[cfg(target_arch = "wasm32")]
    {
        for index in (1..total).rev() {
            let swap = (js_sys::Math::random() * (index + 1) as f64) as usize;
            order.swap(index, swap);
        }
    }
    order.drain(..).collect()
}

const REVIEW_STYLE: &str = r##"
body:has(.slate-review) { background: var(--base01); }
.slate-review {
    color: var(--base05);
    font-family: system-ui, sans-serif;
    width: min(100%, 44rem);
    height: 100dvh;
    margin: auto;
    padding: max(.5rem, env(safe-area-inset-top)) clamp(1rem, 5vw, 2rem) max(1rem, env(safe-area-inset-bottom));
    display: flex;
    flex-direction: column;
}
.slate-review-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: .75rem;
    font-size: .9rem;
}
.slate-review-title { font-size: 1.2rem; font-weight: 600; }
.slate-review-header a { display: flex; align-items: center; min-height: 44px; }
.slate-review-count { align-self: center; margin: -2rem 0 .75rem; pointer-events: none; font-variant-numeric: tabular-nums; font-size: .85rem; }
.slate-review-progress {
    flex: none;
    width: 100%;
    height: 3px;
    appearance: none;
    overflow: hidden;
    border-radius: 1rem;
    background: var(--base02);
}
.slate-review-progress::-webkit-progress-bar { background: var(--base02); }
.slate-review-progress::-webkit-progress-value { background: var(--base0D); }
.slate-review-progress::-moz-progress-bar { background: var(--base0D); }
.slate-review-panel {
    flex: 1;
    overflow: auto;
    display: flex;
    flex-direction: column;
    padding-block: 1.5rem;
    overflow-wrap: anywhere;
}
.slate-review-panel > * { flex: none; }
.slate-review-panel > :first-child { margin-top: auto; }
.slate-review-panel > :last-child { margin-bottom: auto; }
.slate-review-side svg { max-width: 100%; }
.slate-review-math [fill="#000000"] { fill: currentColor; }
.slate-review-side :is(p, ul, ol, pre, blockquote) { margin-block: .65em; }
.slate-review-side :is(ul, ol) { list-style: revert; padding-left: 1.35em; }
.slate-review-side :is(pre, table) { display: block; overflow: auto; }
.slate-review-side a, .slate-review-source a { text-decoration: underline; }
.slate-review-question {
    font-size: clamp(1.55rem, 6.6vw, 2.2rem);
    letter-spacing: -.025em;
    font-weight: 550;
    line-height: 1.32;
    text-wrap: pretty;
}
.slate-review { overflow: hidden; }
.slate-review-panel {
    margin-block: clamp(1rem, 3dvh, 2rem) 1rem;
    padding: clamp(1.2rem, 5vw, 2rem);
    background: var(--base00);
    border: 1px solid color-mix(in srgb, var(--base03) 45%, transparent);
    border-radius: 1.4rem;
    box-shadow: 0 7px 0 -3px var(--base02), 0 14px 0 -7px var(--base03), 0 14px 26px -12px #0003;
    touch-action: pan-y pinch-zoom;
    cursor: pointer;
    transition: transform .22s ease-out;
    -webkit-tap-highlight-color: transparent;
}
.slate-review-panel[data-dragging="true"] { transition: none; }
.slate-review-panel[data-result="again"] { border-color: var(--base08); }
.slate-review-panel[data-result="known"] { border-color: var(--base0B); }
.slate-review-answer { font-size: clamp(1.3rem, 5vw, 1.75rem); line-height: 1.45; }
.slate-review-face {
    font-size: .75rem;
    font-weight: 700;
    letter-spacing: .12em;
    text-transform: uppercase;
    color: var(--base0D);
    margin-bottom: 1rem;
}
.slate-review-hint { text-align: center; font-size: .825rem; padding-top: .6rem; }
@media (prefers-reduced-motion: no-preference) {
    .slate-review-panel[data-face="Question"] { animation: deal .22s ease-out; }
    .slate-review-panel[data-face="Answer"] { animation: flip .28s ease-out; }
    @keyframes deal { from { transform: translateY(12px) scale(.96); opacity: .5; } }
    @keyframes flip { from { transform: perspective(900px) rotateY(-88deg); } }
}
.slate-review-actions { padding-top: .75rem; }
.slate-review button {
    cursor: pointer;
    min-height: 44px;
    padding: .5rem;
    border-radius: .85rem;
    font-weight: 600;
}
.slate-review button[data-primary], .slate-review-grades button {
    width: 100%;
    min-height: 3.5rem;
    background: var(--base0D);
    color: var(--base01);
}
.slate-review button:hover { filter: brightness(1.1); }
.slate-review button:active { transform: scale(.98); }
.slate-review-grades {
    display: grid;
    grid-template-columns: repeat(3, minmax(0, 1fr));
    gap: .6rem;
}
.slate-review-grades button[data-grade="again"] { --grade: var(--base08); }
.slate-review-grades button[data-grade="medium"] { --grade: var(--base0A); }
.slate-review-grades button[data-grade] {
    color: var(--grade);
    background: color-mix(in srgb, var(--grade) 12%, var(--base01));
}
.slate-review-grades button[data-grade="known"] { background: var(--base0B); color: var(--base01); }
.slate-review-menu button[data-primary] { margin-top: 1.5rem; }
#review-card[data-face="Answer"] { touch-action: pinch-zoom; }
#review-card[data-result="medium"] { border-color: var(--base0A); }
.slate-review-hint { display: none; }
@media (pointer: coarse) {
    .slate-review-hint { display: block; }
    .slate-review-grades, .slate-review-flip {
        position: absolute;
        width: 1px;
        height: 1px;
        overflow: hidden;
        clip-path: inset(50%);
    }
    .slate-review :is(.slate-review-grades, .slate-review-flip):focus-within {
        position: static;
        width: auto;
        height: auto;
        clip-path: none;
    }
}
.slate-review-filter {
    display: flex;
    align-items: center;
    gap: .6rem;
    margin-top: 1rem;
    font-size: .875rem;
}
.slate-review-filter select {
    min-width: 0;
    max-width: 100%;
    padding: .3rem .45rem;
    border: 1px solid var(--base03);
    border-radius: .375rem;
    color: inherit;
    background: var(--base00);
}
.slate-review :is(button, a, summary, select):focus-visible {
    outline: 2px solid var(--base0D);
    outline-offset: 3px;
}
.slate-review-source, .slate-review-status {
    margin-top: .9rem;
    font-size: .875rem;
}
.slate-review-menu {
    position: fixed;
    inset: 0;
    z-index: 60;
    overflow: auto;
    background: var(--base00);
    padding: max(1rem, env(safe-area-inset-top)) 1rem max(1rem, env(safe-area-inset-bottom));
}
.slate-review-menu-content { max-width: 32rem; margin-inline: auto; }
.slate-review-menu select { min-height: 44px; font-size: 1rem; }
.slate-review-menu label { display: flex; min-height: 44px; align-items: center; gap: .65rem; }
.slate-review-menu .slate-review-filter { justify-content: space-between; font-size: 1rem; }
.slate-review-menu select { width: 68%; border-radius: .7rem; }
.slate-review-menu input { accent-color: var(--base0D); }
.slate-review-menu input[type=checkbox] { width: 1.25rem; height: 1.25rem; }
.review-speed { margin-block: 1.5rem .8rem; padding: 1rem; background: var(--base01); border-radius: 1rem; }
.review-speed label, .review-speed div { display: flex; justify-content: space-between; }
.review-speed strong { color: var(--base0D); }
.review-speed input { width: 100%; height: 44px; }
.review-speed div, .review-speed p { font-size: .85rem; }
.review-speed p { margin-top: .9rem; line-height: 1.6; }
.slate-review details { max-height: 20dvh; overflow: auto; }
"##;

#[component]
pub fn Review() -> Element {
    let mut deck = use_server_future(review_deck)?;
    let state = deck.read();

    rsx! {
        Base16Theme {}
        main {
            document::Style { {REVIEW_STYLE} }
            section { class: "slate-review",
                match state.as_ref() {
                    Some(Ok(deck)) => rsx! { ReviewCards { deck: deck.clone() } },
                    Some(Err(_)) => rsx! {
                        p { class: "slate-review-status", role: "alert", "Could not load flashcards." }
                        div { class: "slate-review-actions",
                            button { onclick: move |_| deck.restart(), "Try again" }
                        }
                    },
                    None => rsx! {
                        p { class: "slate-review-status", role: "status", "Loading flashcards…" }
                    },
                }
            }
        }
    }
}

#[component]
fn ReviewCards(deck: ReviewDeck) -> Element {
    let mut active = use_signal(ReviewSettings::default);
    let mut draft = use_signal(ReviewSettings::default);
    let mut saving_settings = use_signal(|| false);
    let mut settings_error = use_signal(|| false);
    let prefs = draft();
    let speed = prefs.speed;
    let frequency = ["¼×", "½×", "1×", "2×", "4×"][speed as usize];
    let again = duration_label(prefs.delay(600));
    let medium = duration_label(prefs.delay(86400));
    let next = duration_label(prefs.delay(172800));
    let mut menu = use_signal(|| false);
    let mut history = use_signal(ReviewHistory::default);
    let mut session = use_signal(|| 0);
    let mut cards = use_signal(Vec::new);
    let mut loaded = use_signal(|| false);
    let selected = prefs.group.clone();
    let tags: BTreeSet<_> = deck
        .cards
        .iter()
        .flat_map(|card| card.tags.iter())
        .filter(|tag| !tag.trim().is_empty())
        .cloned()
        .collect();
    let initial_cards = deck.cards.clone();
    let mut load_failed = use_signal(|| false);
    use_future(move || {
        let initial_cards = initial_cards.clone();
        async move {
            match (review_settings().await, review_history().await) {
                (Ok(settings), Ok(saved)) => {
                    cards.set(eligible_cards(&initial_cards, &settings.group, settings.mode, &saved));
                    active.set(settings);
                    history.set(saved);
                    loaded.set(true);
                }
                _ => load_failed.set(true),
            }
        }
    });

    let deck_cards = deck.cards.clone();
    let start = move |_| {
        let settings = active();
        cards.set(eligible_cards(&deck_cards, &settings.group, settings.mode, &history.peek()));
        session += 1;
    };
    let save = move |_| {
        if *saving_settings.peek() {
            return;
        }
        saving_settings.set(true);
        settings_error.set(false);
        let settings = draft();
        let deck_cards = deck.cards.clone();
        spawn(async move {
            match save_review_settings(settings.clone()).await {
                Ok(saved) => {
                    cards.set(eligible_cards(&deck_cards, &settings.group, settings.mode, &saved));
                    history.set(saved);
                    active.set(settings);
                    session += 1;
                    menu.set(false);
                }
                Err(_) => settings_error.set(true),
            }
            saving_settings.set(false);
        });
    };

    rsx! {
        if !deck.skipped_notes.is_empty() {
            details { class: "slate-review-status",
                summary { "Could not load {deck.skipped_notes.len()} note(s)" }
                ul {
                    for note in &deck.skipped_notes {
                        li { "{note}" }
                    }
                }
            }
        }

        header { class: "slate-review-header",
            Link { to: AppRoute::FileViewer { path: TypstFilePath("vault.typ".into()) }, "‹ Notes" }
            button {
                aria_label: "Review settings",
                disabled: !loaded(),
                aria_expanded: menu(),
                onclick: move |_| {
                    draft.set(active());
                    settings_error.set(false);
                    menu.set(true);
                },
                "Settings"
            }
        }

        if menu() {
            div {
                class: "slate-review-menu",
                role: "dialog",
                aria_modal: "true",
                aria_label: "Review settings",
                onkeydown: move |event| {
                    if event.key() == Key::Escape && !saving_settings() { menu.set(false); }
                },
                div { class: "slate-review-menu-content",
                    header { class: "slate-review-header",
                        h2 { class: "slate-review-title", "Review settings" }
                        button { autofocus: true, disabled: saving_settings(), onclick: move |_| menu.set(false), "Cancel" }
                    }
                    label { class: "slate-review-filter",
                        "Group"
                        select {
                            value: "{selected}",
                            disabled: saving_settings(),
                            onchange: move |event| draft.write().group = event.value(),
                            option { value: "", selected: selected.is_empty(), "All groups" }
                            for tag in tags {
                                option { key: "{tag}", value: "{tag}", selected: selected == tag, "{tag}" }
                            }
                        }
                    }
                    label { class: "slate-review-filter",
                        "Mode"
                        select {
                            disabled: saving_settings(),
                            value: match prefs.mode {
                                ReviewMode::All => "all",
                                ReviewMode::Missed => "missed",
                                ReviewMode::Spaced => "spaced",
                            },
                            onchange: move |event| draft.write().mode = match event.value().as_str() {
                                "all" => ReviewMode::All,
                                "missed" => ReviewMode::Missed,
                                _ => ReviewMode::Spaced,
                            },
                            option { value: "all", selected: prefs.mode == ReviewMode::All, "Review all" }
                            option { value: "missed", selected: prefs.mode == ReviewMode::Missed, "Review missed" }
                            option { value: "spaced", selected: prefs.mode == ReviewMode::Spaced, "Spaced repetition" }
                        }
                    }
                    section { class: "review-speed",
                        label { r#for: "repeat-speed", "Repeat frequency" strong { "{frequency}" } }
                        input {
                            id: "repeat-speed", r#type: "range", min: "0", max: "4", step: "1",
                            value: "{speed}", aria_valuetext: "{frequency}", disabled: saving_settings(),
                            oninput: move |event| {
                                if let Ok(value @ 0..=4) = event.value().parse::<u8>() {
                                    draft.write().speed = value;
                                }
                            }
                        }
                        div { span { "Less often" } span { "More often" } }
                        p { aria_live: "polite",
                            "Again in {again} · Medium in {medium}"
                            br {}
                            "Got it starts at {medium}, then {next}, then doubles."
                        }
                        p { "Changes the remaining wait for scheduled cards." }
                    }
                    label {
                        input { r#type: "checkbox", disabled: saving_settings(), checked: prefs.show_source,
                            onchange: move |event| draft.write().show_source = event.checked() }
                        "Show source note"
                    }
                    if settings_error() {
                        p { role: "alert", "Could not save settings. Try again." }
                    }
                    button { "data-primary": "", disabled: saving_settings(), onclick: save,
                        if saving_settings() { "Saving…" } else { "Save and start review" }
                    }
                }
            }
        }

        if !loaded() {
            div { class: "slate-review-panel", role: "status",
                if load_failed() { p { "Could not load your review history." } } else { p { "Loading flashcards…" } }
                a { href: "/review", "Reload" }
            }
        } else {
            if cards.read().is_empty() {
                p { class: "slate-review-status", "No cards in this session." }
                button { onclick: start.clone(), "Check again" }
            } else {
                ReviewSession {
                    key: "{session}",
                    cards: cards(),
                    show_source: active().show_source,
                    history,
                    on_restart: start,
                }
            }
        }
    }
}

fn eligible_cards(
    cards: &[Flashcard],
    group: &str,
    mode: ReviewMode,
    history: &ReviewHistory,
) -> Vec<Flashcard> {
    let time = now();
    cards
        .iter()
        .filter(|card| group.is_empty() || card.tags.iter().any(|tag| tag == group))
        .filter(|card| match mode {
            ReviewMode::All => true,
            ReviewMode::Missed => history.get(&card.id).is_some_and(|entry| entry.missed),
            ReviewMode::Spaced => history.get(&card.id).is_none_or(|entry| entry.due <= time),
        })
        .cloned()
        .collect()
}

// A long answer must reach the bottom before a fresh upward gesture can grade it.
fn answer_scroll() -> (i32, i32) {
    #[cfg(target_arch = "wasm32")]
    if let Some(panel) = web_sys::window().and_then(|w| w.document())
        .and_then(|doc| doc.get_element_by_id("review-card"))
    {
        return (panel.scroll_top(), panel.scroll_height() - panel.client_height());
    }
    (0, 0)
}

fn swipe_grade((dx, dy): (f64, f64)) -> Option<Grade> {
    if dy <= -90.0 {
        return Some(Grade::Medium);
    }
    match dx {
        x if x <= -90.0 => Some(Grade::Known),
        x if x >= 90.0 => Some(Grade::Again),
        _ => None,
    }
}

#[component]
fn ReviewSession(
    cards: Vec<Flashcard>,
    show_source: bool,
    mut history: Signal<ReviewHistory>,
    on_restart: EventHandler<MouseEvent>,
) -> Element {
    let total = cards.len();
    let mut queue = use_signal(|| session_queue(total));
    let mut saving = use_signal(|| false);
    let mut save_failed = use_signal(|| false);
    let mut revealed = use_signal(|| false);
    let mut origin = use_signal(|| None::<(f64, f64, i32, i32)>);
    let mut drag = use_signal(|| (0.0_f64, 0.0_f64));
    let (offset, forward) = drag();
    let tilt = offset / 24.0;
    let result = swipe_grade(drag());
    let face = if revealed() { "Answer" } else { "Question" };
    let card_index = queue.read().front().copied();
    let completed = total - queue.read().len();

    rsx! {
        p { class: "slate-review-count", role: "status", "{completed} / {total} reviewed" }
        progress { class: "slate-review-progress", aria_label: "Review progress", value: "{completed}", max: "{total}" }

        if save_failed() {
            p { role: "alert", "Grade not saved. Check your connection and grade this card again." }
        }
        if let Some(index) = card_index {
            {
                let card = &cards[index];
                let source = card.source.display();
                let id = card.id.clone();
                let grade_card = move |grade| {
                    if *saving.peek() {
                        return;
                    }
                    saving.set(true);
                    save_failed.set(false);
                    let id = id.clone();
                    spawn(async move {
                        match grade_review(id.clone(), grade).await {
                            Ok(entry) => {
                                history.write().insert(id, entry);
                                queue.write().pop_front();
                                revealed.set(false);
                            }
                            Err(_) => save_failed.set(true),
                        }
                        saving.set(false);
                    });
                };
                let mut swipe = grade_card.clone();
                rsx! {
                    div {
                        id: "review-card", class: "slate-review-panel", key: "{index}-{face}",
                        "data-face": face,
                        "data-dragging": offset != 0.0 || forward != 0.0,
                        "data-result": match result {
                            Some(Grade::Again) => "again",
                            Some(Grade::Medium) => "medium",
                            Some(Grade::Known) => "known",
                            _ => "",
                        },
                        transform: "translate({offset}px, {forward}px) rotate({tilt}deg)",
                        onclick: move |_| { if !saving() { revealed.toggle(); } },
                        ontouchstart: move |event| {
                            drag.set((0.0, 0.0));
                            origin.set(match event.touches().as_slice() {
                                [touch] if revealed() && !saving() => {
                                    let point = touch.client_coordinates();
                                    let (top, bottom) = answer_scroll();
                                    Some((point.x, point.y, top, bottom))
                                }
                                _ => None,
                            });
                        },
                        ontouchmove: move |event| {
                            if let (Some((x, y, top, bottom)), [touch]) = (origin(), event.touches().as_slice()) {
                                let point = touch.client_coordinates();
                                let dx = point.x - x;
                                let dy = point.y - y;
                                if dy.abs() > dx.abs() {
                                    if dy > 0.0 || top + 1 < bottom {
                                        #[cfg(target_arch = "wasm32")]
                                        if let Some(panel) = web_sys::window().and_then(|w| w.document())
                                            .and_then(|doc| doc.get_element_by_id("review-card"))
                                        {
                                            panel.set_scroll_top((top - dy as i32).max(0));
                                        }
                                        drag.set((0.0, 0.0));
                                    } else {
                                        drag.set((0.0, dy));
                                    }
                                } else {
                                    drag.set((dx, 0.0));
                                }
                            }
                        },
                        ontouchcancel: move |_| {
                            origin.set(None);
                            drag.set((0.0, 0.0));
                        },
                        ontouchend: move |_| {
                            let grade = swipe_grade(drag());
                            origin.set(None);
                            drag.set((0.0, 0.0));
                            if let Some(grade) = grade {
                                swipe(grade);
                            }
                        },
                        div { class: "slate-review-face", "{face}" }
                        if revealed() {
                            div { class: "slate-review-side slate-review-answer", aria_live: "polite",
                                dangerous_inner_html: "{card.answer_html}"
                            }
                        } else {
                            div { class: "slate-review-side slate-review-question",
                                dangerous_inner_html: "{card.question_html}"
                            }
                        }
                        if show_source {
                            p { class: "slate-review-source", onclick: move |event| event.stop_propagation(),
                                Link { to: AppRoute::FileViewer { path: card.source.clone() }, "{source}" }
                            }
                        }
                    }
                    if revealed() {
                        p { class: "slate-review-hint",
                            match result {
                                Some(Grade::Again) => "Release for Again",
                                Some(Grade::Known) => "Release for Got it",
                                Some(Grade::Medium) => "Release for Medium",
                                _ => "← Got it   ·   ↑ Medium   ·   Again →",
                            }
                        }
                        div { class: "slate-review-actions slate-review-grades",
                            for (color, label, grade) in [
                                ("again", "Again", Grade::Again),
                                ("medium", "Medium", Grade::Medium),
                                ("known", "Got it", Grade::Known),
                            ] {
                                button {
                                    key: "{color}",
                                    "data-grade": "{color}",
                                    disabled: saving(),
                                    onclick: {
                                        let mut grade_card = grade_card.clone();
                                        move |_| grade_card(grade)
                                    },
                                    "{label}"
                                }
                            }
                        }
                    } else {
                        p { class: "slate-review-hint", "Tap to flip" }
                        div { class: "slate-review-actions slate-review-flip",
                            button {
                                "data-primary": "",
                                onclick: move |_| revealed.set(true),
                                "Flip card"
                            }
                        }
                    }

                }
            }
        } else {
            div { class: "slate-review-panel",
                p { "Review complete." }
                div { class: "slate-review-actions",
                    button {
                        "data-primary": "",
                        onclick: move |event| on_restart.call(event),
                        "Start again"
                    }
                }
            }
        }
    }
}
