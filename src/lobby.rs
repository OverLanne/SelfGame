use crate::diagnostics::{self, Logger};
use crate::{
    archive, assets,
    game::{Board, Command, Game},
};
use axum::{
    Json,
    extract::{
        Path, Query, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use tokio::sync::watch;
use uuid::Uuid;

#[derive(Clone)]
pub struct Lobby {
    log: Logger,
    inner: Arc<Mutex<Room>>,
    changes: watch::Sender<u64>,
    photos: PathBuf,
    photo_workers: Arc<tokio::sync::Semaphore>,
    pack_import: Arc<tokio::sync::Semaphore>,
}

struct Room {
    id: String,
    startup_secret: Option<String>,
    host_session: Option<String>,
    host_name: String,
    host_connections: usize,
    player_connections: HashMap<String, usize>,
    game: Option<Game>,
    pack_name: Option<String>,
    pack_photos: HashMap<String, Vec<String>>,
    seats: HashMap<String, Player>,
    revision: u64,
    receipts: HashMap<(String, String), u64>,
    receipt_order: std::collections::VecDeque<(String, String)>,
}

impl Room {
    fn check_offline_recipient(&mut self, now: Instant) {
        let Room { game, seats, .. } = self;
        if let Some(game) = game {
            game.pause_if_recipient_offline(now, |id| {
                seats.values().any(|p| p.id == id && p.connected)
            });
        }
    }
}

#[derive(Clone, Serialize)]
struct Player {
    id: String,
    name: String,
    seat: usize,
    connected: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Snapshot {
    room_id: String,
    host_name: String,
    phase: &'static str,
    revision: u64,
    role: &'static str,
    player_id: Option<String>,
    game: Option<serde_json::Value>,
    pack_name: Option<String>,
    players: Vec<Player>,
}

#[derive(Debug)]
pub struct ApiError(StatusCode, &'static str);

impl ApiError {
    pub fn new(status: StatusCode, code: &'static str) -> Self {
        Self(status, code)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        let mut response =
            (self.0, Json(serde_json::json!({"error": {"code": self.1}}))).into_response();
        response.extensions_mut().insert(self.1);
        response
    }
}

fn unauthorized() -> ApiError {
    ApiError(StatusCode::UNAUTHORIZED, "SESSION_REQUIRED")
}
fn room_missing() -> ApiError {
    ApiError(StatusCode::NOT_FOUND, "ROOM_NOT_FOUND")
}
fn token() -> String {
    Uuid::new_v4().simple().to_string()
}

impl Lobby {
    pub fn new(photos: PathBuf, log: Logger) -> (Self, String) {
        let secret = token();
        (
            Self {
                log,
                inner: Arc::new(Mutex::new(Room {
                    id: token(),
                    startup_secret: Some(secret.clone()),
                    host_session: None,
                    host_name: "Ведущий".into(),
                    host_connections: 0,
                    player_connections: HashMap::new(),
                    game: None,
                    pack_name: None,
                    pack_photos: HashMap::new(),
                    seats: HashMap::new(),
                    revision: 0,
                    receipts: HashMap::new(),
                    receipt_order: std::collections::VecDeque::new(),
                })),
                changes: watch::channel(0).0,
                photos,
                photo_workers: Arc::new(tokio::sync::Semaphore::new(4)),
                pack_import: Arc::new(tokio::sync::Semaphore::new(1)),
            },
            secret,
        )
    }

    fn view(&self, id: &str, session: &Session) -> Result<Snapshot, ApiError> {
        let room = self.inner.lock().unwrap();
        if room.id != id {
            return Err(room_missing());
        }
        let (role, player_id) = match session {
            Session::Host(key) if room.host_session.as_ref() == Some(key) => ("host", None),
            Session::Player(key) => (
                "player",
                Some(room.seats.get(key).ok_or_else(unauthorized)?.id.clone()),
            ),
            _ => return Err(unauthorized()),
        };
        let mut players: Vec<_> = room.seats.values().cloned().collect();
        players.sort_by_key(|player| player.seat);
        Ok(Snapshot {
            room_id: room.id.clone(),
            host_name: room.host_name.clone(),
            phase: "lobby",
            revision: room.revision,
            role,
            game: room
                .game
                .as_ref()
                .map(|game| game.view(role == "host", player_id.as_deref(), Instant::now())),
            pack_name: room.pack_name.clone(),
            player_id,
            players,
        })
    }

    fn socket_presence(&self, session: &Session, online: bool) {
        let mut room = self.inner.lock().unwrap();
        let changed = match session {
            Session::Host(_) => {
                if online {
                    room.host_connections += 1;
                    false
                } else {
                    room.host_connections -= 1;
                    room.host_connections == 0
                        && room
                            .game
                            .as_mut()
                            .is_some_and(|game| game.pause_for_host_disconnect(Instant::now()))
                }
            }
            Session::Player(key) => {
                let count = room.player_connections.entry(key.clone()).or_default();
                let was_online = *count > 0;
                if online {
                    *count += 1;
                } else {
                    *count -= 1;
                }
                let is_online = *count > 0;
                if let Some(player) = room.seats.get_mut(key) {
                    player.connected = is_online;
                }
                if !is_online {
                    room.check_offline_recipient(Instant::now());
                }
                was_online != is_online
            }
        };
        if changed {
            room.revision += 1;
            self.changes.send_replace(room.revision);
        }
    }

    pub async fn run_clock(self) {
        let mut clock = tokio::time::interval(Duration::from_millis(50));
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            clock.tick().await;
            let mut room = self.inner.lock().unwrap();
            let now = Instant::now();
            if room.game.as_mut().is_some_and(|game| game.tick(now)) {
                room.check_offline_recipient(now);
                room.revision += 1;
                self.changes.send_replace(room.revision);
            }
        }
    }

    fn command(&self, session: &Session, command: Command) -> Result<u64, &'static str> {
        let mut room = self.inner.lock().unwrap();
        let (host, player) = match session {
            Session::Host(key) if room.host_session.as_ref() == Some(key) => (true, None),
            Session::Player(key) => (
                false,
                Some(room.seats.get(key).ok_or("SESSION_REQUIRED")?.id.clone()),
            ),
            _ => return Err("SESSION_REQUIRED"),
        };
        let mut players = room.seats.values().collect::<Vec<_>>();
        players.sort_by_key(|p| p.seat);
        let players = players
            .into_iter()
            .map(|p| p.id.clone())
            .collect::<Vec<_>>();
        if command.id.is_empty() || command.id.len() > 80 {
            return Err("INVALID_COMMAND");
        }
        let key = (player.clone().unwrap_or_default(), command.id.clone());
        if let Some(revision) = room.receipts.get(&key) {
            return Ok(*revision);
        }
        let game = room.game.as_mut().ok_or("COMMAND_UNAVAILABLE")?;
        let now = Instant::now();
        let advanced = game.tick(now);
        let result = game.apply(command, host, player.as_deref(), &players, now);
        if advanced || matches!(result, Ok(true)) {
            room.check_offline_recipient(now);
            room.revision += 1;
            self.changes.send_replace(room.revision);
        }
        result.map(|_| {
            let revision = room.revision;
            if room.receipt_order.len() == 4096
                && let Some(oldest) = room.receipt_order.pop_front()
            {
                room.receipts.remove(&oldest);
            }
            room.receipt_order.push_back(key.clone());
            room.receipts.insert(key, revision);
            revision
        })
    }

    pub fn verify_host(&self, headers: &HeaderMap) -> Result<(), ApiError> {
        check_origin(headers)?;
        let session = cookie(headers, "sg_host").ok_or_else(unauthorized)?;
        if self.inner.lock().unwrap().host_session.as_deref() != Some(session) {
            return Err(unauthorized());
        }
        Ok(())
    }
}

enum Session {
    Host(String),
    Player(String),
}

fn cookie<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers
        .get(header::COOKIE)?
        .to_str()
        .ok()?
        .split(';')
        .find_map(|entry| {
            let (key, value) = entry.trim().split_once('=')?;
            (key == name).then_some(value)
        })
}

fn set_cookie(name: &str, key: &str, path: &str) -> [(header::HeaderName, String); 1] {
    [(
        header::SET_COOKIE,
        format!("{name}={key}; Path={path}; HttpOnly; SameSite=Strict"),
    )]
}

fn check_origin(headers: &HeaderMap) -> Result<(), ApiError> {
    if let Some(origin) = headers.get(header::ORIGIN) {
        let allowed = headers
            .get(header::HOST)
            .and_then(|host| host.to_str().ok())
            .is_some_and(|host| origin == format!("http://{host}").as_str());
        if !allowed {
            return Err(ApiError(StatusCode::FORBIDDEN, "ORIGIN_DENIED"));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
pub struct Start {
    secret: String,
}

pub async fn host_session(
    State(state): State<Lobby>,
    headers: HeaderMap,
    Json(input): Json<Start>,
) -> Result<Response, ApiError> {
    check_origin(&headers)?;
    let mut room = state.inner.lock().unwrap();
    if room.startup_secret.as_deref() != Some(input.secret.as_str()) {
        return Err(unauthorized());
    }
    room.startup_secret = None;
    let key = token();
    room.host_session = Some(key.clone());
    Ok((
        StatusCode::CREATED,
        set_cookie("sg_host", &key, "/api/v1"),
        Json(serde_json::json!({"roomId": room.id})),
    )
        .into_response())
}

pub async fn home(
    State(state): State<Lobby>,
    headers: HeaderMap,
) -> Result<Json<Snapshot>, ApiError> {
    state.verify_host(&headers)?;
    let id = state.inner.lock().unwrap().id.clone();
    snapshot(State(state), Path(id), Query(Role::default()), headers).await
}

#[derive(Deserialize)]
pub struct Join {
    name: String,
}

pub async fn join(
    State(state): State<Lobby>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(input): Json<Join>,
) -> Result<Response, ApiError> {
    check_origin(&headers)?;
    let mut room = state.inner.lock().unwrap();
    if room.id != id {
        return Err(room_missing());
    }
    if let Some(player) = cookie(&headers, "sg_player").and_then(|key| room.seats.get(key)) {
        return Ok(Json(player).into_response());
    }
    if room
        .game
        .as_ref()
        .is_some_and(|game| !game.accepting_players())
    {
        return Err(ApiError::new(StatusCode::CONFLICT, "GAME_STARTED"));
    }
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 24 || name.chars().any(char::is_control) {
        return Err(ApiError(StatusCode::UNPROCESSABLE_ENTITY, "INVALID_NAME"));
    }
    if room
        .seats
        .values()
        .any(|player| player.name.to_lowercase() == name.to_lowercase())
    {
        return Err(ApiError(StatusCode::CONFLICT, "NAME_TAKEN"));
    }
    if room.seats.len() >= 8 {
        return Err(ApiError(StatusCode::CONFLICT, "ROOM_FULL"));
    }
    let player = Player {
        id: token(),
        name: name.to_owned(),
        seat: room.seats.len(),
        connected: false,
    };
    let key = token();
    room.seats.insert(key.clone(), player.clone());
    room.revision += 1;
    state.changes.send_replace(room.revision);
    Ok((
        StatusCode::CREATED,
        set_cookie("sg_player", &key, &format!("/api/v1/rooms/{id}")),
        Json(player),
    )
        .into_response())
}

#[derive(Default, Deserialize)]
pub struct Role {
    role: Option<String>,
    preflight: Option<bool>,
    diag: Option<String>,
}

impl Role {
    fn session(&self, headers: &HeaderMap) -> Result<Session, ApiError> {
        if self.role.as_deref() != Some("player")
            && let Some(key) = cookie(headers, "sg_host")
        {
            return Ok(Session::Host(key.to_owned()));
        }
        cookie(headers, "sg_player")
            .map(|key| Session::Player(key.to_owned()))
            .ok_or_else(unauthorized)
    }
}

pub async fn snapshot(
    State(state): State<Lobby>,
    Path(id): Path<String>,
    Query(role): Query<Role>,
    headers: HeaderMap,
) -> Result<Json<Snapshot>, ApiError> {
    Ok(Json(state.view(&id, &role.session(&headers)?)?))
}

pub async fn live(
    State(state): State<Lobby>,
    Path(id): Path<String>,
    Query(role): Query<Role>,
    headers: HeaderMap,
    ws: WebSocketUpgrade,
) -> Result<Response, ApiError> {
    check_origin(&headers)?;
    let session = role.session(&headers)?;
    let view = state.view(&id, &session)?;
    let trace = SocketTrace {
        connection: Uuid::new_v4(),
        page: diagnostics::page_id(role.diag.as_deref()),
        role: view.role,
    };
    trace.log(&state.log, "socket.upgrade", "accepted");
    Ok(ws
        .max_message_size(32 * 1024)
        .max_frame_size(32 * 1024)
        .on_upgrade(move |socket| stream(socket, state, id, session, trace)))
}

struct SocketTrace {
    connection: Uuid,
    page: Option<Uuid>,
    role: &'static str,
}

impl SocketTrace {
    fn log(&self, log: &Logger, event: &str, reason: &str) {
        log.event(event, serde_json::json!({"socketId":self.connection,"pageId":self.page,"role":self.role,"reason":reason}));
    }
}

async fn stream(
    mut socket: WebSocket,
    state: Lobby,
    id: String,
    session: Session,
    trace: SocketTrace,
) {
    trace.log(&state.log, "socket.open", "upgraded");
    state.socket_presence(&session, true);
    let mut changes = state.changes.subscribe();
    let mut pending = true;
    let mut last_seen = Instant::now();
    let mut heartbeat = tokio::time::interval_at(
        tokio::time::Instant::now() + Duration::from_secs(5),
        Duration::from_secs(5),
    );
    let reason = loop {
        if pending {
            let Ok(view) = state.view(&id, &session) else {
                break "session_ended";
            };
            let message = serde_json::json!({"v":1,"kind":"snapshot","revision":view.revision,"payload":view});
            if socket
                .send(Message::Text(message.to_string().into()))
                .await
                .is_err()
            {
                break "snapshot_send_failed";
            }
            pending = false;
        }
        tokio::select! {
            change = changes.changed() => {
                if change.is_err() { break "revision_channel_closed"; }
                pending = true;
            },
            _ = heartbeat.tick() => {
                if last_seen.elapsed() >= Duration::from_secs(15) { break "heartbeat_timeout"; }
                if socket.send(Message::Ping(Vec::new().into())).await.is_err() { break "ping_failed"; }
            },
            frame = socket.recv() => {
                last_seen = Instant::now();
                match frame {
                Some(Ok(Message::Text(text))) => {
                    let response = match serde_json::from_str::<Command>(&text) {
                        Ok(command) => {
                            let id = command.id.clone();
                            match state.command(&session, command) {
                                Ok(revision) => serde_json::json!({"v":1,"kind":"ack","id":id,"revision":revision}),
                                Err(code) => serde_json::json!({"v":1,"kind":"error","id":id,"code":code}),
                            }
                        }
                        Err(_) => serde_json::json!({"v":1,"kind":"error","code":"INVALID_COMMAND"}),
                    };
                    if socket.send(Message::Text(response.to_string().into())).await.is_err() { break "reply_failed"; }
                },
                Some(Ok(Message::Close(_))) => break "peer_close",
                None => break "stream_ended",
                Some(Err(_)) => break "receive_failed",
                _ => (),
                }
            },
        }
    };
    trace.log(&state.log, "socket.closed", reason);
    state.socket_presence(&session, false);
}

pub async fn load_pack(
    State(state): State<Lobby>,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Result<(StatusCode, Json<Snapshot>), ApiError> {
    state.verify_host(&headers)?;
    let photos = state.photos.clone();
    let _import = state
        .pack_import
        .clone()
        .acquire_owned()
        .await
        .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "PACK_CHECK_FAILED"))?;
    let file = archive::receive(body, &photos).await?;
    let (name, board, ids) = tokio::task::spawn_blocking(move || {
        let pack = archive::decode(file, &photos, true)?;
        let mut ids = HashMap::<String, Vec<String>>::new();
        for topic in &pack.topics {
            for (index, card) in topic.questions.iter().enumerate() {
                for (side, photo) in [
                    ("вопрос", &card.prompt_photo),
                    ("ответ", &card.answer_photo),
                ] {
                    if let Some(id) = photo {
                        ids.entry(id.clone()).or_default().push(format!(
                            "{} · Карточка {} · {side}",
                            topic.name,
                            index + 1
                        ));
                    }
                }
            }
        }
        Ok::<_, ApiError>((pack.title.clone(), Board::from_pack(pack), ids))
    })
    .await
    .map_err(|_| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "PACK_CHECK_FAILED"))??;
    let id = {
        let mut room = state.inner.lock().unwrap();
        room.game = Some(Game::new(board));
        room.pack_name = Some(name);
        room.pack_photos = ids;
        room.revision += 1;
        state.changes.send_replace(room.revision);
        room.id.clone()
    };
    let view = state.view(&id, &Role::default().session(&headers)?)?;
    Ok((StatusCode::CREATED, Json(view)))
}

pub async fn media(
    State(state): State<Lobby>,
    Path((room, id)): Path<(String, String)>,
    Query(role): Query<Role>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let session = role.session(&headers)?;
    {
        let inner = state.inner.lock().unwrap();
        if inner.id != room {
            return Err(room_missing());
        }
        let is_host = match &session {
            Session::Host(key) if inner.host_session.as_ref() == Some(key) => true,
            Session::Player(key) if inner.seats.contains_key(key) => false,
            _ => return Err(unauthorized()),
        };
        let preflight = is_host
            && role.preflight == Some(true)
            && inner.game.as_ref().is_some_and(Game::accepting_players)
            && inner.pack_photos.contains_key(&id);
        if !preflight
            && !inner
                .game
                .as_ref()
                .is_some_and(|game| game.allows_photo(&id, is_host))
        {
            return Err(ApiError::new(StatusCode::NOT_FOUND, "ASSET_NOT_FOUND"));
        }
    }
    assets::serve(&state.photos, &id, &headers).await
}

pub async fn journal(
    State(state): State<Lobby>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<Vec<serde_json::Value>>, ApiError> {
    state.verify_host(&headers)?;
    let room = state.inner.lock().unwrap();
    if room.id != id {
        return Err(room_missing());
    }
    Ok(Json(
        room.game
            .as_ref()
            .ok_or_else(room_missing)?
            .journal()
            .to_vec(),
    ))
}

#[derive(Default, Deserialize)]
pub struct CheckQuery {
    probe: Option<bool>,
}

pub async fn check_pack(
    State(state): State<Lobby>,
    Path(id): Path<String>,
    Query(query): Query<CheckQuery>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    state.verify_host(&headers)?;
    let photos = {
        let room = state.inner.lock().unwrap();
        if room.id != id || room.pack_name.is_none() {
            return Err(room_missing());
        }
        room.pack_photos.clone()
    };
    let total = photos.len();
    let mut checks = tokio::task::JoinSet::new();
    for (id, cards) in photos {
        let folder = state.photos.clone();
        let workers = state.photo_workers.clone();
        checks.spawn(async move {
            let permit = workers.acquire_owned().await.ok()?;
            tokio::task::spawn_blocking(move || {
                let _permit = permit;
                let loaded = assets::inspect(&folder, &id);
                Some((id, cards, loaded))
            })
            .await
            .ok()
            .flatten()
        });
    }
    let mut issues = Vec::new();
    let mut media = Vec::new();
    while let Some(result) = checks.join_next().await {
        match result {
            Ok(Some((id, cards, Ok(asset)))) if id == asset.id => {
                if query.probe == Some(true) {
                    media.push(serde_json::json!({"id":id,"mime":asset.mime,"cards":cards}));
                }
            }
            Ok(Some((id, cards, _))) => {
                issues.push(serde_json::json!({"id":id,"cards":cards,"code":"MEDIA_UNREADABLE"}))
            }
            _ => issues.push(serde_json::json!({"code":"PACK_CHECK_FAILED"})),
        }
    }
    let mut result = serde_json::json!({"total":total,"issues":issues});
    if query.probe == Some(true) {
        result["media"] = serde_json::json!(media);
    }
    Ok(Json(result))
}
