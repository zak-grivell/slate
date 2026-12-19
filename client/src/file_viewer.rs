use crate::AppRoute;
use crate::picker::Picker;
use crate::theme::Base16Theme;
use dioxus::fullstack::{WebSocketOptions, use_websocket};
use dioxus::prelude::*;
use slate_api::file_watcher;
use slate_shared::{ClientEvent, ServerEvent, TypstFilePath};

#[component]
fn RenderedDoccument(path: Option<TypstFilePath>) -> Element {
    let is_index = path.as_ref().is_some_and(|p| p.display().ends_with("vault.typ"));
    let initial_path = path.clone();
    let mut socket =
        use_websocket(move || file_watcher(initial_path.clone(), WebSocketOptions::new()));

    let mut content: Signal<ServerFnResult<String>> =
        use_signal(|| Ok(String::from("<h2>Loading</h2>")));

    use_effect(use_reactive((&path,), move |(path,)| {
        spawn(async move {
            let event = match path {
                Some(path) => ClientEvent::FileMoved(path),
                None => ClientEvent::Follow,
            };
            if let Err(err) = socket.send(event).await {
                eprintln!("failed to notify server of route change: {err}");
            }
        });
    }));

    use_future(move || async move {
        while let Ok(msg) = socket.recv().await {
            match msg {
                ServerEvent::FileUpdate(res) => content.set(res),
                ServerEvent::FileFocused(_) => {}
            }
        }
    });

    rsx! {
        match &*content.read() {
            Ok(html) => rsx! {
                div { class: if is_index { "note-body note-index" } else { "note-body" }, dangerous_inner_html: "{html}" }
            },
            Err(err) => rsx! {
                div {
                    h2 { class: "font-bold", "Error rendering document" }
                    p { "{err.to_string()}" }
                }
            },
        }
    }
}

#[component]
pub fn FileViewer(path: TypstFilePath) -> Element {
    rsx! { Viewer { path: Some(path) } }
}

#[component]
pub fn Follow() -> Element {
    rsx! { Viewer { path: None } }
}

#[component]
fn Viewer(path: Option<TypstFilePath>) -> Element {
    let nav = use_navigator();
    crate::messages::use_receiver::<Event<KeyboardData>, _>(move |event| match event.key() {
        Key::Character(key) if key == "m" => {
            nav.push(AppRoute::Follow {});
        }
        Key::Character(key) if key == "r" && event.modifiers().is_empty() => {
            nav.push(AppRoute::Review {});
        }
        _ => {}
    });
    rsx! {
        NotePage {
            nav { class: "slate-note-navigation", aria_label: "Notes",
                button {
                    onclick: move |_| {
                        #[cfg(target_arch = "wasm32")]
                        let can_go_back = web_sys::window()
                            .and_then(|window| window.history().ok())
                            .and_then(|history| history.length().ok())
                            .is_some_and(|length| length > 1);
                        #[cfg(not(target_arch = "wasm32"))]
                        let can_go_back = nav.can_go_back();
                        if can_go_back {
                            nav.go_back();
                        } else {
                            nav.push(AppRoute::FileViewer { path: TypstFilePath("vault.typ".into()) });
                        }
                    },
                    "‹ Back"
                }
                Picker {}
                Link { to: AppRoute::Review {}, title: "Review flashcards (R)", "Review" }
            }
            RenderedDoccument { path }
        }
    }
}

#[component]
pub(crate) fn NotePage(children: Element) -> Element {
    rsx! {
        Base16Theme {}
        document::Style { {include_str!("notes.css")} }
        main {
            class: "slate-page",
            tabindex: -1,
            onmounted: move |event| async move {
                let _ = event.data().set_focus(true).await;
            },
            article { {children} }
        }
    }
}
