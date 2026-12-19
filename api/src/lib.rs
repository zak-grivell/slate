use dioxus::{
    fullstack::{CborEncoding, JsonEncoding, Streaming, WebSocketOptions, Websocket},
    prelude::*,
};
use slate_shared::{ClientEvent, ReviewDeck, ServerEvent, TypstFileMetaData, TypstFilePath};
// use slate_server::{ClientEvent, ServerEvent};

#[server]
pub async fn file_list() -> ServerFnResult<Streaming<TypstFileMetaData, JsonEncoding>> {
    slate_server::files_stream().await
}

#[server]
pub async fn get_colors() -> ServerFnResult<Vec<String>> {
    slate_server::get_colors().await
}

#[server]
pub async fn review_deck() -> ServerFnResult<ReviewDeck> {
    slate_server::review_deck().await
}

// #[server]
// pub async fn render(path: PathBuf) -> ServerFnResult<String> {
//     slate_server::render(path).await
// }

#[get("/ws?path")]
pub async fn file_watcher(
    path: Option<TypstFilePath>,
    options: WebSocketOptions,
) -> ServerFnResult<Websocket<ClientEvent, ServerEvent, CborEncoding>> {
    println!("file stuff");
    slate_server::file_watcher(path, options).await
}

#[server]
pub async fn review_history() -> ServerFnResult<slate_shared::ReviewHistory> {
    slate_server::reviews::history().await
}

#[server]
pub async fn grade_review(
    id: String,
    grade: slate_shared::Grade,
) -> ServerFnResult<slate_shared::CardHistory> {
    slate_server::reviews::grade(id, grade).await
}

#[server]
pub async fn review_settings() -> ServerFnResult<slate_shared::ReviewSettings> {
    slate_server::reviews::settings().await
}

#[server]
pub async fn save_review_settings(
    settings: slate_shared::ReviewSettings,
) -> ServerFnResult<slate_shared::ReviewHistory> {
    slate_server::reviews::save_settings(settings).await
}
