use dioxus::prelude::*;
use nucleo_matcher::{
    Config, Matcher, Utf32String,
    pattern::{CaseMatching, Normalization, Pattern},
};
use slate_api::file_list;
use slate_shared::TypstFileMetaData;
use std::cmp::Reverse;

use crate::{AppRoute, messages::use_receiver};

#[derive(Clone, Eq, PartialEq)]
struct SearchFile {
    data: TypstFileMetaData,
    path: String,
    path_utf32: Utf32String,
}

impl SearchFile {
    fn new(data: TypstFileMetaData) -> Self {
        let path = data.path.display();
        let path_utf32 = Utf32String::from(path.as_str());

        Self {
            data,
            path,
            path_utf32,
        }
    }
}

fn use_files(hidden: Signal<bool>) -> Signal<Vec<SearchFile>> {
    let mut files = use_signal(Vec::<SearchFile>::new);

    let mut started = use_signal(|| false);
    use_effect(move || {
        if hidden() || *started.peek() {
            return;
        }
        started.set(true);
        spawn(async move {
            match file_list().await {
                Ok(mut stream) => {
                    while let Some(chunk) = stream.next().await {
                        match chunk {
                            Ok(file) => {
                                files.write().push(SearchFile::new(file));
                            }
                            Err(err) => {
                                eprintln!("failed to read file chunk: {err}");
                            }
                        }
                    }
                }
                Err(err) => {
                    eprintln!("failed to list files: {err}");
                }
            }
        });
    });

    files
}

fn search_files(files: &[SearchFile], search: &str) -> Vec<TypstFileMetaData> {
    let search = search.trim();

    if search.is_empty() {
        return files
            .iter()
            .take(20)
            .map(|file| file.data.clone())
            .collect();
    }

    let mut matcher = Matcher::new(Config::DEFAULT.match_paths());

    let pattern = Pattern::parse(search, CaseMatching::Ignore, Normalization::Smart);

    let mut scored = files
        .iter()
        .filter_map(|file| {
            pattern
                .score(file.path_utf32.slice(..), &mut matcher)
                .map(|score| (score, file))
        })
        .collect::<Vec<_>>();

    scored.sort_by_key(|(score, _)| Reverse(*score));

    scored
        .into_iter()
        .take(20)
        .map(|(_, file)| file.data.clone())
        .collect()
}

#[component]
pub fn Picker() -> Element {
    let mut hidden = use_signal(|| true);
    let mut search_term = use_signal(String::new);
    let files = use_files(hidden);

    let matched_files = use_memo(move || search_files(&files.read(), &search_term.read()));
    let nav = use_navigator();
    let mut selected = use_signal(|| 0);
    use_receiver::<Event<KeyboardData>, _>(move |event: Event<KeyboardData>| match event.key() {
        Key::Escape => hidden.set(true),
        Key::Character(c) if c == "f" && event.modifiers().is_empty() => hidden.set(false),
        _ => {}
    });

    rsx! {
        button { aria_expanded: !hidden(), onclick: move |_| hidden.set(false),
            svg { width: "17", height: "17", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2",
                circle { cx: "10", cy: "10", r: "7" }
                path { d: "M15 15L22 22" }
            }
            "Search notes"
         }
        if !hidden() {
            div {
                role: "dialog", class: "note-search",
                aria_modal: "true",
                aria_label: "Search notes",
                onclick: move |_| hidden.set(true),
                div {
                    onclick: move |event| event.stop_propagation(),
                    button { onclick: move |_| hidden.set(true), "Close" },
                    input {
                        value: "{search_term}",
                        placeholder: "Search files",
                        r#type: "search",
                        aria_label: "Search files",
                        autofocus: true,
                        oninput: move |e| {
                            search_term.set(e.value());
                            selected.set(0);
                        },
                        onmounted: move |event| async move {
                            let _ = event.data().set_focus(true).await;
                        },
                        onkeydown: move |e: Event<KeyboardData>| {
                            if e.key() != Key::Escape {
                                e.stop_propagation();
                            }
                            match e.key() {
                                Key::Enter => {
                                    let Some(selection) = matched_files().get(selected()).cloned() else {
                                        return
                                    };

                                    nav.push(AppRoute::FileViewer { path: selection.path });
                                    hidden.set(true);
                                }
                                Key::ArrowUp => {
                                    let files = matched_files();
                                    if !files.is_empty() {
                                        selected.set((selected() + files.len() - 1) % files.len());
                                    }
                                }
                                Key::ArrowDown => {
                                    let files = matched_files();
                                    if !files.is_empty() {
                                        selected.set((selected() + 1) % files.len());
                                    }
                                }
                                _ => {}
                            }
                        },
                    }

                    if matched_files.read().is_empty() {
                        p { "No matching notes." }
                    }
                    ul {
                        for (i, file) in matched_files.read().iter().enumerate() {
                            li { key: "{file.path.display()}",
                                Link {
                                    class: if i == selected() { "selected" } else { "" },
                                    to: AppRoute::FileViewer { path: file.path.clone() },
                                    onclick: move |_| hidden.set(true),
                                    "{file.path.display()}"
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}
