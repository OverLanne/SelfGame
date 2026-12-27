use crate::diagnostics::{self, Logger};
use crate::{
    archive, assets,
    game::{Board, Command, Game},
    live_store::{JOURNAL_PAGE, LiveStore, RECEIPT_LIMIT, ReceiptKey, SavedRoom},
    pack::Draft,
};
use axum::{
    Json,
    extract::{
        Path, Query, State, WebSocketUpgrade,
        ws::{CloseFrame, Message, WebSocket},
    },
    http::{HeaderMap, StatusCode, header},
    response::{IntoResponse, Response},
};
use futures_util::{StreamExt, stream as futures_stream};
use serde::{Deserialize, Serialize};
use std::{collections::HashMap, sync::Arc};
use std::{
    path::PathBuf,
    time::{Duration, Instant},
};
use tokio::sync::{Mutex, Notify, OwnedMutexGuard, watch};
use tokio_util::sync::CancellationToken;
use uuid::Uuid;

const MAX_PLAYERS: usize = 10;
const MAX_SOCKETS_PER_SESSION: usize = 3;
const MAX_ROOM_SOCKETS: usize = (MAX_PLAYERS + 2) * MAX_SOCKETS_PER_SESSION;
const SOCKET_ATTEMPT_WINDOW: Duration = Duration::from_secs(30);
const MAX_SOCKET_ATTEMPTS: usize = 12;
const SOCKET_WRITE_TIMEOUT: Duration = Duration::from_secs(3);
const SOCKET_ROOM_TIMEOUT: Duration = Duration::from_secs(3);
const SOCKET_PING_INTERVAL: Duration = Duration::from_secs(5);
const SOCKET_IDLE_TIMEOUT: Duration = Duration::from_secs(15);
const MAX_MESSAGES_PER_SECOND: usize = 80;
const RECOVERY_LIFETIME: Duration = Duration::from_secs(120);
const RECOVERY_ATTEMPT_WINDOW: Duration = Duration::from_secs(30);
const MAX_RECOVERY_ATTEMPTS: usize = 60;
const TIMER_CHECKPOINT_INTERVAL: Duration = Duration::from_secs(1);

#[derive(Clone)]
pub struct Lobby {
    log: Logger,
    inner: Arc<Mutex<Room>>,
    storage: Arc<LiveStore>,
    changes: watch::Sender<u64>,
    stopping: watch::Sender<bool>,
    socket_released: Arc<Notify>,
    photos: PathBuf,
    pack_check: Arc<tokio::sync::Semaphore>,
    pack_import: Arc<tokio::sync::Semaphore>,
    journal_reads: Arc<tokio::sync::Semaphore>,
}

#[derive(Clone, Default)]
struct PackAttachment {
    cards: Vec<String>,
    mime: Option<String>,
}

type ImportStatus = (u8, Option<String>, Option<(usize, usize)>);

struct ActiveImport {
    id: Uuid,
    generation: Uuid,
    cancelled: CancellationToken,
}

#[derive(Deserialize, Serialize)]
struct Room {
    id: String,
    startup_secret: Option<String>,
    host_session: Option<String>,
    #[serde(default)]
    host_claim: Option<SessionClaim>,
    host_name: String,
    #[serde(skip)]
    sockets: HashMap<Session, SocketCount>,
    #[serde(skip)]
    socket_attempts: HashMap<Session, RateWindow>,
    game: Option<Game>,
    game_time: Option<Duration>,
    #[serde(skip)]
    pack: Option<Arc<Draft>>,
    pack_name: Option<String>,
    #[serde(skip)]
    import_progress: Option<ImportStatus>,
    #[serde(skip)]
    active_import: Option<ActiveImport>,
    #[serde(skip)]
    pack_photos: HashMap<String, PackAttachment>,
    seats: HashMap<String, Player>,
    join_attempts: HashMap<Uuid, String>,
    recovery: HashMap<String, String>,
    requests: HashMap<String, SeatRequest>,
    #[serde(skip)]
    recovery_attempts: RateWindow,
    display_key: Option<String>,
    display_session: Option<String>,
    #[serde(default)]
    display_claim: Option<SessionClaim>,
    revision: u64,
    #[serde(skip)]
    receipts: HashMap<ReceiptKey, u64>,
    #[serde(skip)]
    receipt_order: std::collections::VecDeque<ReceiptKey>,
    #[serde(skip)]
    saved_state: Arc<[u8]>,
    #[serde(skip)]
    saved_pack: Option<Arc<Draft>>,
    #[serde(skip)]
    saved_game: Option<Uuid>,
    #[serde(skip, default = "Instant::now")]
    last_checkpoint: Instant,
}

#[derive(Deserialize, Serialize)]
struct SeatRequest {
    player: String,
    #[serde(with = "crate::live_store::created_at")]
    created: Instant,
    decision: Option<bool>,
    attempt: Option<Uuid>,
    transferred: Option<String>,
}

#[derive(Deserialize, Serialize)]
struct SessionClaim {
    secret: String,
    attempt: Uuid,
    #[serde(with = "crate::live_store::created_at")]
    created: Instant,
}

impl SessionClaim {
    fn from_request(input: Start) -> Option<Self> {
        input.attempt_id.map(|attempt| Self {
            secret: input.secret,
            attempt,
            created: Instant::now(),
        })
    }

    fn matches(&self, input: &Start) -> bool {
        Some(self.attempt) == input.attempt_id
            && self.secret == input.secret
            && self.created.elapsed() < RECOVERY_LIFETIME
    }
}

impl SeatRequest {
    fn expired_at(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.created) >= RECOVERY_LIFETIME
    }
}

#[derive(Default)]
struct SocketCount {
    reserved: usize,
    online: usize,
}

struct RateWindow {
    started: Instant,
    count: usize,
}

impl Default for RateWindow {
    fn default() -> Self {
        Self::new(Instant::now())
    }
}

impl RateWindow {
    fn new(now: Instant) -> Self {
        Self {
            started: now,
            count: 0,
        }
    }

    fn take(&mut self, now: Instant, period: Duration, limit: usize) -> bool {
        if now.saturating_duration_since(self.started) >= period {
            *self = Self::new(now);
        }
        if self.count == limit {
            return false;
        }
        self.count += 1;
        true
    }
}

#[derive(Serialize)]
struct RecoveryNotice {
    id: String,
    player: String,
    name: String,
    seat: usize,
}

impl Room {
    fn record_receipt(&mut self, key: ReceiptKey, revision: u64) {
        if self.receipt_order.len() == RECEIPT_LIMIT
            && let Some(oldest) = self.receipt_order.pop_front()
        {
            self.receipts.remove(&oldest);
        }
        self.receipt_order.push_back(key.clone());
        self.receipts.insert(key, revision);
    }

    fn restore(
        &mut self,
        state: &[u8],
        pack: Option<Arc<Draft>>,
    ) -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        let mut saved: Self = serde_json::from_slice(state)?;
        if let Some(game) = &mut saved.game {
            game.restore_checkpoint(
                pack.as_deref().ok_or("live game missing its pack")?,
                saved.game_time,
                Instant::now(),
            )?;
        }
        self.id = saved.id;
        self.startup_secret = saved.startup_secret;
        self.host_session = saved.host_session;
        self.host_claim = saved.host_claim;
        self.host_name = saved.host_name;
        self.game = saved.game;
        self.game_time = saved.game_time;
        if !same_pack(&self.pack, &pack) {
            self.pack_photos = pack.as_deref().map(pack_attachments).unwrap_or_default();
        }
        self.pack = pack;
        self.pack_name = saved.pack_name;
        self.seats = saved.seats;
        for (key, player) in &mut self.seats {
            player.connected = self.sockets.iter().any(|(session, count)| {
                count.online > 0 && matches!(session, Session::Player(token) if token == key)
            });
        }
        self.join_attempts = saved.join_attempts;
        self.recovery = saved.recovery;
        self.requests = saved.requests;
        self.display_key = saved.display_key;
        self.display_session = saved.display_session;
        self.display_claim = saved.display_claim;
        self.revision = saved.revision;
        Ok(())
    }

    fn validate_session<'a>(
        &'a self,
        id: &str,
        session: &Session,
    ) -> Result<Option<&'a str>, ApiError> {
        if self.id != id {
            return Err(room_missing());
        }
        match session {
            Session::Host(key) if self.host_session.as_ref() == Some(key) => Ok(None),
            Session::Display(key) if self.display_session.as_ref() == Some(key) => Ok(None),
            Session::Player(key) => self
                .seats
                .get(key)
                .map(|p| Some(p.id.as_str()))
                .ok_or_else(unauthorized),
            _ => Err(unauthorized()),
        }
    }

    fn expire_recovery_requests(&mut self, now: Instant) -> bool {
        let mut notice_expired = false;
        self.requests.retain(|_, request| {
            let expired = request.expired_at(now);
            notice_expired |= expired && request.decision.is_none();
            !expired
        });
        notice_expired
    }

    fn check_recovery_rate(&mut self, now: Instant) -> Result<(), ApiError> {
        if self
            .recovery_attempts
            .take(now, RECOVERY_ATTEMPT_WINDOW, MAX_RECOVERY_ATTEMPTS)
        {
            Ok(())
        } else {
            Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "RECOVERY_RATE_LIMIT",
            ))
        }
    }

    fn check_offline_recipient(&mut self, now: Instant) {
        let Room { game, seats, .. } = self;
        if let Some(game) = game {
            game.pause_if_recipient_offline(now, |id| {
                seats.values().any(|p| p.id == id && p.connected)
            });
        }
    }
}

#[derive(Clone, Deserialize, Serialize)]
struct Player {
    id: String,
    name: String,
    seat: usize,
    #[serde(skip_deserializing)]
    connected: bool,
    #[serde(skip_deserializing)]
    reconnecting: bool,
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
    player_limit: usize,
    recovery_code: Option<String>,
    pack_topics: Vec<String>,
    import_progress: Option<ImportStatus>,
    #[serde(skip_serializing_if = "Option::is_none")]
    import_operation_id: Option<Uuid>,
    recovery_requests: Vec<RecoveryNotice>,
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

fn same_pack(current: &Option<Arc<Draft>>, saved: &Option<Arc<Draft>>) -> bool {
    match (current, saved) {
        (Some(current), Some(saved)) => Arc::ptr_eq(current, saved),
        (None, None) => true,
        _ => false,
    }
}

impl Lobby {
    pub fn new(
        photos: PathBuf,
        log: Logger,
        storage: LiveStore,
        saved: Option<SavedRoom>,
    ) -> Result<(Self, String), Box<dyn std::error::Error + Send + Sync>> {
        let secret = token();
        let mut room = Room {
            id: token(),
            startup_secret: Some(secret.clone()),
            host_session: None,
            host_claim: None,
            host_name: "Ведущий".into(),
            sockets: HashMap::new(),
            socket_attempts: HashMap::new(),
            game: None,
            game_time: None,
            pack: None,
            pack_name: None,
            import_progress: None,
            active_import: None,
            pack_photos: HashMap::new(),
            seats: HashMap::new(),
            join_attempts: HashMap::new(),
            recovery: HashMap::new(),
            requests: HashMap::new(),
            recovery_attempts: RateWindow::new(Instant::now()),
            display_key: None,
            display_session: None,
            display_claim: None,
            revision: 0,
            receipts: HashMap::new(),
            receipt_order: std::collections::VecDeque::new(),
            saved_state: Arc::default(),
            saved_pack: None,
            saved_game: None,
            last_checkpoint: Instant::now(),
        };
        if let Some(saved) = saved {
            room.restore(&saved.state, saved.pack.clone())?;
            room.startup_secret = Some(secret.clone());
            room.saved_pack = saved.pack;
            for (key, revision) in saved.receipts {
                room.record_receipt(key, revision);
            }
        }
        room.saved_state = serde_json::to_vec(&room)?.into();
        room.saved_game = room.game.as_ref().map(|game| game.journal_info().0);
        let revision = room.revision;
        Ok((
            Self {
                log,
                inner: Arc::new(Mutex::new(room)),
                storage: Arc::new(storage),
                changes: watch::channel(revision).0,
                stopping: watch::channel(false).0,
                socket_released: Arc::new(Notify::new()),
                photos,
                pack_check: Arc::new(tokio::sync::Semaphore::new(1)),
                pack_import: Arc::new(tokio::sync::Semaphore::new(1)),
                journal_reads: Arc::new(tokio::sync::Semaphore::new(2)),
            },
            secret,
        ))
    }

    async fn commit(
        &self,
        mut room: OwnedMutexGuard<Room>,
        receipt: Option<ReceiptKey>,
        publish: bool,
    ) -> Result<(), ApiError> {
        let lobby = self.clone();
        tokio::task::spawn_blocking(move || {
            room.game_time = room
                .game
                .as_ref()
                .and_then(|game| game.checkpoint_time(Instant::now()));
            let game_id = room.game.as_ref().map(|game| game.journal_info().0);
            let journal = room.game.as_mut().map(|game| {
                (
                    game.journal_info().0,
                    game.take_journal_updates(),
                    game.take_opened(),
                )
            });
            let result = (|| {
                let state: Arc<[u8]> = serde_json::to_vec(&*room)?.into();
                lobby.storage.save(
                    state.clone(),
                    room.pack.clone(),
                    !same_pack(&room.pack, &room.saved_pack),
                    receipt.clone().map(|key| (key, room.revision)),
                    journal,
                    game_id != room.saved_game,
                )?;
                Ok::<_, Box<dyn std::error::Error + Send + Sync>>(state)
            })();
            match result {
                Ok(state) => {
                    room.saved_state = state;
                    room.saved_pack = room.pack.clone();
                    room.saved_game = game_id;
                    room.last_checkpoint = Instant::now();
                    if let Some(key) = receipt {
                        let revision = room.revision;
                        room.record_receipt(key, revision);
                    }
                    if publish {
                        lobby.changes.send_replace(room.revision);
                    }
                    Ok(())
                }
                Err(error) => {
                    lobby.log.event(
                        "room.checkpoint_failed",
                        serde_json::json!({"error": error.to_string()}),
                    );
                    let revision = room.revision + 1;
                    let previous = room.saved_state.clone();
                    let pack = room.saved_pack.clone();
                    room.restore(&previous, pack)
                        .expect("previously validated checkpoint");
                    room.revision = revision;
                    lobby.changes.send_replace(revision);
                    Err(ApiError::new(
                        StatusCode::SERVICE_UNAVAILABLE,
                        "ROOM_STORAGE_UNAVAILABLE",
                    ))
                }
            }
        })
        .await
        .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "ROOM_STORAGE_UNAVAILABLE"))?
    }

    async fn view(&self, id: &str, session: &Session) -> Result<Snapshot, ApiError> {
        let room = self.inner.clone().lock_owned().await;
        let player_id = room.validate_session(id, session)?.map(str::to_owned);
        let role = session.role();
        let now = Instant::now();
        let mut players: Vec<_> = room
            .seats
            .iter()
            .map(|(key, player)| {
                let mut player = player.clone();
                player.reconnecting = !player.connected
                    && room.sockets.iter().any(|(session, count)| {
                        matches!(session, Session::Player(token) if token == key)
                            && count.reserved > count.online
                    });
                player
            })
            .collect();
        players.sort_by_key(|player| player.seat);
        Ok(Snapshot {
            room_id: room.id.clone(),
            player_limit: MAX_PLAYERS,
            host_name: room.host_name.clone(),
            phase: "lobby",
            revision: room.revision,
            role,
            game: room
                .game
                .as_ref()
                .map(|game| game.view(role == "host", player_id.as_deref(), now)),
            pack_name: room.pack_name.clone(),
            import_progress: if role == "host" {
                room.import_progress.clone()
            } else {
                None
            },
            import_operation_id: if role == "host" {
                room.active_import.as_ref().map(|active| active.id)
            } else {
                None
            },
            recovery_code: player_id
                .as_ref()
                .and_then(|id| room.recovery.get(id))
                .cloned(),
            pack_topics: {
                room.game
                    .as_ref()
                    .filter(|game| game.accepting_players())
                    .map(|game| game.topic_names().into_iter().map(str::to_owned).collect())
                    .unwrap_or_default()
            },
            recovery_requests: if role == "host" {
                room.requests
                    .iter()
                    .filter(|(_, pending)| pending.decision.is_none() && !pending.expired_at(now))
                    .filter_map(|(id, pending)| {
                        room.seats
                            .values()
                            .find(|p| p.id == pending.player)
                            .map(|p| RecoveryNotice {
                                id: id.clone(),
                                player: p.id.clone(),
                                name: p.name.clone(),
                                seat: p.seat,
                            })
                    })
                    .collect()
            } else {
                Vec::new()
            },
            player_id,
            players,
        })
    }

    fn socket_presence(&self, room: &mut Room, session: &Session, online: bool) {
        let now = Instant::now();
        let changed = match session {
            Session::Host(key) => {
                !online
                    && room.host_session.as_ref() == Some(key)
                    && room.game.as_mut().is_some_and(|game| game.pause(now))
            }
            Session::Display(_) => false,
            Session::Player(key) => {
                if let Some(player) = room.seats.get_mut(key) {
                    player.connected = online;
                    if !online {
                        room.check_offline_recipient(now);
                    }
                    true
                } else {
                    false
                }
            }
        };
        if changed {
            room.revision += 1;
            self.changes.send_replace(room.revision);
        }
    }

    async fn reserve_socket(&self, id: &str, session: Session) -> Result<SocketSlot, ApiError> {
        let mut room = self.inner.clone().lock_owned().await;
        room.validate_session(id, &session)?;
        if *self.stopping.borrow() {
            return Err(ApiError::new(
                StatusCode::SERVICE_UNAVAILABLE,
                "SERVER_STOPPING",
            ));
        }
        let now = Instant::now();
        let allowed = room
            .socket_attempts
            .entry(session.clone())
            .or_insert_with(|| RateWindow::new(now))
            .take(now, SOCKET_ATTEMPT_WINDOW, MAX_SOCKET_ATTEMPTS);
        if !allowed {
            return Err(ApiError::new(
                StatusCode::TOO_MANY_REQUESTS,
                "SOCKET_RATE_LIMIT",
            ));
        }
        if room
            .sockets
            .values()
            .map(|count| count.reserved)
            .sum::<usize>()
            >= MAX_ROOM_SOCKETS
            || room
                .sockets
                .get(&session)
                .is_some_and(|count| count.reserved >= MAX_SOCKETS_PER_SESSION)
        {
            return Err(ApiError::new(StatusCode::TOO_MANY_REQUESTS, "SOCKET_LIMIT"));
        }
        room.sockets.entry(session.clone()).or_default().reserved += 1;
        if matches!(&session, Session::Player(_)) {
            room.revision += 1;
            self.changes.send_replace(room.revision);
        }
        Ok(SocketSlot {
            state: self.clone(),
            session,
            opened: false,
        })
    }

    pub fn begin_shutdown(&self) {
        self.stopping.send_replace(true);
    }

    pub async fn checkpoint_on_shutdown(&self) -> Result<(), ApiError> {
        let room = self.inner.clone().lock_owned().await;
        if room.host_session.is_some() {
            self.commit(room, None, false).await?;
        }
        Ok(())
    }

    pub async fn wait_for_sockets(&self) {
        while !self.inner.clone().lock_owned().await.sockets.is_empty() {
            self.socket_released.notified().await;
        }
    }

    async fn checkpoint_timer(&self, previous: Arc<[u8]>, remaining: Duration) {
        let storage = self.storage.clone();
        let expected = previous.clone();
        let result = tokio::task::spawn_blocking(move || {
            let mut state: serde_json::Value = serde_json::from_slice(&expected)?;
            state["game_time"] = serde_json::to_value(remaining)?;
            let state: Arc<[u8]> = serde_json::to_vec(&state)?.into();
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(
                storage.save_timer(&expected, &state)?.then_some(state),
            )
        })
        .await;
        match result {
            Ok(Ok(Some(state))) => {
                let mut room = self.inner.lock().await;
                if Arc::ptr_eq(&previous, &room.saved_state) {
                    room.saved_state = state;
                    room.game_time = Some(remaining);
                }
            }
            Ok(Ok(None)) => {}
            Ok(Err(error)) => self.log.event(
                "room.timer_checkpoint_failed",
                serde_json::json!({"error": error.to_string()}),
            ),
            Err(error) => self.log.event(
                "room.timer_checkpoint_failed",
                serde_json::json!({"error": error.to_string()}),
            ),
        }
    }

    pub async fn run_clock(self) {
        let mut clock = tokio::time::interval(Duration::from_millis(50));
        clock.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        let mut stopping = self.stopping.subscribe();
        if *stopping.borrow_and_update() {
            return;
        }
        let mut timer_write: Option<tokio::task::JoinHandle<()>> = None;
        let mut retry_delay = Duration::from_millis(250);
        loop {
            tokio::select! {
                _ = stopping.changed() => break,
                _ = clock.tick() => (),
            }
            let mut room = self.inner.clone().lock_owned().await;
            let now = Instant::now();
            let notices_expired = room.expire_recovery_requests(now);
            let advanced = room.game.as_mut().is_some_and(|game| game.tick(now));
            if advanced {
                room.check_offline_recipient(now);
            }
            if advanced || notices_expired {
                room.revision += 1;
                // Failed commits restore the previous state, which may already be due.
                // Back off without holding the room mutex or delaying shutdown.
                if self.commit(room, None, true).await.is_err() {
                    tokio::select! {
                        _ = stopping.changed() => break,
                        _ = tokio::time::sleep(retry_delay) => (),
                    }
                    retry_delay = (retry_delay * 2).min(Duration::from_secs(5));
                } else {
                    retry_delay = Duration::from_millis(250);
                }
            } else if now.duration_since(room.last_checkpoint) >= TIMER_CHECKPOINT_INTERVAL
                && timer_write.as_ref().is_none_or(|task| task.is_finished())
                && let Some(remaining) = room
                    .game
                    .as_ref()
                    .filter(|game| game.running_timer())
                    .and_then(|game| game.checkpoint_time(now))
                    .filter(|remaining| Some(*remaining) != room.game_time)
            {
                room.last_checkpoint = now;
                let previous = room.saved_state.clone();
                // Let gameplay continue while the periodic timer checkpoint reaches disk.
                drop(room);
                let lobby = self.clone();
                timer_write = Some(tokio::spawn(async move {
                    lobby.checkpoint_timer(previous, remaining).await;
                }));
            }
        }
    }

    async fn command(&self, session: &Session, command: Command) -> Result<u64, &'static str> {
        let mut room = self.inner.clone().lock_owned().await;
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
        let online = players
            .iter()
            .filter(|p| p.connected)
            .map(|p| p.id.clone())
            .collect::<Vec<_>>();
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
        let result = game.apply(command, host, player.as_deref(), &players, &online, now);
        let changed = advanced || matches!(result, Ok(true));
        if changed {
            room.check_offline_recipient(now);
            room.revision += 1;
        }
        let revision = room.revision;
        if changed || result.is_ok() {
            self.commit(room, result.is_ok().then_some(key), changed)
                .await
                .map_err(|error| error.1)?;
        }
        result.map(|_| revision)
    }

    pub async fn verify_host(&self, headers: &HeaderMap) -> Result<(), ApiError> {
        check_origin(headers)?;
        let session = cookie(headers, "sg_host").ok_or_else(unauthorized)?;
        if self
            .inner
            .clone()
            .lock_owned()
            .await
            .host_session
            .as_deref()
            != Some(session)
        {
            return Err(unauthorized());
        }
        Ok(())
    }
}

#[derive(Clone, Eq, Hash, PartialEq)]
enum Session {
    Display(String),
    Host(String),
    Player(String),
}

impl Session {
    fn role(&self) -> &'static str {
        match self {
            Self::Display(_) => "display",
            Self::Host(_) => "host",
            Self::Player(_) => "player",
        }
    }
}

struct SocketSlot {
    state: Lobby,
    session: Session,
    opened: bool,
}

impl SocketSlot {
    async fn open(&mut self, id: &str) -> Result<(), ApiError> {
        let mut room = self.state.inner.clone().lock_owned().await;
        room.validate_session(id, &self.session)?;
        let count = room.sockets.get_mut(&self.session).unwrap();
        count.online += 1;
        self.opened = true;
        if count.online == 1 {
            self.state.socket_presence(&mut room, &self.session, true);
        }
        Ok(())
    }
}

impl Drop for SocketSlot {
    fn drop(&mut self) {
        let state = self.state.clone();
        let session = self.session.clone();
        let opened = self.opened;
        tokio::spawn(async move {
            let mut room = state.inner.lock().await;
            let count = room.sockets.get_mut(&session).unwrap();
            count.reserved -= 1;
            if opened {
                count.online -= 1;
            }
            let offline = opened && count.online == 0;
            if count.reserved == 0 {
                room.sockets.remove(&session);
            }
            if offline {
                state.socket_presence(&mut room, &session, false);
            } else if !opened && matches!(&session, Session::Player(_)) {
                room.revision += 1;
                state.changes.send_replace(room.revision);
            }
            state.socket_released.notify_one();
        });
    }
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
            .is_some_and(|host| {
                origin == format!("http://{host}").as_str()
                    || origin == format!("https://{host}").as_str()
            });
        if !allowed {
            return Err(ApiError(StatusCode::FORBIDDEN, "ORIGIN_DENIED"));
        }
    }
    Ok(())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Start {
    secret: String,
    attempt_id: Option<Uuid>,
}

pub async fn host_session(
    State(state): State<Lobby>,
    headers: HeaderMap,
    Json(input): Json<Start>,
) -> Result<Response, ApiError> {
    check_origin(&headers)?;
    let mut room = state.inner.clone().lock_owned().await;
    if let Some(key) = room.host_session.as_ref()
        && room
            .host_claim
            .as_ref()
            .is_some_and(|claim| claim.matches(&input))
    {
        return Ok(host_session_response(key, &room.id));
    }
    if room.startup_secret.as_deref() != Some(input.secret.as_str()) {
        return Err(unauthorized());
    }
    room.startup_secret = None;
    room.host_claim = SessionClaim::from_request(input);
    let key = room.host_session.get_or_insert_with(token).clone();
    let room_id = room.id.clone();
    state.commit(room, None, false).await?;
    Ok(host_session_response(&key, &room_id))
}

fn host_session_response(key: &str, room_id: &str) -> Response {
    (
        StatusCode::CREATED,
        set_cookie("sg_host", key, "/api/v1"),
        Json(serde_json::json!({"roomId": room_id})),
    )
        .into_response()
}

pub async fn home(
    State(state): State<Lobby>,
    headers: HeaderMap,
) -> Result<Json<Snapshot>, ApiError> {
    state.verify_host(&headers).await?;
    let id = state.inner.clone().lock_owned().await.id.clone();
    snapshot(State(state), Path(id), Query(Role::default()), headers).await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Join {
    name: String,
    attempt_id: Option<Uuid>,
}

pub async fn invitation(
    State(state): State<Lobby>,
    Path(id): Path<String>,
) -> Result<Json<serde_json::Value>, ApiError> {
    let room = state.inner.clone().lock_owned().await;
    if room.id != id {
        return Err(room_missing());
    }
    Ok(Json(serde_json::json!({
        "packName": room.pack_name,
        "hostName": room.host_name,
        "acceptingPlayers": room.game.as_ref().is_none_or(Game::accepting_players),
        "playerCount": room.seats.len(),
        "playerLimit": MAX_PLAYERS,
    })))
}

pub async fn join(
    State(state): State<Lobby>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(input): Json<Join>,
) -> Result<Response, ApiError> {
    check_origin(&headers)?;
    let mut room = state.inner.clone().lock_owned().await;
    if room.id != id {
        return Err(room_missing());
    }
    if let Some(player) = cookie(&headers, "sg_player").and_then(|key| room.seats.get(key)) {
        return Ok(Json(player).into_response());
    }
    if let Some(key) = input
        .attempt_id
        .and_then(|attempt| room.join_attempts.get(&attempt))
        && let Some(player) = room.seats.get(key)
    {
        return Ok(seat_session(&id, key, player));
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
        let mut response = (
            StatusCode::CONFLICT,
            Json(serde_json::json!({"error": {"code": "NAME_TAKEN", "packName": room.pack_name}})),
        )
            .into_response();
        response.extensions_mut().insert("NAME_TAKEN");
        return Ok(response);
    }
    let player = Player {
        id: token(),
        name: name.to_owned(),
        seat: (0..MAX_PLAYERS)
            .find(|seat| !room.seats.values().any(|p| p.seat == *seat))
            .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "ROOM_FULL"))?,
        connected: false,
        reconnecting: false,
    };
    let key = token();
    room.seats.insert(key.clone(), player.clone());
    if let Some(attempt) = input.attempt_id {
        room.join_attempts.insert(attempt, key.clone());
    }
    room.recovery
        .insert(player.id.clone(), token().to_uppercase());
    room.revision += 1;
    state.commit(room, None, true).await?;
    Ok((
        StatusCode::CREATED,
        set_cookie("sg_player", &key, &format!("/api/v1/rooms/{id}")),
        Json(player),
    )
        .into_response())
}

pub async fn rename_host(
    State(state): State<Lobby>,
    headers: HeaderMap,
    Json(input): Json<Join>,
) -> Result<StatusCode, ApiError> {
    state.verify_host(&headers).await?;
    let name = input.name.trim();
    if name.is_empty() || name.chars().count() > 24 || name.chars().any(char::is_control) {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "INVALID_NAME",
        ));
    }
    let mut room = state.inner.clone().lock_owned().await;
    room.host_name = name.to_owned();
    room.revision += 1;
    state.commit(room, None, true).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn remove_player(
    State(state): State<Lobby>,
    Path((id, player)): Path<(String, String)>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    state.verify_host(&headers).await?;
    let mut room = state.inner.clone().lock_owned().await;
    if room.id != id {
        return Err(room_missing());
    }
    if room.game.as_ref().is_some_and(|g| !g.accepting_players()) {
        return Err(ApiError::new(StatusCode::CONFLICT, "GAME_STARTED"));
    }
    let seat = room
        .seats
        .iter()
        .find_map(|(key, seat)| (seat.id == player).then(|| key.clone()))
        .ok_or_else(room_missing)?;
    room.seats.remove(&seat);
    room.join_attempts.retain(|_, key| *key != seat);
    room.socket_attempts.remove(&Session::Player(seat));
    room.recovery.remove(&player);
    room.requests.retain(|_, request| request.player != player);
    room.revision += 1;
    state.commit(room, None, true).await?;
    Ok(StatusCode::NO_CONTENT)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Recovery {
    code: String,
    attempt_id: Option<Uuid>,
}

pub async fn recover(
    State(state): State<Lobby>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(input): Json<Recovery>,
) -> Result<Response, ApiError> {
    check_origin(&headers)?;
    let code = input
        .code
        .chars()
        .filter(|c| !c.is_ascii_whitespace() && *c != '-')
        .take(33)
        .collect::<String>()
        .to_ascii_uppercase();
    let mut room = state.inner.clone().lock_owned().await;
    if room.id != id {
        return Err(room_missing());
    }
    let now = Instant::now();
    room.check_recovery_rate(now)?;
    let player_id = room
        .recovery
        .iter()
        .find(|(_, value)| **value == code)
        .map(|(id, _)| id.as_str())
        .ok_or_else(|| ApiError::new(StatusCode::UNAUTHORIZED, "RECOVERY_CODE_INVALID"))?;
    let player_id = player_id.to_owned();
    if let Some(key) = cookie(&headers, "sg_player")
        && let Some(player) = room.seats.get(key).filter(|player| player.id == player_id)
    {
        return Ok(seat_session(&id, key, player));
    }
    queue_recovery(&state, room, player_id, input.attempt_id, now).await
}

async fn transfer_seat(
    state: &Lobby,
    mut room: OwnedMutexGuard<Room>,
    id: &str,
    player_id: &str,
    request_id: &str,
    now: Instant,
) -> Result<Response, ApiError> {
    let old_key = room
        .seats
        .iter()
        .find_map(|(key, player)| (player.id == player_id).then(|| key.clone()))
        .ok_or_else(room_missing)?;
    let mut player = room.seats.remove(&old_key).ok_or_else(room_missing)?;
    player.connected = false;
    let key = token();
    room.seats.insert(key.clone(), player.clone());
    room.join_attempts.retain(|_, key| *key != old_key);
    room.socket_attempts.remove(&Session::Player(old_key));
    room.recovery
        .insert(player_id.to_owned(), token().to_uppercase());
    room.requests
        .retain(|id, request| request.player != player_id || id == request_id);
    let request = room.requests.get_mut(request_id).unwrap();
    request.transferred = Some(key.clone());
    request.created = now;
    room.check_offline_recipient(now);
    room.revision += 1;
    state.commit(room, None, true).await?;
    Ok(seat_session(id, &key, &player))
}

fn seat_session(id: &str, key: &str, player: &Player) -> Response {
    (
        set_cookie("sg_player", key, &format!("/api/v1/rooms/{id}")),
        Json(player),
    )
        .into_response()
}

fn waiting_recovery(id: &str) -> Response {
    (
        StatusCode::ACCEPTED,
        Json(serde_json::json!({"requestId":id})),
    )
        .into_response()
}

fn previous_recovery(
    room: &Room,
    player: &str,
    attempt: Option<Uuid>,
    now: Instant,
) -> Option<Response> {
    let attempt = attempt?;
    room.requests.iter().find_map(|(id, request)| {
        (request.player == player && request.attempt == Some(attempt) && !request.expired_at(now))
            .then(|| waiting_recovery(id))
    })
}

async fn queue_recovery(
    state: &Lobby,
    mut room: OwnedMutexGuard<Room>,
    player: String,
    attempt: Option<Uuid>,
    now: Instant,
) -> Result<Response, ApiError> {
    if let Some(previous) = previous_recovery(&room, &player, attempt, now) {
        return Ok(previous);
    }
    if room.requests.values().any(|request| {
        request.player == player
            && request.decision != Some(false)
            && request.transferred.is_none()
            && !request.expired_at(now)
    }) {
        return Err(ApiError::new(StatusCode::CONFLICT, "RECOVERY_PENDING"));
    }
    let id = token();
    room.requests.insert(
        id.clone(),
        SeatRequest {
            player,
            created: now,
            decision: None,
            attempt,
            transferred: None,
        },
    );
    room.revision += 1;
    state.commit(room, None, true).await?;
    Ok(waiting_recovery(&id))
}

pub async fn recover_by_name(
    State(state): State<Lobby>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(input): Json<Join>,
) -> Result<Response, ApiError> {
    check_origin(&headers)?;
    let name = input.name.trim();
    if name.is_empty() || name.chars().take(25).count() > 24 {
        return Err(recovery_unavailable());
    }
    let name = name.to_lowercase();
    let mut room = state.inner.clone().lock_owned().await;
    if room.id != id {
        return Err(room_missing());
    }
    let now = Instant::now();
    room.check_recovery_rate(now)?;
    let player = room
        .seats
        .values()
        .find(|p| p.name.to_lowercase() == name)
        .ok_or_else(recovery_unavailable)?;
    if player.connected {
        return previous_recovery(&room, &player.id, input.attempt_id, now)
            .ok_or_else(recovery_unavailable);
    }
    let player = player.id.clone();
    queue_recovery(&state, room, player, input.attempt_id, now).await
}

fn recovery_unavailable() -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "RECOVERY_UNAVAILABLE")
}

fn recovery_expired() -> ApiError {
    ApiError::new(StatusCode::GONE, "RECOVERY_EXPIRED")
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryClaim {
    attempt_id: Option<Uuid>,
}

pub async fn recovery_result(
    State(state): State<Lobby>,
    Path((id, request)): Path<(String, String)>,
    headers: HeaderMap,
    Json(input): Json<RecoveryClaim>,
) -> Result<Response, ApiError> {
    check_origin(&headers)?;
    let room = state.inner.clone().lock_owned().await;
    if room.id != id {
        return Err(room_missing());
    }
    let now = Instant::now();
    let pending = room
        .requests
        .get(&request)
        .filter(|request| request.attempt == input.attempt_id && !request.expired_at(now))
        .ok_or_else(recovery_expired)?;
    match pending.decision {
        None => Ok(waiting_recovery(&request)),
        Some(false) => Err(ApiError::new(StatusCode::FORBIDDEN, "RECOVERY_DECLINED")),
        Some(true) => {
            if let Some(key) = &pending.transferred {
                let player = room.seats.get(key).ok_or_else(recovery_expired)?;
                return Ok(seat_session(&id, key, player));
            }
            let player = pending.player.clone();
            transfer_seat(&state, room, &id, &player, &request, now).await
        }
    }
}

#[derive(Deserialize)]
pub struct Decision {
    approve: bool,
}

pub async fn decide_recovery(
    State(state): State<Lobby>,
    Path((id, request)): Path<(String, String)>,
    headers: HeaderMap,
    Json(input): Json<Decision>,
) -> Result<StatusCode, ApiError> {
    state.verify_host(&headers).await?;
    let mut room = state.inner.clone().lock_owned().await;
    if room.id != id {
        return Err(room_missing());
    }
    let pending = room
        .requests
        .get_mut(&request)
        .filter(|request| !request.expired_at(Instant::now()))
        .ok_or_else(recovery_expired)?;
    if let Some(approved) = pending.decision {
        return if approved == input.approve {
            Ok(StatusCode::NO_CONTENT)
        } else {
            Err(ApiError::new(StatusCode::CONFLICT, "RECOVERY_DECIDED"))
        };
    }
    pending.decision = Some(input.approve);
    room.revision += 1;
    state.commit(room, None, true).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn display_link(
    State(state): State<Lobby>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    state.verify_host(&headers).await?;
    let mut room = state.inner.clone().lock_owned().await;
    if room.id != id {
        return Err(room_missing());
    }
    let key = token();
    room.display_key = Some(key.clone());
    state.commit(room, None, false).await?;
    Ok(Json(
        serde_json::json!({"path":format!("/display/{id}#display={key}")}),
    ))
}

pub async fn display_session(
    State(state): State<Lobby>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(input): Json<Start>,
) -> Result<Response, ApiError> {
    check_origin(&headers)?;
    let mut room = state.inner.clone().lock_owned().await;
    if room.id != id {
        return Err(room_missing());
    }
    if let Some(key) = room.display_session.as_ref()
        && room
            .display_claim
            .as_ref()
            .is_some_and(|claim| claim.matches(&input))
    {
        return Ok(display_session_response(&id, key));
    }
    if room.display_key.as_deref() != Some(input.secret.as_str()) {
        return Err(unauthorized());
    }
    room.display_key = None;
    room.display_claim = SessionClaim::from_request(input);
    let session = token();
    if let Some(replaced) = room.display_session.replace(session.clone()) {
        room.socket_attempts.remove(&Session::Display(replaced));
    }
    room.revision += 1;
    state.commit(room, None, true).await?;
    Ok(display_session_response(&id, &session))
}

fn display_session_response(id: &str, session: &str) -> Response {
    (
        StatusCode::NO_CONTENT,
        set_cookie("sg_display", session, &format!("/api/v1/rooms/{id}")),
    )
        .into_response()
}

#[derive(Default, Deserialize)]
pub struct Role {
    role: Option<String>,
    preflight: Option<bool>,
    diag: Option<String>,
}

impl Role {
    fn session(&self, headers: &HeaderMap) -> Result<Session, ApiError> {
        let host = || cookie(headers, "sg_host").map(|key| Session::Host(key.to_owned()));
        let player = || cookie(headers, "sg_player").map(|key| Session::Player(key.to_owned()));
        match self.role.as_deref() {
            Some("display") => {
                cookie(headers, "sg_display").map(|key| Session::Display(key.to_owned()))
            }
            Some("host") => host(),
            Some("player") => player(),
            None => host().or_else(player),
            Some(_) => return Err(ApiError::new(StatusCode::BAD_REQUEST, "INVALID_ROLE")),
        }
        .ok_or_else(unauthorized)
    }
}

pub async fn snapshot(
    State(state): State<Lobby>,
    Path(id): Path<String>,
    Query(role): Query<Role>,
    headers: HeaderMap,
) -> Result<Json<Snapshot>, ApiError> {
    Ok(Json(state.view(&id, &role.session(&headers)?).await?))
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
    let trace = SocketTrace {
        connection: Uuid::new_v4(),
        page: diagnostics::page_id(role.diag.as_deref()),
        role: session.role(),
    };
    let slot = tokio::time::timeout(SOCKET_ROOM_TIMEOUT, state.reserve_socket(&id, session))
        .await
        .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "ROOM_BUSY"))??;
    trace.log(&state.log, "socket.upgrade", "accepted");
    Ok(ws
        .max_message_size(32 * 1024)
        .max_frame_size(32 * 1024)
        .max_write_buffer_size(256 * 1024)
        .on_upgrade(move |socket| stream(socket, slot, id, trace)))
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

async fn send_frame(socket: &mut WebSocket, message: Message) -> Result<(), &'static str> {
    tokio::time::timeout(SOCKET_WRITE_TIMEOUT, socket.send(message))
        .await
        .map_err(|_| "write_timeout")?
        .map_err(|_| "write_failed")
}

fn session_close(error: ApiError) -> &'static str {
    if error.0 == StatusCode::NOT_FOUND {
        "room_ended"
    } else {
        "session_ended"
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
enum SocketControl {
    Ping,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ControlMessage {
    v: u8,
    kind: SocketControl,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum SocketMessage {
    Control(ControlMessage),
    Command(Command),
}

async fn stream(mut socket: WebSocket, mut slot: SocketSlot, id: String, trace: SocketTrace) {
    let state = slot.state.clone();
    trace.log(&state.log, "socket.open", "upgraded");
    let mut changes = state.changes.subscribe();
    let mut stopping = state.stopping.subscribe();
    let reason = if *stopping.borrow_and_update() {
        "server_shutdown"
    } else {
        socket_loop(
            &mut socket,
            &state,
            &id,
            &mut slot,
            &mut changes,
            &mut stopping,
        )
        .await
    };
    let close_code = match reason {
        "session_ended" => Some(4001),
        "room_ended" => Some(4002),
        "message_rate_limit" => Some(4008),
        "room_busy" => Some(1013),
        "server_shutdown" => Some(1001),
        _ => None,
    };
    if let Some(code) = close_code {
        let _ = send_frame(
            &mut socket,
            Message::Close(Some(CloseFrame {
                code,
                reason: reason.into(),
            })),
        )
        .await;
    }
    trace.log(&state.log, "socket.closed", reason);
}

#[derive(Serialize)]
struct SnapshotMessage<'a> {
    v: u8,
    kind: &'static str,
    revision: u64,
    payload: &'a Snapshot,
}

async fn socket_loop(
    socket: &mut WebSocket,
    state: &Lobby,
    id: &str,
    slot: &mut SocketSlot,
    changes: &mut watch::Receiver<u64>,
    stopping: &mut watch::Receiver<bool>,
) -> &'static str {
    if !matches!(&slot.session, Session::Player(_)) {
        match tokio::time::timeout(SOCKET_ROOM_TIMEOUT, slot.open(id)).await {
            Ok(Ok(())) => {}
            Ok(Err(error)) => return session_close(error),
            Err(_) => return "room_busy",
        }
    }
    let mut pending = true;
    let mut sent_revision = None;
    let mut last_seen = Instant::now();
    let mut messages = RateWindow::new(last_seen);
    let mut heartbeat = tokio::time::interval_at(
        tokio::time::Instant::now() + SOCKET_PING_INTERVAL,
        SOCKET_PING_INTERVAL,
    );
    heartbeat.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        if pending {
            changes.borrow_and_update();
            let view = match tokio::time::timeout(
                SOCKET_ROOM_TIMEOUT,
                state.view(id, &slot.session),
            )
            .await
            {
                Ok(Ok(view)) => view,
                Ok(Err(error)) => return session_close(error),
                Err(_) => return "room_busy",
            };
            let message = SnapshotMessage {
                v: 1,
                kind: "snapshot",
                revision: view.revision,
                payload: &view,
            };
            let Ok(text) = serde_json::to_string(&message) else {
                return "snapshot_encoding_failed";
            };
            if let Err(reason) = send_frame(socket, Message::Text(text.into())).await {
                return reason;
            }
            sent_revision = Some(view.revision);
            pending = false;
        }
        tokio::select! {
            _ = stopping.changed() => return "server_shutdown",
            change = changes.changed() => {
                if change.is_err() { return "revision_channel_closed"; }
                // The view may already include a change published while waiting for its lock.
                pending = Some(*changes.borrow_and_update()) != sent_revision;
            },
            _ = heartbeat.tick() => {
                if last_seen.elapsed() >= SOCKET_IDLE_TIMEOUT { return "heartbeat_timeout"; }
                if let Err(reason) = send_frame(socket, Message::Ping(Vec::new().into())).await { return reason; }
            },
            frame = socket.recv() => {
                let frame = match frame {
                    Some(Ok(Message::Close(_))) => return "peer_close",
                    None => return "stream_ended",
                    Some(Err(_)) => return "receive_failed",
                    Some(Ok(frame)) => frame,
                };
                last_seen = Instant::now();
                if !messages.take(last_seen, Duration::from_secs(1), MAX_MESSAGES_PER_SECOND) {
                    return "message_rate_limit";
                }
                if !slot.opened {
                    match tokio::time::timeout(SOCKET_ROOM_TIMEOUT, slot.open(id)).await {
                        Ok(Ok(())) => {}
                        Ok(Err(error)) => return session_close(error),
                        Err(_) => return "room_busy",
                    }
                }
                if let Message::Text(text) = frame {
                    let response = match serde_json::from_str::<SocketMessage>(&text) {
                        Ok(SocketMessage::Control(ControlMessage { v: 1, kind: SocketControl::Ping })) => {
                            serde_json::json!({"v":1,"kind":"pong"})
                        }
                        Ok(SocketMessage::Command(command)) => {
                            let id = command.id.clone();
                            match tokio::time::timeout(SOCKET_ROOM_TIMEOUT, state.command(&slot.session, command)).await {
                                Ok(Ok(revision)) => serde_json::json!({"v":1,"kind":"ack","id":id,"revision":revision}),
                                Ok(Err(code)) => serde_json::json!({"v":1,"kind":"error","id":id,"code":code}),
                                Err(_) => return "room_busy",
                            }
                        }
                        _ => serde_json::json!({"v":1,"kind":"error","code":"INVALID_COMMAND"}),
                    };
                    if let Err(reason) = send_frame(socket, Message::Text(response.to_string().into())).await { return reason; }
                }
            },
        }
    }
}

struct ImportProgress(Lobby, Uuid);
impl Drop for ImportProgress {
    fn drop(&mut self) {
        let state = self.0.clone();
        let generation = self.1;
        tokio::spawn(async move {
            let mut room = state.inner.lock().await;
            if room
                .active_import
                .as_ref()
                .is_some_and(|active| active.generation == generation)
            {
                room.active_import = None;
                room.import_progress = None;
                room.revision += 1;
                state.changes.send_replace(room.revision);
            }
        });
    }
}

fn report_import(
    state: &Lobby,
    room: &mut Room,
    generation: Uuid,
    percent: u8,
    topic: Option<(&str, usize, usize)>,
) -> Result<(), ApiError> {
    if !room
        .active_import
        .as_ref()
        .is_some_and(|active| active.generation == generation && !active.cancelled.is_cancelled())
    {
        return Err(ApiError::new(StatusCode::CONFLICT, "IMPORT_CANCELLED"));
    }
    let status = Some((
        percent,
        topic.map(|(name, _, _)| name.to_owned()),
        topic.map(|(_, index, count)| (index, count)),
    ));
    if room.import_progress != status {
        room.import_progress = status;
        room.revision += 1;
        state.changes.send_replace(room.revision);
    }
    Ok(())
}

pub async fn cancel_import(
    State(state): State<Lobby>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    state.verify_host(&headers).await?;
    let room = state.inner.clone().lock_owned().await;
    let active = room
        .active_import
        .as_ref()
        .filter(|active| active.id == id)
        .ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "IMPORT_NOT_ACTIVE"))?;
    active.cancelled.cancel();
    Ok(StatusCode::NO_CONTENT)
}

pub async fn load_pack(
    State(state): State<Lobby>,
    axum::Extension(trace): axum::Extension<crate::diagnostics::Operation>,
    headers: HeaderMap,
    body: axum::body::Body,
) -> Result<(StatusCode, Json<Snapshot>), ApiError> {
    let photos = state.photos.clone();
    state
        .replace_pack(
            &headers,
            trace,
            move |worker, generation, trace, permit| async move {
                let file = archive::receive_tracked(body, &photos, Some(&trace)).await?;
                {
                    let mut room = worker.inner.lock().await;
                    report_import(&worker, &mut room, generation, 32, None)?;
                }
                archive::prepare(move |check| {
                    let _permit = permit;
                    archive::decode_traced(
                        file,
                        &photos,
                        true,
                        check,
                        |percent, topic| {
                            check()?;
                            report_import(
                                &worker,
                                &mut worker.inner.blocking_lock(),
                                generation,
                                percent,
                                topic,
                            )
                        },
                        Some(&trace),
                    )
                })
                .await
            },
        )
        .await
}

impl Lobby {
    pub(crate) async fn replace_pack<F, Fut>(
        &self,
        headers: &HeaderMap,
        trace: crate::diagnostics::Operation,
        load: F,
    ) -> Result<(StatusCode, Json<Snapshot>), ApiError>
    where
        F: FnOnce(
                Lobby,
                Uuid,
                crate::diagnostics::Operation,
                Arc<tokio::sync::OwnedSemaphorePermit>,
            ) -> Fut
            + Send,
        Fut: std::future::Future<Output = Result<crate::pack::Draft, ApiError>> + Send,
    {
        self.verify_host(headers).await?;
        let permit = Arc::new(
            self.pack_import
                .clone()
                .try_acquire_owned()
                .map_err(|_| ApiError::new(StatusCode::CONFLICT, "IMPORT_BUSY"))?,
        );
        let import_id = trace.id();
        let cancelled = CancellationToken::new();
        let generation = Uuid::new_v4();
        let original_game = {
            let mut room = self.inner.clone().lock_owned().await;
            check_pack_replacement(&room)?;
            room.active_import = Some(ActiveImport {
                id: import_id,
                generation,
                cancelled: cancelled.clone(),
            });
            room.import_progress = None;
            room.game.as_ref().map(Game::phase_id)
        };
        let _progress = ImportProgress(self.clone(), generation);
        let prepare = async {
            let pack = load(self.clone(), generation, trace.clone(), permit.clone()).await?;
            trace.stage(
                "building_board",
                serde_json::json!({"topics":pack.topics.len()}),
            );
            {
                let mut room = self.inner.lock().await;
                report_import(self, &mut room, generation, 94, None)?;
            }
            let storage = self.storage.clone();
            let board_permit = permit.clone();
            archive::prepare(move |check| {
                let _permit = board_permit;
                check()?;
                let ids = pack_attachments(&pack);
                let board = Board::draw(
                    pack.clone(),
                    storage.history().map_err(|_| {
                        ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "PACK_CHECK_FAILED")
                    })?,
                );
                Ok((pack, board, ids))
            })
            .await
        };
        let (pack, board, ids) = tokio::select! {
            biased;
            _ = cancelled.cancelled() => return Err(ApiError::new(StatusCode::CONFLICT, "IMPORT_CANCELLED")),
            result = prepare => result?,
        };
        trace.stage("saving_lobby", serde_json::json!({"assets":ids.len()}));
        let id = {
            let mut room = self.inner.clone().lock_owned().await;
            if cancelled.is_cancelled() {
                return Err(ApiError::new(StatusCode::CONFLICT, "IMPORT_CANCELLED"));
            }
            check_pack_replacement(&room)?;
            if room.game.as_ref().map(Game::phase_id) != original_game {
                return Err(ApiError::new(StatusCode::CONFLICT, "GAME_CHANGED"));
            }
            room.active_import = None;
            room.import_progress = None;
            room.game = Some(Game::new(board));
            room.pack_name = Some(pack.title.clone());
            room.pack = Some(Arc::new(pack));
            room.pack_photos = ids;
            room.revision += 1;
            let id = room.id.clone();
            self.commit(room, None, true).await?;
            id
        };
        let view = self.view(&id, &Role::default().session(headers)?).await?;
        trace.stage("lobby_ready", serde_json::json!({"revision":view.revision}));
        Ok((StatusCode::CREATED, Json(view)))
    }
}

fn check_pack_replacement(room: &Room) -> Result<(), ApiError> {
    if room
        .game
        .as_ref()
        .is_some_and(|game| !game.accepting_players() && !game.finished())
    {
        return Err(ApiError::new(StatusCode::CONFLICT, "GAME_ACTIVE"));
    }
    Ok(())
}

fn pack_attachments(pack: &crate::pack::Draft) -> HashMap<String, PackAttachment> {
    let mut ids = HashMap::<String, PackAttachment>::new();
    for topic in pack
        .active_topics()
        .chain(pack.warmup.topics.iter().filter(|topic| !topic.hidden))
        .chain(&pack.final_topic)
        .filter(|topic| !topic.name.trim().is_empty())
    {
        for (index, card) in topic.questions.iter().enumerate() {
            if !card.ready_for(topic.quiz_count) {
                continue;
            }
            for (side, photo, mime) in [
                ("вопрос", &card.prompt_photo, &card.prompt_mime),
                ("ответ", &card.answer_photo, &card.answer_mime),
            ] {
                if let Some(id) = photo {
                    let attachment = ids.entry(id.clone()).or_default();
                    attachment.mime.clone_from(mime);
                    attachment.cards.push(format!(
                        "{} · Карточка {} · {side}",
                        topic.name,
                        index + 1
                    ));
                }
            }
        }
    }
    ids
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloseLobby {
    phase_id: Uuid,
}

pub async fn close_lobby(
    State(state): State<Lobby>,
    Path(id): Path<String>,
    headers: HeaderMap,
    Json(input): Json<CloseLobby>,
) -> Result<StatusCode, ApiError> {
    check_origin(&headers)?;
    let host = Session::Host(
        cookie(&headers, "sg_host")
            .ok_or_else(unauthorized)?
            .to_owned(),
    );
    let _permit = state
        .pack_import
        .clone()
        .try_acquire_owned()
        .map_err(|_| ApiError::new(StatusCode::CONFLICT, "IMPORT_BUSY"))?;
    let mut room = state.inner.clone().lock_owned().await;
    room.validate_session(&id, &host)?;
    if !room
        .game
        .as_ref()
        .is_some_and(|g| g.accepting_players() && g.phase_id() == input.phase_id)
    {
        return Err(ApiError::new(StatusCode::CONFLICT, "GAME_CHANGED"));
    }
    room.id = token();
    room.socket_attempts
        .retain(|session, _| matches!(session, Session::Host(_)));
    room.recovery_attempts = RateWindow::new(Instant::now());
    room.game = None;
    room.pack = None;
    room.pack_name = None;
    room.pack_photos.clear();
    room.import_progress = None;
    room.seats.clear();
    room.join_attempts.clear();
    room.recovery.clear();
    room.requests.clear();
    room.display_key = None;
    room.display_session = None;
    room.display_claim = None;
    room.revision += 1;
    state.commit(room, None, true).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn reset_game(
    State(state): State<Lobby>,
    Path(id): Path<String>,
    headers: HeaderMap,
) -> Result<StatusCode, ApiError> {
    state.verify_host(&headers).await?;
    let permit = state
        .pack_import
        .clone()
        .try_acquire_owned()
        .map_err(|_| ApiError::new(StatusCode::CONFLICT, "IMPORT_BUSY"))?;
    let (pack, finished_game) = {
        let room = state.inner.clone().lock_owned().await;
        if room.id != id {
            return Err(room_missing());
        }
        let game = room
            .game
            .as_ref()
            .filter(|game| game.finished())
            .ok_or_else(|| ApiError::new(StatusCode::CONFLICT, "GAME_ACTIVE"))?;
        (room.pack.clone().ok_or_else(room_missing)?, game.phase_id())
    };
    let storage = state.storage.clone();
    let (board, _permit) = tokio::task::spawn_blocking(move || {
        storage
            .history()
            .map(|history| (Board::draw((*pack).clone(), history), permit))
    })
    .await
    .ok()
    .and_then(Result::ok)
    .ok_or_else(|| ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "PACK_CHECK_FAILED"))?;
    let mut room = state.inner.clone().lock_owned().await;
    if room.game.as_ref().map(Game::phase_id) != Some(finished_game) {
        return Err(ApiError::new(StatusCode::CONFLICT, "GAME_CHANGED"));
    }
    room.game = Some(Game::new(board));
    room.revision += 1;
    state.commit(room, None, true).await?;
    Ok(StatusCode::NO_CONTENT)
}

pub async fn media(
    State(state): State<Lobby>,
    Path((room, id)): Path<(String, String)>,
    Query(role): Query<Role>,
    headers: HeaderMap,
) -> Result<Response, ApiError> {
    let session = role.session(&headers)?;
    {
        let inner = state.inner.clone().lock_owned().await;
        if inner.id != room {
            return Err(room_missing());
        }
        let is_host = match &session {
            Session::Host(key) if inner.host_session.as_ref() == Some(key) => true,
            Session::Player(key) if inner.seats.contains_key(key) => false,
            Session::Display(key) if inner.display_session.as_ref() == Some(key) => false,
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

#[derive(Deserialize)]
pub struct JournalQuery {
    offset: Option<u64>,
}

pub async fn journal(
    State(state): State<Lobby>,
    Path(id): Path<String>,
    Query(query): Query<JournalQuery>,
    headers: HeaderMap,
) -> Result<Json<Vec<serde_json::Value>>, ApiError> {
    state.verify_host(&headers).await?;
    let (game, count) = {
        let room = state.inner.lock().await;
        if room.id != id {
            return Err(room_missing());
        }
        room.game.as_ref().ok_or_else(room_missing)?.journal_info()
    };
    let permit = state
        .journal_reads
        .clone()
        .try_acquire_owned()
        .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "ROOM_BUSY"))?;
    let offset = query
        .offset
        .unwrap_or_else(|| count.saturating_sub(1) / JOURNAL_PAGE * JOURNAL_PAGE);
    let entries = tokio::task::spawn_blocking(move || {
        let _permit = permit;
        state.storage.journal(game, offset.min(count))
    })
    .await
    .ok()
    .and_then(Result::ok)
    .ok_or_else(|| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "ROOM_STORAGE_UNAVAILABLE"))?;
    Ok(Json(entries))
}

#[derive(Default, Deserialize)]
pub struct CheckQuery {
    probe: Option<bool>,
}

pub async fn check_pack(
    State(state): State<Lobby>,
    Path(id): Path<String>,
    Query(query): Query<CheckQuery>,
    axum::Extension(operation): axum::Extension<crate::diagnostics::Operation>,
    headers: HeaderMap,
) -> Result<Json<serde_json::Value>, ApiError> {
    state.verify_host(&headers).await?;
    let permit = Arc::new(
        state
            .pack_check
            .clone()
            .try_acquire_owned()
            .map_err(|_| ApiError::new(StatusCode::CONFLICT, "PACK_CHECK_BUSY"))?,
    );
    let photos = {
        let room = state.inner.clone().lock_owned().await;
        if room.id != id || room.pack_name.is_none() {
            return Err(room_missing());
        }
        room.pack_photos.clone()
    };
    let total = photos.len();
    let deep = query.probe == Some(true);
    operation.stage(
        "checking_media",
        serde_json::json!({"checked":0,"total":total,"deep":deep}),
    );
    let mut checks = futures_stream::iter(photos)
        .map(|(id, attachment)| {
            let folder = state.photos.clone();
            let permit = permit.clone();
            async move {
                archive::prepare(move |check| {
                    let _permit = permit;
                    let loaded = if deep {
                        assets::inspect(&folder, &id, check)
                    } else {
                        assets::inspect_cached(&folder, &id, check)
                    };
                    Ok((id, attachment, loaded))
                })
                .await
            }
        })
        .buffer_unordered(4);
    let mut result = tokio::time::timeout(Duration::from_secs(120), async {
        let mut issues = Vec::new();
        let mut media = Vec::new();
        let mut checked = 0;
        while let Some(result) = checks.next().await {
            match result? {
                (id, attachment, Ok(asset)) if id == asset.id => {
                    if query.probe == Some(true) {
                        media.push(serde_json::json!({"id":id,"mime":asset.mime,"cards":attachment.cards}));
                    }
                }
                (id, attachment, result) => {
                    operation.stage("media_check_failed", serde_json::json!({
                        "assetId":id,"mime":attachment.mime, "code":result.err().map_or("MEDIA_HASH_MISMATCH", |error| error.1)
                    }));
                    issues.push(serde_json::json!({"id": id, "cards": attachment.cards, "mime": attachment.mime, "code": "MEDIA_UNREADABLE"}))
                }
            }
            checked += 1;
            if checked % 25 == 0 || checked == total {
                operation.stage("checking_media", serde_json::json!({"checked":checked,"total":total,"issues":issues.len()}));
            } else {
                operation.checkpoint("checking_media", serde_json::json!({"checked":checked,"total":total,"issues":issues.len()}));
            }
        }
        Ok::<_, ApiError>(serde_json::json!({"total":total,"issues":issues,"media":media}))
    }).await.map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "PREPARATION_TIMEOUT"))??;
    if query.probe != Some(true)
        && let Some(fields) = result.as_object_mut()
    {
        fields.remove("media");
    }
    Ok(Json(result))
}
