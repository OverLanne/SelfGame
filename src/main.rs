mod archive;
mod assets;
mod diagnostics;
mod drafts;
mod final_round;
mod game;
mod live_store;
mod lobby;
mod media_compaction;
mod pack;

use axum::{
    Router,
    extract::{MatchedPath, Request},
    http::{Method, StatusCode, header},
    middleware,
    response::{IntoResponse, Response},
    routing::{delete, get, post},
    serve::ListenerExt,
};
use serde_json::json;
use std::{net::SocketAddr, path::PathBuf, time::Duration};
use tower_http::services::{ServeDir, ServeFile};

type ServerError = Box<dyn std::error::Error + Send + Sync>;

fn main() -> Result<(), ServerError> {
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()?;
    let result = runtime.block_on(run());
    runtime.shutdown_timeout(Duration::from_secs(2));
    result
}

async fn run() -> Result<(), ServerError> {
    let addr: SocketAddr = std::env::var("SELFGAME_BIND")
        .unwrap_or_else(|_| "0.0.0.0:8080".into())
        .parse()?;
    let data = PathBuf::from(std::env::var("SELFGAME_DATA").unwrap_or_else(|_| "data".into()));
    tokio::fs::create_dir_all(&data).await?;
    let log = diagnostics::Logger::new(data.join("server.jsonl"));
    log.event("server.starting", json!({"bind":addr}));
    let result = serve(addr, data, log.clone()).await;
    log.event("server.stopped", json!({"success":result.is_ok()}));
    let _ = tokio::time::timeout(Duration::from_secs(1), log.flush()).await;
    result
}

async fn serve(
    addr: SocketAddr,
    data: PathBuf,
    log: diagnostics::Logger,
) -> Result<(), ServerError> {
    let database = data.join("selfgame.sqlite3");
    let photos = data.join("photos");
    let (storage, saved) = tokio::task::spawn_blocking(move || -> Result<_, ServerError> {
        std::fs::create_dir_all(&data).map_err(|err| err.to_string())?;
        std::fs::create_dir_all(data.join("photos")).map_err(|err| err.to_string())?;
        let live = live_store::LiveStore::open(&data)?;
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
        if version < 4 {
            tx.execute_batch(include_str!("../migrations/004.sql"))?;
        }
        if version < 5 {
            tx.execute_batch(include_str!("../migrations/005.sql"))?;
        }
        tx.commit()?;
        Ok(live)
    })
    .await??;
    let listener = tokio::net::TcpListener::bind(addr).await?;
    let port = listener.local_addr()?.port();
    let restored = saved.is_some();
    let (state, secret) = lobby::Lobby::new(photos.clone(), log.clone(), storage, saved)?;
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
    println!("Ссылка для телефона появится в лобби ведущего.");
    if restored {
        println!("Комната восстановлена. Ведущий продолжает активную партию вручную.");
    }
    tokio::spawn(state.clone().run_clock());
    let app = Router::new()
        .route("/api/v1/host/session", post(lobby::host_session))
        .route("/api/v1/host/home", get(lobby::home))
        .route("/api/v1/host/network", get(move |axum::extract::State(state): axum::extract::State<lobby::Lobby>, headers: axum::http::HeaderMap| async move {
            state.verify_host(&headers).await?;
            let ip = if addr.ip().is_unspecified() {
                // Ask for the link-local multicast route so a default VPN route does not mask Wi-Fi. No packet is transmitted.
                std::net::UdpSocket::bind("0.0.0.0:0").ok().and_then(|socket| {
                    socket.connect("224.0.0.1:9").ok()?;
                    Some(socket.local_addr().ok()?.ip())
                })
            } else { Some(addr.ip()) };
            Ok::<_, lobby::ApiError>(axum::Json(json!({"origin":ip.filter(|ip| !ip.is_loopback() && !ip.is_unspecified()).map(|ip| format!("http://{}", SocketAddr::new(ip, port)))})))
        }))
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
        .route("/api/v1/rooms/{room}", delete(lobby::close_lobby))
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
        .merge(drafts::routes(state.clone(), database, photos))
        .layer(middleware::from_fn(api_deadline))
        .layer(middleware::from_fn_with_state(
            log.clone(),
            diagnostics::request,
        ));
    let (shutdown, stopping) = tokio::sync::oneshot::channel();
    let connection_log = log.clone();
    let listener = listener.tap_io(move |stream| {
        connection_log.event("tcp.accept", json!({"peer":stream.peer_addr().ok()}));
        if let Err(error) = stream.set_nodelay(true) {
            eprintln!("Не удалось включить TCP_NODELAY: {error}");
        }
    });
    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async {
        let _ = stopping.await;
    })
    .into_future();
    tokio::pin!(server);
    tokio::select! {
        result = &mut server => result?,
        signal = shutdown_signal() => {
            log.event("server.shutdown_requested", json!({"signal":signal}));
            state.begin_shutdown();
            let _ = shutdown.send(());
            let drain = async {
                let (result, ()) = tokio::join!(server, state.wait_for_sockets());
                result?;
                if state.checkpoint_on_shutdown().await.is_err() {
                    log.event("server.shutdown_checkpoint_failed", json!({}));
                }
                Ok::<(), std::io::Error>(())
            };
            match tokio::time::timeout(std::time::Duration::from_secs(7), drain).await {
                Ok(result) => result?,
                Err(_) => log.event("server.shutdown_timeout", json!({"timeoutMs":7000})),
            }
        }
    }
    Ok(())
}

async fn api_deadline(request: Request, next: middleware::Next) -> Response {
    if !request.uri().path().starts_with("/api/v1/") {
        return next.run(request).await;
    }
    let route = request
        .extensions()
        .get::<MatchedPath>()
        .map(MatchedPath::as_str);
    let limit = match (request.method(), route) {
        (
            &Method::POST,
            Some("/api/v1/rooms" | "/api/v1/drafts/import" | "/api/v1/drafts/{id}/assets"),
        ) => 18 * 60,
        (
            &Method::POST,
            Some(
                "/api/v1/rooms/{room}/check"
                | "/api/v1/drafts/{id}/exports"
                | "/api/v1/drafts/{id}/play",
            ),
        ) => 135,
        _ => 8,
    };
    let mut response =
        match tokio::time::timeout(Duration::from_secs(limit), next.run(request)).await {
            Ok(response) => response,
            Err(_) => {
                lobby::ApiError::new(StatusCode::GATEWAY_TIMEOUT, "REQUEST_TIMEOUT").into_response()
            }
        };
    response
        .headers_mut()
        .entry(header::CACHE_CONTROL)
        .or_insert(header::HeaderValue::from_static("private, no-store"));
    response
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
