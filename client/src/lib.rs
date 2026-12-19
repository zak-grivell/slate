use dioxus::prelude::*;

mod file_viewer;
mod messages;
mod picker;
mod review;
mod route_path;
mod theme;

use file_viewer::FileViewer;
use file_viewer::Follow;
use messages::use_messenger;
use review::Review;
use slate_shared::TypstFilePath;

#[component]
fn KeyboardShortcutManager(children: Element) -> Element {
    let mut messenger = use_messenger::<Event<KeyboardData>>();

    rsx! {
        div {
            tabindex: 0,
            onkeydown: move |event| {
                messenger.send(event);
            },
            {children}
        }
    }
}

#[derive(Clone, Debug, PartialEq, Routable)]
pub enum AppRoute {
    #[redirect("/", || AppRoute::Follow {})]
    #[route("/follow")]
    Follow {},
    #[route("/file/:..path")]
    FileViewer { path: TypstFilePath },
    #[route("/review")]
    Review {},
}

#[component]
pub fn App() -> Element {
    rsx! {
        KeyboardShortcutManager { Router::<AppRoute> {
        } }
    }
}
