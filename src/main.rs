mod archive;
mod assets;
mod diagnostics;
mod drafts;
mod final_round;
mod game;
mod lobby;
mod pack;

use axum::{
    Router, middleware,
    routing::{delete, get, post},
};
use serde_json::json;
use std::{net::SocketAddr, path::PathBuf};
use tower_http::services::{ServeDir, ServeFile};

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let addr: SocketAddr = std::env::var("SELFGAME_BIND")
        .unwrap_or_else(|_| "0.0.0.0:8080".into())
        .parse()?;
    let data = PathBuf::from(std::env::var("SELFGAME_DATA").unwrap_or_else(|_| "data".into()));
    tokio::fs::create_dir_all(&data).await?;
    let log = diagnostics::Logger::new(data.join("server.jsonl"));
    log.event("server.starting", json!({"bind":addr}));
    let result = serve(addr, data, log.clone()).await;
    log.event("server.stopped", json!({"success":result.is_ok()}));
    log.flush().await;
    result
}

async fn serve(
    addr: SocketAddr,
    data: PathBuf,
    log: diagnostics::Logger,
) -> Result<(), Box<dyn std::error::Error>> {
    let database = data.join("selfgame.sqlite3");
    let photos = data.join("photos");
    tokio::task::spawn_blocking(move || -> Result<(), String> {
        std::fs::create_dir_all(&data).map_err(|err| err.to_string())?;
        std::fs::create_dir_all(data.join("photos")).map_err(|err| err.to_string())?;
        let mut db = rusqlite::Connection::open(data.join("selfgame.sqlite3"))
            .map_err(|err| err.to_string())?;
        db.pragma_update(None, "journal_mode", "WAL")
            .map_err(|err| err.to_string())?;
        let tx = db.transaction().map_err(|err| err.to_string())?;
        tx.execute_batch(include_str!("../migrations/001.sql"))
            .map_err(|err| err.to_string())?;
        let version: u32 = tx
            .query_row("SELECT max(version) FROM schema_migrations", [], |row| {
                row.get(0)
            })
            .map_err(|err| err.to_string())?;
        if version < 2 {
            tx.execute_batch(include_str!("../migrations/002.sql"))
                .map_err(|err| err.to_string())?;
        }
        if version < 3 {
            tx.execute_batch(include_str!("../migrations/003.sql"))
                .map_err(|err| err.to_string())?;
        }
        tx.commit().map_err(|err| err.to_string())
    })
    .await??;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let port = listener.local_addr()?.port();
    let (state, secret) = lobby::Lobby::new(photos.clone(), log.clone());
    log.event(
        "server.listening",
        json!({"address":listener.local_addr()?}),
    );
    let browser_ip = if addr.ip().is_unspecified() {
        "127.0.0.1".into()
    } else {
        addr.ip().to_string()
    };
    println!(
        "Ведущий: http://{}/#host={secret}",
        SocketAddr::new(browser_ip.parse()?, port)
    );
    println!("Укажите LAN-адрес компьютера в ссылке приглашения для телефона.");
    tokio::spawn(state.clone().run_clock());
    let app = Router::new()
        .route("/api/v1/host/session", post(lobby::host_session))
        .route("/api/v1/host/home", get(lobby::home))
        .route("/api/v1/host/name", post(lobby::rename_host))
        .route("/api/v1/rooms", post(lobby::load_pack))
        .route("/api/v1/rooms/import/{id}", delete(lobby::cancel_import))
        .route("/api/v1/rooms/{room}/invitation", get(lobby::invitation))
        .route("/api/v1/rooms/{room}/join", post(lobby::join))
        .route("/api/v1/rooms/{room}/recover", post(lobby::recover))
        .route(
            "/api/v1/rooms/{room}/recover/name",
            post(lobby::recover_by_name),
        )
        .route(
            "/api/v1/rooms/{room}/recover/{request}",
            post(lobby::recovery_result),
        )
        .route(
            "/api/v1/rooms/{room}/recover/{request}/decision",
            post(lobby::decide_recovery),
        )
        .route(
            "/api/v1/rooms/{room}/players/{player}",
            delete(lobby::remove_player),
        )
        .route("/api/v1/rooms/{room}/state", get(lobby::snapshot))
        .route("/api/v1/rooms/{room}/reset", post(lobby::reset_game))
        .route("/api/v1/rooms/{room}/display", post(lobby::display_link))
        .route(
            "/api/v1/rooms/{room}/display/session",
            post(lobby::display_session),
        )
        .route("/api/v1/rooms/{room}/journal", get(lobby::journal))
        .route("/api/v1/rooms/{room}/media/{id}", get(lobby::media))
        .route("/api/v1/rooms/{room}/check", post(lobby::check_pack))
        .route("/api/v1/rooms/{room}/live", get(lobby::live))
        .fallback_service(ServeDir::new("web/dist").fallback(ServeFile::new("web/dist/index.html")))
        .with_state(state.clone())
        .merge(drafts::routes(state, database, photos))
        .layer(middleware::from_fn_with_state(
            log.clone(),
            diagnostics::request,
        ));
    axum::serve(listener, app)
        .with_graceful_shutdown(async move {
            let signal = shutdown_signal().await;
            log.event("server.shutdown_requested", json!({"signal":signal}));
        })
        .await?;
    Ok(())
}

async fn shutdown_signal() -> &'static str {
    #[cfg(unix)]
    if let Ok(mut terminate) =
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
    {
        return tokio::select! {
            _ = tokio::signal::ctrl_c() => "interrupt",
            _ = terminate.recv() => "terminate",
        };
    }
    let _ = tokio::signal::ctrl_c().await;
    "interrupt"
}
