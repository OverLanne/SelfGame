mod layout;
use crate::{
    archive, assets,
    diagnostics::Operation,
    lobby::{ApiError, Lobby},
    media_compaction::{Quality, Variant, Variants},
    pack::{Difficulty, Draft, Question, Topic, TopicMode},
};
use axum::{
    Extension, Json, Router,
    body::Body,
    extract::{Path, Query, State},
    http::{HeaderMap, StatusCode},
    response::IntoResponse,
    routing::{get, post},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    fs::File,
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore};
use uuid::Uuid;

#[derive(Clone)]
struct Store {
    lobby: Lobby,
    path: PathBuf,
    photos: PathBuf,
    media_types: Arc<Mutex<HashMap<String, &'static str>>>,
    writer: Arc<Semaphore>,
    readers: Arc<Semaphore>,
    archives: Arc<Semaphore>,
    downloads: Arc<Semaphore>,
    prepared: Arc<Mutex<HashMap<Uuid, PreparedExport>>>,
    variants: Arc<Variants>,
    imports: Arc<Mutex<HashMap<Uuid, Operation>>>,
}

struct DraftImport(Arc<Mutex<HashMap<Uuid, Operation>>>, Uuid);
impl Drop for DraftImport {
    fn drop(&mut self) {
        self.0.lock().unwrap().remove(&self.1);
    }
}

struct PreparedExport {
    draft: Uuid,
    file: File,
    size: u64,
    filename: String,
    permit: OwnedSemaphorePermit,
    operation: Operation,
}

pub fn routes(lobby: Lobby, path: PathBuf, photos: PathBuf) -> Router {
    let variants = Variants::new(photos.join(".variants-v1"), photos.clone());
    let store = Store {
        lobby,
        path,
        photos,
        media_types: Arc::default(),
        writer: Arc::new(Semaphore::new(1)),
        readers: Arc::new(Semaphore::new(4)),
        archives: Arc::new(Semaphore::new(2)),
        downloads: Arc::new(Semaphore::new(2)),
        prepared: Arc::default(),
        variants: Arc::new(variants),
        imports: Arc::default(),
    };
    Router::new()
        .route("/api/v1/drafts", post(create).get(list))
        .route("/api/v1/drafts/{id}", get(read).patch(update))
        .route("/api/v1/drafts/{id}/exports", post(export))
        .route("/api/v1/drafts/{id}/play", post(play))
        .route(
            "/api/v1/drafts/{id}/exports/{ticket}",
            get(download).head(download_metadata),
        )
        .route("/api/v1/drafts/{id}/assets", post(upload_photo))
        .route("/api/v1/drafts/{id}/assets/{photo}", get(preview_photo))
        .route("/api/v1/drafts/import", post(import))
        .route("/api/v1/drafts/import/{operation}", get(import_status))
        .route(
            "/api/v1/drafts/{id}/questions/{question}",
            get(read_question),
        )
        .with_state(store)
}

fn invalid() -> ApiError {
    ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "INVALID_EDIT")
}
fn missing() -> ApiError {
    ApiError::new(StatusCode::NOT_FOUND, "DRAFT_ITEM_NOT_FOUND")
}
fn database(error: impl std::fmt::Display) -> ApiError {
    eprintln!("Ошибка хранения черновика: {error}");
    ApiError::new(StatusCode::INTERNAL_SERVER_ERROR, "STORAGE_ERROR")
}

impl Store {
    fn prepare_media(&self, id: &str, mime: Option<&str>, compact: bool, operation: &Operation) {
        if mime == Some("video/mp4") {
            self.variants.schedule(id, Variant::Faststart, operation);
        }
        if compact {
            self.variants.schedule(id, Variant::Compact, operation);
        }
    }

    fn prepare_draft_media(&self, draft: &Draft, operation: &Operation) {
        let timed = draft.timed_photo_ids();
        let mut seen = std::collections::HashSet::new();
        for card in draft
            .topics
            .iter()
            .chain(&draft.warmup.topics)
            .chain(&draft.final_topic)
            .filter(|topic| !topic.hidden)
            .flat_map(|topic| {
                topic
                    .questions
                    .iter()
                    .filter(|question| question.ready_for(topic.quiz_count))
            })
        {
            for (id, mime) in [
                (&card.prompt_photo, &card.prompt_mime),
                (&card.answer_photo, &card.answer_mime),
            ] {
                if let Some(id) = id.as_deref().filter(|id| seen.insert(*id)) {
                    self.prepare_media(id, mime.as_deref(), !timed.contains(id), operation);
                }
            }
        }
    }

    async fn archive_slot(&self, headers: &HeaderMap) -> Result<OwnedSemaphorePermit, ApiError> {
        self.lobby.verify_host(headers).await?;
        self.archives
            .clone()
            .try_acquire_owned()
            .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "DRAFT_BUSY"))
    }

    async fn access<T: Send + 'static>(
        &self,
        headers: HeaderMap,
        write: bool,
        operation: impl FnOnce(Connection, &Store) -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError> {
        self.lobby.verify_host(&headers).await?;
        let pool = if write { &self.writer } else { &self.readers };
        let permit = tokio::time::timeout(Duration::from_secs(5), pool.clone().acquire_owned())
            .await
            .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "DRAFT_BUSY"))?
            .map_err(database)?;
        let store = self.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let conn = Connection::open(&store.path).map_err(database)?;
            conn.busy_timeout(Duration::from_secs(3))
                .map_err(database)?;
            operation(conn, &store)
        })
        .await
        .map_err(database)?
    }

    fn load(&self, db: &Connection, id: Uuid) -> Result<Draft, ApiError> {
        let body: Option<String> = db
            .query_row(
                "SELECT body FROM drafts WHERE id = ?",
                [id.to_string()],
                |row| row.get(0),
            )
            .optional()
            .map_err(database)?;
        let mut draft: Draft =
            serde_json::from_str(&body.ok_or_else(missing)?).map_err(database)?;
        layout::normalize(&mut draft);
        // Asset IDs are content hashes. Avoid re-reading each header on every edit.
        fix_media_types(&mut draft, |id| {
            if let Some(mime) = self.media_types.lock().ok()?.get(id).copied() {
                return Some(mime);
            }
            let mime = assets::media_type(&self.photos, id).ok()?;
            let mut cache = self.media_types.lock().ok()?;
            if cache.len() >= 8192 {
                cache.clear();
            }
            cache.insert(id.to_owned(), mime);
            Some(mime)
        });
        Ok(draft)
    }
}

// Old drafts could identify AVIF as MP4 or MKV as WebM. Correct the view
// without writing the user's draft until the next ordinary edit.
fn fix_media_types(draft: &mut Draft, mut detect: impl FnMut(&str) -> Option<&'static str>) {
    for card in draft
        .topics
        .iter_mut()
        .chain(&mut draft.warmup.topics)
        .chain(&mut draft.final_topic)
        .flat_map(|t| &mut t.questions)
    {
        for (id, mime, clip, prompt) in [
            (
                &card.prompt_photo,
                &mut card.prompt_mime,
                &mut card.prompt_clip,
                true,
            ),
            (
                &card.answer_photo,
                &mut card.answer_mime,
                &mut card.answer_clip,
                false,
            ),
        ] {
            if !matches!(mime.as_deref(), None | Some("video/mp4" | "video/webm")) {
                continue;
            }
            let Some(actual) = id.as_deref().and_then(&mut detect) else {
                continue;
            };
            if mime.as_deref() != Some(actual) {
                *mime = Some(actual.into());
                if assets::is_picture(actual) {
                    *clip = None;
                    if prompt {
                        card.cutoff_ms = None;
                    }
                }
            }
        }
    }
}

fn view(draft: Draft) -> Value {
    let progress = draft.progress();
    view_with_progress(draft, progress)
}

fn view_with_progress(draft: Draft, progress: crate::pack::Progress) -> Value {
    let themes_ready = draft.themes_ready();
    let ready = draft.ready_with_progress(&progress, themes_ready);
    let quotas: Vec<_> = (0..draft.rounds.len())
        .map(|index| draft.quota(index))
        .collect();
    let (round_sizes, automatic_distribution) = layout::preview(&draft);
    let playable_count = if ready {
        Some(draft.active_topics().count())
    } else {
        draft.playable_topics().map(|ids| ids.len())
    };
    json!({"playableCount":playable_count,"roundSizes":round_sizes,"automaticDistribution":automatic_distribution,"draftId":draft.id,"revision":draft.revision,"progress":progress,"themesReady":themes_ready,
        "ready":ready,"warmupReady":draft.warmup.ready(),"roundQuotas":quotas,"poolQuota":draft.pool_quota(),"draft":draft})
}

#[derive(Deserialize)]
struct Create {
    #[serde(default)]
    title: String,
}

async fn create(
    State(store): State<Store>,
    headers: HeaderMap,
    Json(input): Json<Create>,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    let result = store
        .access(headers, true, move |db, _| {
            let draft = Draft::new(trim_limit(input.title, 120)?);
            db.execute(
                "INSERT INTO drafts(id, body, summary) VALUES (?, ?, ?)",
                params![
                    draft.id.to_string(),
                    serde_json::to_string(&draft).map_err(database)?,
                    serde_json::to_string(&Summary::of(&draft)).map_err(database)?,
                ],
            )
            .map_err(database)?;
            Ok(view(draft))
        })
        .await?;
    Ok((StatusCode::CREATED, Json(result)))
}

async fn read(
    State(store): State<Store>,
    Path(id): Path<Uuid>,
    Extension(operation): Extension<Operation>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    store
        .access(headers, false, move |db, store| {
            let draft = store.load(&db, id)?;
            store.prepare_draft_media(&draft, &operation);
            Ok(Json(view(draft)))
        })
        .await
}

async fn read_question(
    State(store): State<Store>,
    Path((id, question)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<Json<Question>, ApiError> {
    store
        .access(headers, false, move |db, store| {
            let draft = store.load(&db, id)?;
            draft
                .topics
                .into_iter()
                .chain(draft.warmup.topics)
                .chain(draft.final_topic)
                .flat_map(|topic| topic.questions)
                .find(|item| item.id == question)
                .map(Json)
                .ok_or_else(missing)
        })
        .await
}

#[derive(Deserialize, Serialize)]
struct Summary {
    id: Uuid,
    title: String,
    rounds: usize,
    progress: crate::pack::Progress,
}

impl Summary {
    fn of(draft: &Draft) -> Self {
        Self {
            id: draft.id,
            title: draft.title.clone(),
            rounds: draft.rounds.len(),
            progress: draft.progress(),
        }
    }
}

#[derive(Deserialize)]
pub struct LibraryQuery {
    offset: Option<u32>,
    ids: Option<String>,
}

#[derive(Serialize)]
struct LibraryPage {
    drafts: Vec<Summary>,
    more: bool,
}

fn draft_summary(summary: Option<String>, draft: Option<String>) -> Result<Summary, ApiError> {
    match summary {
        Some(summary) => serde_json::from_str(&summary).map_err(database),
        None => serde_json::from_str(&draft.ok_or_else(missing)?)
            .map(|draft| Summary::of(&draft))
            .map_err(database),
    }
}

async fn list(
    State(store): State<Store>,
    Query(query): Query<LibraryQuery>,
    headers: HeaderMap,
) -> Result<Json<LibraryPage>, ApiError> {
    store
        .access(headers, false, move |db, _| {
            if let Some(ids) = query.ids {
                let mut statement = db.prepare(
                    "SELECT summary, CASE WHEN summary IS NULL THEN body END FROM drafts WHERE id=?"
                ).map_err(database)?;
                let drafts = ids
                    .split(',')
                    .take(8)
                    .filter_map(|id| Uuid::parse_str(id).ok())
                    .map(|id| {
                        statement
                            .query_row([id.to_string()], |row| Ok((row.get(0)?, row.get(1)?)))
                            .optional()
                            .map_err(database)
                            .and_then(|row| {
                                row.map(|(summary, body)| draft_summary(summary, body))
                                    .transpose()
                            })
                    })
                    .filter_map(Result::transpose)
                    .collect::<Result<_, _>>()?;
                return Ok(Json(LibraryPage {
                    drafts,
                    more: false,
                }));
            }
            let mut statement = db
                .prepare(
                    "SELECT summary, CASE WHEN summary IS NULL THEN body END FROM drafts
                          ORDER BY updated_at DESC, rowid DESC LIMIT 21 OFFSET ?",
                )
                .map_err(database)?;
            let bodies = statement
                .query_map([query.offset.unwrap_or_default()], |row| {
                    Ok((row.get(0)?, row.get(1)?))
                })
                .map_err(database)?;
            let mut summaries = bodies
                .map(|row| {
                    let (summary, body) = row.map_err(database)?;
                    draft_summary(summary, body)
                })
                .collect::<Result<Vec<_>, ApiError>>()?;
            let more = summaries.len() > 20;
            summaries.truncate(20);
            Ok(Json(LibraryPage {
                drafts: summaries,
                more,
            }))
        })
        .await
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Update {
    operation_id: Uuid,
    base_revision: u64,
    #[serde(flatten)]
    edit: Edit,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TopicEdit {
    single_answer: Option<bool>,
    topic_id: Uuid,
    slot: Option<usize>,
    round_id: Option<Uuid>,
    name: String,
}

#[derive(Deserialize)]
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type",
    content = "payload"
)]
enum Edit {
    SetFinalConfig(crate::pack::FinalConfig),
    SetFinalQuestion {
        question_id: Option<Uuid>,
    },
    SetTopicRules {
        topic_id: Uuid,
        hidden: bool,
        single_answer: bool,
        favorite: Option<bool>,
        exclude_from_rounds: Option<bool>,
        double_points: Option<bool>,
        quiz_count: usize,
    },
    HideTopic {
        topic_id: Uuid,
        hidden: bool,
    },
    MoveTopic {
        topic_id: Uuid,
        from_round_id: Uuid,
        to_round_id: Uuid,
    },
    ReorderTopics {
        round_id: Option<Uuid>,
        slots: Vec<Option<Uuid>>,
    },
    CompactTopics {
        round_id: Option<Uuid>,
    },
    SetWarmup(crate::pack::Warmup),
    SetInfo {
        title: String,
    },
    SetRounds {
        count: usize,
        topics_per_round: Option<usize>,
        questions_per_topic: Option<usize>,
        #[serde(default)]
        confirm: bool,
    },
    SetTopicMode {
        mode: TopicMode,
    },
    UpsertTopic(TopicEdit),
    UpsertTopics {
        topics: Vec<TopicEdit>,
    },
    RemoveTopic {
        topic_id: Uuid,
        #[serde(default)]
        confirm: bool,
    },
    UpsertQuestion {
        single_answer: Option<bool>,
        special_final: Option<bool>,
        #[serde(default)]
        pack_final: bool,
        final_hints: Option<[String; 3]>,
        topic_id: Uuid,
        question_id: Uuid,
        difficulty: Difficulty,
        slot: Option<usize>,
        prompt: Option<String>,
        answer: Option<String>,
        prompt_explanation: Option<String>,
        explanation: Option<String>,
        text_styles: Option<Box<crate::pack::QuestionTextStyles>>,
        quiz: Option<crate::pack::QuizAnswers>,
    },
    SetPhoto {
        question_id: Uuid,
        answer: bool,
        photo_id: Option<String>,
        prompt_clip: Option<crate::pack::MediaClip>,
        answer_clip: Option<crate::pack::MediaClip>,
    },
    SwapMedia {
        question_id: Uuid,
    },
    SetMediaClips {
        question_id: Uuid,
        prompt_clip: Option<crate::pack::MediaClip>,
        answer_clip: Option<crate::pack::MediaClip>,
    },
    SetCutoff {
        question_id: Uuid,
        cutoff_ms: Option<u64>,
    },
    RemoveQuestion {
        question_id: Uuid,
        #[serde(default)]
        confirm: bool,
    },
    SetCursor {
        question_id: Option<Uuid>,
    },
}

fn trim_limit(value: String, max: usize) -> Result<String, ApiError> {
    let trimmed = value.trim();
    if trimmed.chars().count() > max {
        return Err(invalid());
    }
    Ok(trimmed.to_owned())
}

fn confirm_required() -> ApiError {
    ApiError::new(StatusCode::CONFLICT, "CONFIRMATION_REQUIRED")
}

fn edit(draft: &mut Draft, operation: Edit) -> Result<(), ApiError> {
    let pooled_before = draft.topic_mode == TopicMode::SharedPool;
    let before = pooled_before.then(|| layout::signature(draft));
    let previous_final = draft
        .topics
        .iter()
        .flat_map(|t| &t.questions)
        .find(|q| q.special_final)
        .map(|q| q.id);
    match operation {
        Edit::SetFinalConfig(mut config) => {
            for hint in &mut config.hints {
                *hint = trim_limit(std::mem::take(hint), 300)?;
            }
            draft.final_config = config;
        }
        Edit::SetFinalQuestion { question_id } => {
            draft.final_config.source = crate::pack::FinalSource::Reserve;
            if let Some(id) = question_id
                && !draft.active_topics().any(|topic| {
                    topic.questions.iter().any(|q| {
                        q.id == id
                            && q.final_hints.is_none()
                            && q.difficulty == Difficulty::Hard
                            && q.ready_for(topic.quiz_count)
                    })
                })
            {
                return Err(invalid());
            }
            for q in draft
                .topics
                .iter_mut()
                .flat_map(|topic| &mut topic.questions)
            {
                q.special_final = Some(q.id) == question_id;
            }
        }
        Edit::SetWarmup(mut warmup) => {
            if !warmup.valid(&draft.topics, &draft.rounds) {
                return Err(invalid());
            }
            // Attachment metadata belongs to the asset/import paths, not the text editor.
            let existing: std::collections::HashMap<_, _> = draft
                .warmup
                .topics
                .iter()
                .flat_map(|t| &t.questions)
                .map(|q| (q.id, q))
                .collect();
            for q in warmup.topics.iter_mut().flat_map(|t| &mut t.questions) {
                let original = existing.get(&q.id);
                q.prompt_photo = original.and_then(|q| q.prompt_photo.clone());
                q.prompt_mime = original.and_then(|q| q.prompt_mime.clone());
                q.answer_photo = original.and_then(|q| q.answer_photo.clone());
                q.answer_mime = original.and_then(|q| q.answer_mime.clone());
                q.prompt_clip = original.and_then(|q| q.prompt_clip);
                q.answer_clip = original.and_then(|q| q.answer_clip);
                q.cutoff_ms = original.and_then(|q| q.cutoff_ms);
            }
            draft.warmup = warmup;
        }
        Edit::SetInfo { title } => draft.title = trim_limit(title, 120)?,
        Edit::SetRounds {
            count,
            topics_per_round,
            questions_per_topic,
            confirm,
        } => {
            if let Some(size) = questions_per_topic {
                if !crate::pack::QUESTION_RANGE.contains(&size) {
                    return Err(invalid());
                }
                draft.questions_per_topic = size;
            }
            if let Some(size) = topics_per_round {
                if !crate::pack::TOPIC_RANGE.contains(&size) {
                    return Err(invalid());
                }
                draft.topics_per_round = size;
            }
            if !(1..=20).contains(&count) {
                return Err(invalid());
            }
            if pooled_before && count != draft.rounds.len() {
                layout::forget_groups(draft);
            }
            if count < draft.rounds.len() {
                let cut = &draft.rounds[count..];
                let affected = |topic: &Topic| topic.round_id.is_some_and(|id| cut.contains(&id));
                if draft.topics.iter().any(affected) && !confirm {
                    return Err(confirm_required());
                }
                let mut hidden = draft.rounds.split_off(count);
                hidden.append(&mut draft.hidden_rounds);
                draft.hidden_rounds = hidden;
            }
            let restore = count
                .saturating_sub(draft.rounds.len())
                .min(draft.hidden_rounds.len());
            if pooled_before && restore > 0 {
                layout::append_restored(draft, restore);
            }
            draft.rounds.extend(draft.hidden_rounds.drain(..restore));
            draft.rounds.resize_with(count, Uuid::new_v4);
        }
        Edit::SetTopicRules {
            topic_id,
            hidden,
            single_answer,
            favorite,
            exclude_from_rounds,
            double_points,
            quiz_count,
        } => {
            if quiz_count == 1 || quiz_count > 100 {
                return Err(invalid());
            }
            let topic = draft
                .topics
                .iter_mut()
                .find(|t| t.id == topic_id)
                .ok_or_else(missing)?;
            topic.hidden = hidden;
            if draft.topic_mode == TopicMode::SharedPool {
                if favorite == Some(true) && exclude_from_rounds == Some(true) {
                    return Err(invalid());
                }
                topic.favorite =
                    favorite.unwrap_or(topic.favorite) && exclude_from_rounds != Some(true);
                topic.exclude_from_rounds = exclude_from_rounds
                    .unwrap_or(topic.exclude_from_rounds)
                    && favorite != Some(true);
            }
            if let Some(value) = double_points {
                topic.double_points = value;
            }
            topic.single_answer = single_answer;
            topic.quiz_count = quiz_count;
        }
        Edit::SetTopicMode { mode } => layout::switch(draft, mode),
        Edit::MoveTopic {
            topic_id,
            from_round_id,
            to_round_id,
        } => {
            if !layout::move_topic(draft, topic_id, from_round_id, to_round_id) {
                return Err(invalid());
            }
        }
        Edit::UpsertTopic(TopicEdit {
            single_answer,
            topic_id,
            slot,
            round_id,
            name,
        }) => {
            let name = trim_limit(name, 120)?;
            if round_id.is_some_and(|id| !draft.rounds.contains(&id)) {
                return Err(invalid());
            }
            let pooled = draft.topic_mode == TopicMode::SharedPool;
            if !pooled && round_id.is_none() {
                return Err(invalid());
            }
            if let Some(position) = slot
                && (position >= 200
                    || draft.topics.iter().any(|topic| {
                        topic.id != topic_id
                            && !topic
                                .round_id
                                .is_some_and(|id| draft.hidden_rounds.contains(&id))
                            && if pooled {
                                topic.pool_slot == slot
                            } else {
                                topic.round_id == round_id && topic.round_slot == slot
                            }
                    }))
            {
                return Err(invalid());
            }
            if let Some(topic) = draft.topics.iter_mut().find(|topic| topic.id == topic_id) {
                if !pooled && topic.round_id != round_id {
                    return Err(invalid());
                }
                if slot.is_some() {
                    if pooled {
                        topic.pool_slot = slot;
                    } else {
                        topic.round_slot = slot;
                    }
                }
                if let Some(single_answer) = single_answer {
                    topic.single_answer = single_answer;
                }
                topic.name = name;
            } else {
                if draft.topics.len() >= 200 {
                    return Err(invalid());
                }
                draft.topics.push(Topic {
                    quiz_count: 0,
                    hidden: false,
                    single_answer: single_answer.unwrap_or(false),
                    favorite: false,
                    exclude_from_rounds: false,
                    double_points: false,
                    id: topic_id,
                    round_id: if pooled { None } else { round_id },
                    round_slot: if pooled { None } else { slot },
                    pool_slot: if pooled { slot } else { None },
                    name,
                    questions: Vec::new(),
                });
            }
        }
        Edit::UpsertTopics { topics } => {
            if topics.is_empty() || topics.len() > 200 {
                return Err(invalid());
            }
            for topic in topics {
                edit(draft, Edit::UpsertTopic(topic))?;
            }
        }
        Edit::HideTopic { topic_id, hidden } => {
            draft
                .topics
                .iter_mut()
                .chain(&mut draft.warmup.topics)
                .find(|t| t.id == topic_id)
                .ok_or_else(missing)?
                .hidden = hidden;
        }
        Edit::ReorderTopics { round_id, slots } => {
            let pooled = draft.topic_mode == TopicMode::SharedPool;
            if slots.is_empty()
                || slots.len() > 200
                || pooled != round_id.is_none()
                || round_id.is_some_and(|id| !draft.rounds.contains(&id))
            {
                return Err(invalid());
            }
            let mut positions = HashMap::new();
            for (index, id) in slots.into_iter().enumerate() {
                if let Some(id) = id
                    && positions.insert(id, index).is_some()
                {
                    return Err(invalid());
                }
            }
            // Only accept a full permutation of this group, including hidden topics.
            let group: Vec<_> = draft
                .topics
                .iter_mut()
                .filter(|t| {
                    if pooled {
                        !t.round_id
                            .is_some_and(|id| draft.hidden_rounds.contains(&id))
                    } else {
                        t.round_id == round_id
                    }
                })
                .collect();
            if group.len() != positions.len()
                || group.iter().any(|t| !positions.contains_key(&t.id))
            {
                return Err(invalid());
            }
            for topic in group {
                let slot = Some(positions[&topic.id]);
                if pooled {
                    topic.pool_slot = slot;
                } else {
                    topic.round_slot = slot;
                }
            }
        }
        Edit::CompactTopics { round_id } => {
            let pooled = draft.topic_mode == TopicMode::SharedPool;
            let included = |t: &Topic| {
                !t.round_id
                    .is_some_and(|id| draft.hidden_rounds.contains(&id))
                    && (pooled || t.round_id == round_id)
            };
            draft.topics.retain(|t| !included(t) || !layout::empty(t));
            layout::compact(draft, if pooled { None } else { round_id });
        }
        Edit::RemoveTopic { topic_id, confirm } => {
            let topic = draft
                .topics
                .iter()
                .find(|t| t.id == topic_id)
                .ok_or_else(missing)?;
            let pooled = draft.topic_mode == TopicMode::SharedPool;
            let group = draft
                .topics
                .iter()
                .filter(|t| {
                    !t.round_id
                        .is_some_and(|id| draft.hidden_rounds.contains(&id))
                        && (pooled || t.round_id == topic.round_id)
                })
                .count();
            let minimum = draft.topics_per_round * if pooled { draft.rounds.len() } else { 1 };
            if group <= minimum || !topic.name.is_empty() || !confirm {
                return Err(invalid());
            }
            let round_id = topic.round_id;
            draft.topics.retain(|t| t.id != topic_id);
            edit(draft, Edit::CompactTopics { round_id })?;
        }
        Edit::UpsertQuestion {
            single_answer,
            special_final,
            pack_final,
            mut final_hints,
            topic_id,
            question_id,
            difficulty,
            slot,
            prompt,
            answer,
            prompt_explanation,
            explanation,
            text_styles,
            quiz,
        } => {
            if final_hints.is_some()
                && (difficulty != Difficulty::Hard
                    || slot.is_some()
                    || special_final == Some(true)
                    || quiz.is_some())
            {
                return Err(invalid());
            }
            if let Some(hints) = &mut final_hints {
                for hint in hints.iter_mut() {
                    *hint = trim_limit(std::mem::take(hint), 300)?;
                }
            }
            if pack_final {
                if final_hints.is_none()
                    || draft.topics.iter().any(|t| t.id == topic_id)
                    || draft.rounds.contains(&topic_id)
                    || draft.hidden_rounds.contains(&topic_id)
                    || draft
                        .warmup
                        .topics
                        .iter()
                        .any(|t| t.id == topic_id || t.questions.iter().any(|q| q.id == topic_id))
                    || draft
                        .topics
                        .iter()
                        .flat_map(|t| &t.questions)
                        .any(|q| q.id == topic_id)
                    || topic_id == question_id
                {
                    return Err(invalid());
                }
                draft.final_topic.get_or_insert_with(|| Topic {
                    id: topic_id,
                    name: "Финал".into(),
                    round_id: None,
                    hidden: false,
                    single_answer: false,
                    double_points: false,
                    favorite: false,
                    exclude_from_rounds: false,
                    quiz_count: 0,
                    round_slot: None,
                    pool_slot: None,
                    questions: Vec::new(),
                });
            }
            if special_final == Some(true) {
                if previous_final != Some(question_id) {
                    draft.final_config.source = crate::pack::FinalSource::Reserve;
                }
                if difficulty != Difficulty::Hard {
                    return Err(invalid());
                }
                for q in draft.topics.iter_mut().flat_map(|t| &mut t.questions) {
                    q.special_final = false;
                }
            }
            if draft
                .topics
                .iter()
                .chain(&draft.final_topic)
                .chain(&draft.warmup.topics)
                .any(|topic| {
                    topic.id == question_id
                        || topic.id != topic_id
                            && topic.questions.iter().any(|q| q.id == question_id)
                })
                || draft.rounds.contains(&question_id)
                || draft.hidden_rounds.contains(&question_id)
            {
                return Err(invalid());
            }
            let topic = if pack_final {
                draft.final_topic.as_mut().filter(|t| t.id == topic_id)
            } else {
                draft.topics.iter_mut().find(|topic| topic.id == topic_id)
            }
            .ok_or_else(missing)?;
            if topic.questions.iter().any(|q| {
                if q.id == question_id {
                    q.final_hints.is_some() != final_hints.is_some()
                } else {
                    q.final_hints.is_some() && final_hints.is_some()
                }
            }) {
                return Err(invalid());
            }
            if slot.is_some_and(|index| {
                index >= 100
                    || topic.questions.iter().any(|q| {
                        q.id != question_id && q.difficulty == difficulty && q.slot == Some(index)
                    })
            }) {
                return Err(invalid());
            }
            let question =
                if let Some(index) = topic.questions.iter().position(|q| q.id == question_id) {
                    &mut topic.questions[index]
                } else {
                    if final_hints.is_none()
                        && topic
                            .questions
                            .iter()
                            .filter(|q| q.final_hints.is_none())
                            .count()
                            >= 100
                    {
                        return Err(invalid());
                    }
                    topic.questions.push(Question {
                        single_answer: false,
                        special_final: false,
                        final_hints: None,
                        quiz: None,
                        id: question_id,
                        difficulty,
                        slot,
                        prompt: String::new(),
                        answer: String::new(),
                        prompt_explanation: String::new(),
                        text_styles: Default::default(),
                        explanation: String::new(),
                        prompt_photo: None,
                        answer_photo: None,
                        prompt_mime: None,
                        answer_mime: None,
                        prompt_clip: None,
                        answer_clip: None,
                        cutoff_ms: None,
                    });
                    topic.questions.last_mut().unwrap()
                };
            if !topic.single_answer
                && let Some(value) = single_answer
            {
                question.single_answer = value;
            }
            question.final_hints = final_hints;
            question.special_final =
                difficulty == Difficulty::Hard && special_final.unwrap_or(question.special_final);
            question.difficulty = difficulty;
            if slot.is_some() {
                question.slot = slot;
            }
            let update_text = |field: &mut String,
                               styles: &mut Vec<_>,
                               value: Option<String>|
             -> Result<(), ApiError> {
                if let Some(value) = value {
                    let value = trim_limit(value, 4000)?;
                    if value != *field {
                        *field = value;
                        styles.clear();
                    }
                }
                Ok(())
            };
            update_text(
                &mut question.prompt,
                &mut question.text_styles.prompt,
                prompt,
            )?;
            update_text(
                &mut question.prompt_explanation,
                &mut question.text_styles.prompt_explanation,
                prompt_explanation,
            )?;
            update_text(
                &mut question.explanation,
                &mut question.text_styles.explanation,
                explanation,
            )?;
            if let Some(quiz) = quiz {
                if !quiz.valid() {
                    return Err(invalid());
                }
                update_text(
                    &mut question.answer,
                    &mut question.text_styles.answer,
                    Some(quiz.solution().unwrap_or_default().to_owned()),
                )?;
                question.quiz = Some(quiz);
            } else {
                update_text(
                    &mut question.answer,
                    &mut question.text_styles.answer,
                    answer,
                )?;
            }
            if let Some(styles) = text_styles {
                if !styles.valid(question) {
                    return Err(invalid());
                }
                question.text_styles = *styles;
            }
            if question.final_hints.is_none() {
                draft.cursor = Some(question_id);
            }
        }
        Edit::SetPhoto {
            question_id,
            answer,
            photo_id,
            ..
        } => {
            let question = draft
                .topics
                .iter_mut()
                .chain(&mut draft.final_topic)
                .flat_map(|topic| &mut topic.questions)
                .find(|question| question.id == question_id)
                .ok_or_else(missing)?;
            if (if answer {
                &question.answer_photo
            } else {
                &question.prompt_photo
            }) != &photo_id
            {
                question.migrate_cutoff();
                if answer {
                    question.answer_clip = None
                } else {
                    question.prompt_clip = None
                }
            }
            if answer {
                question.answer_photo = photo_id
            } else {
                question.prompt_photo = photo_id
            }
        }
        Edit::SwapMedia { question_id } => {
            let card = draft
                .topics
                .iter_mut()
                .chain(&mut draft.final_topic)
                .flat_map(|topic| &mut topic.questions)
                .find(|q| q.id == question_id)
                .ok_or_else(missing)?;
            card.migrate_cutoff();
            std::mem::swap(&mut card.prompt_photo, &mut card.answer_photo);
            std::mem::swap(&mut card.prompt_mime, &mut card.answer_mime);
            std::mem::swap(&mut card.prompt_clip, &mut card.answer_clip);
        }
        Edit::SetMediaClips {
            question_id,
            prompt_clip,
            answer_clip,
        } => {
            let card = draft
                .topics
                .iter_mut()
                .chain(&mut draft.final_topic)
                .flat_map(|topic| &mut topic.questions)
                .find(|q| q.id == question_id)
                .ok_or_else(missing)?;
            if [
                (prompt_clip, &card.prompt_mime),
                (answer_clip, &card.answer_mime),
            ]
            .into_iter()
            .any(|(clip, mime)| {
                clip.is_some_and(|value| {
                    !value.valid() || mime.as_deref().is_none_or(assets::is_picture)
                })
            }) {
                return Err(invalid());
            }
            card.migrate_cutoff();
            for (field, clip) in [
                (&mut card.prompt_clip, prompt_clip),
                (&mut card.answer_clip, answer_clip),
            ] {
                if let Some(value) = clip {
                    *field = (value != Default::default()).then_some(value);
                }
            }
        }
        Edit::SetCutoff {
            question_id,
            cutoff_ms,
        } => {
            let card = draft
                .topics
                .iter_mut()
                .chain(&mut draft.final_topic)
                .flat_map(|topic| &mut topic.questions)
                .find(|question| question.id == question_id)
                .ok_or_else(missing)?;
            if cutoff_ms.is_some_and(|ms| ms == 0 || ms > 24 * 60 * 60 * 1000)
                || cutoff_ms.is_some()
                    && (card.prompt_photo.is_none()
                        || card.prompt_photo != card.answer_photo
                        || card.prompt_mime.as_deref().is_none_or(assets::is_picture))
            {
                return Err(invalid());
            }
            card.prompt_clip = None;
            card.answer_clip = None;
            card.cutoff_ms = cutoff_ms;
        }
        Edit::RemoveQuestion {
            question_id,
            confirm,
        } => {
            let topic = draft
                .topics
                .iter()
                .find(|t| t.questions.iter().any(|q| q.id == question_id))
                .ok_or_else(missing)?;
            let question = topic
                .questions
                .iter()
                .find(|q| q.id == question_id)
                .unwrap();
            if question.final_hints.is_some() {
                return Err(invalid());
            }
            let difficulty = question.difficulty;
            let minimum = if draft.topic_mode == TopicMode::SharedPool {
                draft.pool_quota()
            } else {
                draft
                    .rounds
                    .iter()
                    .position(|id| Some(*id) == topic.round_id)
                    .map_or([0; 3], |i| draft.quota(i))
            }[difficulty.index()];
            let group = topic
                .questions
                .iter()
                .filter(|q| q.final_hints.is_none() && q.difficulty == difficulty);
            if group.clone().count() <= minimum
                && !group.clone().any(|q| q.slot.is_some_and(|s| s >= minimum))
            {
                return Err(invalid());
            }
            if !confirm {
                return Err(confirm_required());
            }
            let topic_id = topic.id;
            let questions = &mut draft
                .topics
                .iter_mut()
                .find(|t| t.id == topic_id)
                .unwrap()
                .questions;
            questions.retain(|q| q.id != question_id);
            let mut group: Vec<_> = questions
                .iter_mut()
                .filter(|q| q.final_hints.is_none() && q.difficulty == difficulty)
                .collect();
            group.sort_by_key(|q| q.slot.unwrap_or(usize::MAX));
            for (i, q) in group.into_iter().enumerate() {
                q.slot = Some(i);
            }
        }
        Edit::SetCursor { question_id } => {
            if question_id.is_some_and(|id| {
                !draft
                    .topics
                    .iter()
                    .any(|topic| topic.questions.iter().any(|q| q.id == id))
            }) {
                return Err(missing());
            }
            draft.cursor = question_id;
        }
    }
    if previous_final.is_some()
        && previous_final
            != draft
                .topics
                .iter()
                .flat_map(|t| &t.questions)
                .find(|q| q.special_final)
                .map(|q| q.id)
    {
        draft.final_config.hints = Default::default();
    }
    if draft.topic_mode == TopicMode::PerRound {
        layout::sync_pool(draft);
    } else if before.is_some_and(|old| old != layout::signature(draft)) {
        layout::forget_groups(draft);
    }
    if !draft.favorites_fit() {
        return Err(ApiError::new(
            StatusCode::UNPROCESSABLE_ENTITY,
            "FAVORITE_LIMIT",
        ));
    }
    if !draft.warmup.topics.is_empty() && !draft.warmup.valid(&draft.topics, &draft.rounds) {
        return Err(invalid());
    }
    if draft.cursor.is_some_and(|id| {
        !draft
            .topics
            .iter()
            .any(|t| t.questions.iter().any(|q| q.id == id))
    }) {
        draft.cursor = None;
    }
    Ok(())
}

async fn update(
    State(store): State<Store>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<Update>,
) -> Result<Json<Value>, ApiError> {
    let photos = store.photos.clone();
    store
        .access(headers, true, move |mut db, store| {
            let tx = db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(database)?;
            let mut draft = store.load(&tx, id)?;
            let key = params![id.to_string(), input.operation_id.to_string()];
            let previous: Option<i64> = tx
                .query_row(
                    "SELECT applied_revision FROM draft_receipts WHERE draft_id=? AND operation_id=?",
                    key,
                    |row| row.get(0),
                )
                .optional()
                .map_err(database)?;
            if let Some(previous) = previous {
                let mut result = view(draft);
                result["appliedRevision"] = json!(previous);
                return Ok(Json(result));
            }
            if draft.revision != input.base_revision {
                return Err(ApiError::new(StatusCode::CONFLICT, "REVISION_CONFLICT"));
            }
            let media = match &input.edit {
                Edit::SetPhoto { question_id, answer, photo_id, prompt_clip, answer_clip } => Some((
                    *question_id, *answer, photo_id.as_deref().map(|id| assets::media_type(&photos, id)).transpose()?,
                    *prompt_clip, *answer_clip,
                )),
                _ => None,
            };
            edit(&mut draft, input.edit)?;
            if let Some((question_id, answer, mime, prompt_clip, answer_clip)) = media {
                let card = draft.topics.iter_mut().chain(&mut draft.final_topic).flat_map(|topic| &mut topic.questions)
                    .find(|card| card.id == question_id).ok_or_else(missing)?;
                if answer {
                    card.answer_mime = mime.map(str::to_owned);
                } else {
                    card.prompt_mime = mime.map(str::to_owned);
                }
                if prompt_clip.is_some() || answer_clip.is_some() {
                    edit(&mut draft, Edit::SetMediaClips { question_id, prompt_clip, answer_clip })?;
                }
            }
            draft.revision += 1;
            let summary = Summary::of(&draft);
            tx.execute(
                "UPDATE drafts SET body=?, summary=?, updated_at=unixepoch() WHERE id=?",
                params![
                    serde_json::to_string(&draft).map_err(database)?,
                    serde_json::to_string(&summary).map_err(database)?,
                    id.to_string()
                ],
            )
            .map_err(database)?;
            tx.execute(
                "INSERT INTO draft_receipts VALUES (?, ?, ?)",
                params![id.to_string(), input.operation_id.to_string(), i64::try_from(draft.revision).map_err(database)?],
            )
            .map_err(database)?;
            if draft.revision > 4096 {
                tx.execute(
                    "DELETE FROM draft_receipts WHERE draft_id=? AND applied_revision<=?",
                    params![id.to_string(), i64::try_from(draft.revision - 4096).map_err(database)?],
                ).map_err(database)?;
            }
            tx.commit().map_err(database)?;
            Ok(Json(view_with_progress(draft, summary.progress)))
        })
        .await
}

#[derive(Deserialize)]
struct Export {
    revision: u64,
    filename: Option<String>,
    #[serde(default)]
    mode: archive::ExportMode,
    #[serde(default)]
    quality: Quality,
}

#[derive(Deserialize)]
struct Play {
    revision: u64,
}

async fn play(
    State(store): State<Store>,
    Path(id): Path<Uuid>,
    Extension(operation): Extension<Operation>,
    headers: HeaderMap,
    Json(input): Json<Play>,
) -> Result<(StatusCode, Json<crate::lobby::Snapshot>), ApiError> {
    let read_headers = headers.clone();
    store
        .lobby
        .clone()
        .replace_pack(
            &headers,
            operation,
            move |_, _, operation, permit| async move {
                operation.stage("reading_draft", json!({"revision":input.revision}));
                let read_permit = permit.clone();
                let pack = store
                    .access(read_headers, false, move |db, store| {
                        let _permit = read_permit;
                        let draft = store.load(&db, id)?;
                        if draft.revision != input.revision {
                            return Err(ApiError::new(StatusCode::CONFLICT, "REVISION_CONFLICT"));
                        }
                        draft.game_copy().ok_or_else(archive::incomplete)
                    })
                    .await?;
                let folder = store.photos.clone();
                archive::prepare(move |check| {
                    let _permit = permit;
                    let media = pack.photo_ids();
                    operation.stage("checking_stored_media", json!({"files":media.len()}));
                    for (index, id) in media.iter().enumerate() {
                        operation.checkpoint(
                            "checking_stored_media",
                            json!({"file":index+1,"files":media.len()}),
                        );
                        if assets::inspect_cached(&folder, id, check)?.id != *id {
                            return Err(ApiError::new(
                                StatusCode::UNPROCESSABLE_ENTITY,
                                "MEDIA_CORRUPT",
                            ));
                        }
                    }
                    Ok(pack)
                })
                .await
            },
        )
        .await
}

async fn export(
    State(store): State<Store>,
    Path(id): Path<Uuid>,
    Extension(operation): Extension<Operation>,
    headers: HeaderMap,
    Json(input): Json<Export>,
) -> Result<axum::response::Response, ApiError> {
    let permit = store.archive_slot(&headers).await?;
    let download_permit = store
        .downloads
        .clone()
        .try_acquire_owned()
        .map_err(|_| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, "DRAFT_BUSY"))?;
    let revision = input.revision;
    operation.stage(
        "reading_draft",
        json!({"revision":revision,"mode":input.mode,"quality":input.quality}),
    );
    let draft = store
        .access(headers, false, move |db, store| {
            let draft = store.load(&db, id)?;
            if draft.revision != revision {
                return Err(ApiError::new(StatusCode::CONFLICT, "REVISION_CONFLICT"));
            }
            Ok(draft)
        })
        .await?;
    let photos = store.photos.clone();
    let ticketed = input.filename.is_some();
    let worker = operation.clone();
    let variants = store.variants.clone();
    let (content, size, ends) = archive::prepare(move |check| {
        let _permit = permit;
        let file = archive::encode_mode(
            draft,
            &photos,
            input.mode,
            input.quality,
            check,
            Some(&worker),
            Some(&variants),
        )?;
        let size = file.metadata().map_err(database)?.len();
        let ends = ticketed.then(|| archive::file_ends(&file)).transpose()?;
        Ok((file, size, ends))
    })
    .await?;
    operation.stage("archive_ready", json!({"bytes":size,"ticketed":ticketed}));
    if let Some(filename) = input.filename {
        let ticket = Uuid::new_v4();
        store.prepared.lock().unwrap().insert(
            ticket,
            PreparedExport {
                draft: id,
                file: content,
                size,
                filename,
                permit: download_permit,
                operation: operation.clone(),
            },
        );
        let prepared = store.prepared.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_secs(60)).await;
            if let Some(export) = prepared.lock().unwrap().remove(&ticket) {
                export
                    .operation
                    .stage("download_ticket_expired", json!({"bytes":export.size}));
            }
        });
        return Ok(Json(json!({
            "path": format!("/api/v1/drafts/{id}/exports/{ticket}"),
            "size": size,
            "fileEnds": ends,
        }))
        .into_response());
    }
    archive::response(content, size, "pack.zip", download_permit, operation).await
}

async fn download_metadata(
    State(store): State<Store>,
    Path((id, ticket)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<axum::response::Response, ApiError> {
    store.lobby.verify_host(&headers).await?;
    let prepared = store.prepared.lock().unwrap();
    let export = prepared
        .get(&ticket)
        .filter(|export| export.draft == id)
        .ok_or_else(missing)?;
    Ok(archive::download_headers(export.size, &export.filename).into_response())
}

async fn download(
    State(store): State<Store>,
    Path((id, ticket)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<axum::response::Response, ApiError> {
    store.lobby.verify_host(&headers).await?;
    let transfer = {
        let mut prepared = store.prepared.lock().unwrap();
        if prepared
            .get(&ticket)
            .is_none_or(|transfer| transfer.draft != id)
        {
            return Err(missing());
        }
        prepared.remove(&ticket).unwrap()
    };
    archive::response(
        transfer.file,
        transfer.size,
        &transfer.filename,
        transfer.permit,
        transfer.operation,
    )
    .await
}

async fn import(
    State(store): State<Store>,
    Extension(operation): Extension<Operation>,
    headers: HeaderMap,
    body: Body,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    store.lobby.verify_host(&headers).await?;
    let id = operation.id();
    let active = {
        let mut imports = store.imports.lock().unwrap();
        if imports.contains_key(&id) {
            return Err(ApiError::new(StatusCode::CONFLICT, "IMPORT_BUSY"));
        }
        imports.insert(id, operation.clone());
        DraftImport(store.imports.clone(), id)
    };
    if let Some(draft) = store
        .access(headers.clone(), false, move |db, store| {
            imported_draft(&db, store, id)
        })
        .await?
    {
        operation.stage("draft_reused", json!({}));
        return Ok((StatusCode::CREATED, Json(view(draft))));
    }
    let permit = store.archive_slot(&headers).await?;
    let photos = store.photos.clone();
    let file = archive::receive_tracked(body, &photos, Some(&operation)).await?;
    let worker = operation.clone();
    let mut draft = archive::prepare(move |check| {
        let _permit = permit;
        archive::decode_traced(file, &photos, false, check, |_, _| check(), Some(&worker))
    })
    .await?;
    layout::normalize(&mut draft);
    draft.id = Uuid::new_v4();
    draft.revision = 0;
    operation.stage("saving_draft", json!({"topics":draft.topics.len()}));
    let background = operation.clone();
    let result = store
        .access(headers, true, move |db, store| {
            // Keep the active operation reserved until SQLite has committed the receipt.
            let _active = active;
            let mut db = db;
            let tx = db.transaction().map_err(database)?;
            tx.execute(
                "INSERT INTO drafts(id, body, summary) VALUES (?, ?, ?)",
                params![
                    draft.id.to_string(),
                    serde_json::to_string(&draft).map_err(database)?,
                    serde_json::to_string(&Summary::of(&draft)).map_err(database)?,
                ],
            )
            .map_err(database)?;
            tx.execute(
                "INSERT INTO draft_import_receipts VALUES (?, ?)",
                params![id.to_string(), draft.id.to_string()],
            )
            .map_err(database)?;
            tx.commit().map_err(database)?;
            store.prepare_draft_media(&draft, &background);
            Ok(view(draft))
        })
        .await?;
    operation.stage("draft_ready", json!({}));
    Ok((StatusCode::CREATED, Json(result)))
}

fn imported_draft(db: &Connection, store: &Store, id: Uuid) -> Result<Option<Draft>, ApiError> {
    let draft = db
        .query_row(
            "SELECT draft_id FROM draft_import_receipts WHERE operation_id = ?",
            [id.to_string()],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(database)?;
    draft
        .map(|id| store.load(db, Uuid::parse_str(&id).map_err(database)?))
        .transpose()
}

async fn import_status(
    State(store): State<Store>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    store.lobby.verify_host(&headers).await?;
    let pending = store.imports.lock().unwrap().get(&id).cloned();
    if let Some(op) = &pending {
        let (stage, details) = op.progress();
        if matches!(stage, "accepted" | "receiving") {
            let bytes = if stage == "receiving" {
                details["bytes"].as_u64().unwrap_or(0)
            } else {
                0
            };
            return Ok(Json(json!({"state":"receiving","bytes":bytes})));
        }
        if !matches!(stage, "saving_draft" | "draft_ready" | "draft_reused") {
            return Ok(Json(
                json!({"state":"preparing","stage":stage,"details":details}),
            ));
        }
    }
    if let Some(draft) = store
        .access(headers, false, move |db, store| {
            imported_draft(&db, store, id)
        })
        .await?
    {
        return Ok(Json(json!({"state":"ready","draft":view(draft)})));
    }
    if pending.is_some() {
        return Ok(Json(json!({"state":"preparing","stage":"saving_draft"})));
    }
    Err(ApiError::new(StatusCode::NOT_FOUND, "IMPORT_NOT_ACTIVE"))
}

// Upload and preview only need existence, not a full draft and media migration.
async fn require_draft(store: &Store, headers: HeaderMap, id: Uuid) -> Result<(), ApiError> {
    store
        .access(headers, false, move |db, _| {
            let exists = db
                .query_row(
                    "SELECT 1 FROM drafts WHERE id = ?",
                    [id.to_string()],
                    |_| Ok(()),
                )
                .optional()
                .map_err(database)?;
            exists.ok_or_else(missing)
        })
        .await
}

async fn upload_photo(
    State(store): State<Store>,
    Path(id): Path<Uuid>,
    Extension(operation): Extension<Operation>,
    headers: HeaderMap,
    body: Body,
) -> Result<(StatusCode, Json<assets::Media>), ApiError> {
    let permit = store.archive_slot(&headers).await?;
    require_draft(&store, headers, id).await?;
    let photos = store.photos.clone();
    let input =
        archive::receive_limited(body, &photos, assets::MEDIA_LIMIT, Some(&operation)).await?;
    let worker = operation.clone();
    let media = archive::prepare(move |check| {
        let _permit = permit;
        worker.stage("validating_media", json!({}));
        let mut staging = tempfile::NamedTempFile::new_in(&photos).map_err(database)?;
        let media =
            assets::copy_and_hash(input, staging.as_file_mut(), assets::MEDIA_LIMIT, check)?;
        assets::install(staging, &media, &photos, check)?;
        Ok(media)
    })
    .await?;
    operation.stage(
        "media_ready",
        json!({"bytes":media.bytes,"mime":media.mime}),
    );
    store.prepare_media(&media.id, Some(&media.mime), true, &operation);
    Ok((StatusCode::CREATED, Json(media)))
}

async fn preview_photo(
    State(store): State<Store>,
    Path((id, photo)): Path<(Uuid, String)>,
    headers: HeaderMap,
) -> Result<axum::response::Response, ApiError> {
    require_draft(&store, headers.clone(), id).await?;
    assets::serve(&store.photos, &photo, &headers).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_size_limits_and_existing_favorites_are_enforced() {
        let mut draft = Draft::new("Пул".into());
        let resize = |size| Edit::SetRounds {
            count: 1,
            topics_per_round: Some(size),
            questions_per_topic: None,
            confirm: true,
        };
        for size in [0, 1, 7, 200] {
            assert!(edit(&mut draft, resize(size)).is_err());
        }
        edit(&mut draft, resize(2)).unwrap();
        draft.topic_mode = TopicMode::SharedPool;
        for i in 0..3 {
            let mut topic = recording_draft().0.topics.remove(0);
            topic.name = format!("Тема {i}");
            topic.round_id = None;
            let topic_id = topic.id;
            draft.topics.push(topic);
            let mark = || Edit::SetTopicRules {
                topic_id,
                hidden: false,
                single_answer: false,
                favorite: Some(true),
                exclude_from_rounds: None,
                double_points: None,
                quiz_count: 0,
            };
            if i == 2 {
                assert!(edit(&mut draft.clone(), mark()).is_err());
                edit(&mut draft, resize(6)).unwrap();
            }
            edit(&mut draft, mark()).unwrap();
        }
        assert!(edit(&mut draft, resize(2)).is_err());
    }

    #[test]
    fn automatic_and_manual_layouts_keep_cards_and_order_after_reload() {
        let (mut d, question) = recording_draft();
        let card = serde_json::to_value(&d.topics[0].questions).unwrap();
        d.cursor = Some(question);
        d.topics[0].double_points = true;
        let mode = |mode| Edit::SetTopicMode { mode };
        edit(&mut d, mode(TopicMode::SharedPool)).unwrap();
        let create = |slot: usize| TopicEdit {
            topic_id: Uuid::new_v4(),
            name: (slot + 1).to_string(),
            round_id: None,
            slot: Some(slot),
            single_answer: None,
        };
        edit(
            &mut d,
            Edit::UpsertTopics {
                topics: (1..10).map(create).collect(),
            },
        )
        .unwrap();
        let mut ids: Vec<_> = d.topics.iter().map(|t| Some(t.id)).collect();
        ids.swap(3, 4);
        edit(
            &mut d,
            Edit::ReorderTopics {
                round_id: None,
                slots: ids,
            },
        )
        .unwrap();
        assert_eq!(layout::preview(&d), (vec![4, 3, 3], true));
        edit(&mut d, mode(TopicMode::PerRound)).unwrap();
        assert_eq!(d.topics[4].round_id, Some(d.rounds[0]));
        assert_eq!(d.topics[3].round_id, Some(d.rounds[1]));
        let topic_id = d.topics[0].id;
        let from_round_id = d.rounds[0];
        let to_round_id = d.rounds[2];
        let transfer = || Edit::MoveTopic {
            topic_id,
            from_round_id,
            to_round_id,
        };
        edit(&mut d, transfer()).unwrap();
        assert!(edit(&mut d, transfer()).is_err());
        assert_eq!(d.topics[0].pool_slot, Some(9));
        edit(&mut d, mode(TopicMode::SharedPool)).unwrap();
        assert!(edit(&mut d, transfer()).is_err());
        edit(
            &mut d,
            Edit::UpsertTopic(TopicEdit {
                topic_id,
                name: "Новое имя".into(),
                ..create(9)
            }),
        )
        .unwrap();
        d = serde_json::from_str(&serde_json::to_string(&d).unwrap()).unwrap();
        layout::normalize(&mut d);
        assert_eq!(layout::preview(&d), (vec![3, 3, 4], false));
        edit(&mut d, mode(TopicMode::PerRound)).unwrap();
        assert_eq!(d.topics[0].round_id, Some(to_round_id));
        assert_eq!(d.topics[0].round_slot, Some(3));
        assert_eq!(d.cursor, Some(question));
        assert!(d.topics[0].double_points);
        assert_eq!(serde_json::to_value(&d.topics[0].questions).unwrap(), card);
    }

    #[test]
    fn mixed_legacy_topics_keep_archived_round_and_unnamed_question() {
        let (mut d, _) = recording_draft();
        d.topics[0].name.clear();
        d.topics[0].round_id = None;
        let archived = Uuid::new_v4();
        d.hidden_rounds.push(archived);
        for (round, hidden) in [(d.rounds[0], false), (archived, false), (d.rounds[2], true)] {
            let mut t = d.topics[0].clone();
            t.id = Uuid::new_v4();
            t.questions.clear();
            t.name = "Тема".into();
            t.round_id = Some(round);
            t.hidden = hidden;
            d.topics.push(t);
        }
        layout::normalize(&mut d);
        assert_eq!(d.topics[0].round_id, Some(d.rounds[1]));
        edit(
            &mut d,
            Edit::SetTopicMode {
                mode: TopicMode::SharedPool,
            },
        )
        .unwrap();
        edit(&mut d, Edit::CompactTopics { round_id: None }).unwrap();
        assert_eq!(layout::preview(&d), (vec![1, 1, 0], false));
        edit(
            &mut d,
            Edit::SetTopicMode {
                mode: TopicMode::PerRound,
            },
        )
        .unwrap();
        assert_eq!(d.topics.len(), 4);
        assert_eq!(d.topics[0].questions.len(), 1);
        assert_eq!(d.topics[2].round_id, Some(archived));
        assert!(d.topics[3].hidden);

        // Exercise the archive path without the synthetic audio reference.
        d.topics[0].questions[0].prompt_photo = None;
        d.topics[0].questions[0].prompt_mime = None;
        let folder = tempfile::tempdir().unwrap();
        let before = serde_json::to_value(&d.topics).unwrap();
        let file = archive::encode(d, folder.path(), &|| Ok(())).unwrap();
        let mut restored =
            archive::decode_with_progress(file, folder.path(), false, &|| Ok(()), |_, _| Ok(()))
                .unwrap();
        layout::normalize(&mut restored);
        assert_eq!(serde_json::to_value(&restored.topics).unwrap(), before);
    }

    #[test]
    fn reorder_keeps_questions_and_updates_both_views() {
        let (mut draft, question) = recording_draft();
        draft.topic_mode = TopicMode::PerRound;
        let first = draft.topics[0].id;
        let second = Uuid::new_v4();
        let round_id = draft.topics[0].round_id;
        edit(
            &mut draft,
            Edit::UpsertTopic(TopicEdit {
                topic_id: second,
                name: "Вторая".into(),
                slot: Some(1),
                round_id,
                single_answer: None,
            }),
        )
        .unwrap();
        draft.topics[1].hidden = true;
        let order = |round_id, slots| Edit::ReorderTopics { round_id, slots };
        for bad in [
            vec![Some(first)],
            vec![Some(first), Some(first)],
            vec![Some(second), Some(Uuid::new_v4())],
        ] {
            assert!(edit(&mut draft, order(round_id, bad)).is_err());
            assert_eq!(draft.topics[1].round_slot, Some(1));
        }
        edit(
            &mut draft,
            order(round_id, vec![Some(second), None, Some(first)]),
        )
        .unwrap();
        edit(
            &mut draft,
            Edit::SetTopicMode {
                mode: TopicMode::SharedPool,
            },
        )
        .unwrap();
        assert_eq!(draft.topics[1].pool_slot, Some(0));
        edit(&mut draft, order(None, vec![Some(first), Some(second)])).unwrap();
        assert_eq!(draft.topics[0].round_slot, None);
        assert_eq!(draft.topics[0].pool_slot, Some(0));
        assert_eq!(draft.topics[0].questions[0].id, question);
        assert!(draft.topics[1].hidden);
        assert_eq!(draft.topics[1].round_slot, None);
    }

    #[test]
    fn resizing_pool_keeps_all_topics_and_zip_importable() {
        let (mut draft, _) = recording_draft();
        draft.topic_mode = TopicMode::SharedPool;
        draft.topics[0].round_id = Some(draft.rounds[2]);
        draft.topics[0].pool_slot = Some(0);
        draft.topics[0].questions.clear();
        let resize = |count| Edit::SetRounds {
            count,
            topics_per_round: None,
            questions_per_topic: None,
            confirm: true,
        };
        edit(&mut draft, resize(2)).unwrap();
        assert_eq!(draft.active_topics().count(), 1);
        edit(
            &mut draft,
            Edit::UpsertTopic(TopicEdit {
                topic_id: Uuid::new_v4(),
                name: "Новая".into(),
                slot: Some(1),
                round_id: None,
                single_answer: None,
            }),
        )
        .unwrap();
        edit(&mut draft, resize(3)).unwrap();
        assert_eq!(draft.topics[1].pool_slot, Some(1));
        let folder = tempfile::tempdir().unwrap();
        let file = archive::encode(draft, folder.path(), &|| Ok(())).unwrap();
        let restored =
            archive::decode_with_progress(file, folder.path(), false, &|| Ok(()), |_, _| Ok(()))
                .unwrap();
        assert_eq!(restored.topics.len(), 2);
    }

    fn recording_draft() -> (Draft, Uuid) {
        let mut draft = Draft::new("Пак".into());
        let question_id = Uuid::new_v4();
        draft.topics.push(Topic {
            quiz_count: 0,
            hidden: false,
            single_answer: false,
            favorite: false,
            exclude_from_rounds: false,
            double_points: false,
            id: Uuid::new_v4(),
            round_id: Some(draft.rounds[0]),
            round_slot: Some(0),
            pool_slot: None,
            name: "Тема".into(),
            questions: vec![crate::pack::Question {
                single_answer: false,
                special_final: false,
                final_hints: None,
                quiz: None,
                id: question_id,
                difficulty: Difficulty::Easy,
                slot: Some(0),
                prompt: "Вопрос".into(),
                answer: "Ответ".into(),
                prompt_explanation: String::new(),
                text_styles: Default::default(),
                explanation: String::new(),
                prompt_photo: Some("recording".into()),
                answer_photo: None,
                prompt_mime: Some("audio/wav".into()),
                answer_mime: None,
                prompt_clip: None,
                answer_clip: None,
                cutoff_ms: None,
            }],
        });
        (draft, question_id)
    }

    #[test]
    fn old_draft_fixes_avif_on_either_side_without_changing_video_timings() {
        let (mut draft, _) = recording_draft();
        let card = &mut draft.topics[0].questions[0];
        card.prompt_mime = Some("video/mp4".into());
        card.cutoff_ms = Some(1000);
        card.answer_photo = Some("photo".into());
        card.answer_mime = Some("video/mp4".into());
        let mut reversed = card.clone();
        reversed.prompt_photo = Some("photo".into());
        reversed.answer_photo = Some("recording".into());
        reversed.answer_mime = Some("video/webm".into());
        draft.topics[0].questions.push(reversed);
        fix_media_types(&mut draft, |id| {
            Some(if id == "photo" {
                "image/avif"
            } else {
                "video/mp4"
            })
        });
        let cards = &draft.topics[0].questions;
        assert_eq!(cards[0].prompt_mime.as_deref(), Some("video/mp4"));
        assert_eq!(cards[0].cutoff_ms, Some(1000));
        assert_eq!(cards[0].answer_mime.as_deref(), Some("image/avif"));
        assert_eq!(cards[1].prompt_mime.as_deref(), Some("image/avif"));
        assert_eq!(cards[1].cutoff_ms, None);
        assert_eq!(cards[1].answer_mime.as_deref(), Some("video/mp4"));
    }

    #[test]
    fn swap_moves_media_and_preserves_legacy_shared_intervals() {
        let (mut draft, question_id) = recording_draft();
        let swap = || Edit::SwapMedia { question_id };
        edit(&mut draft, swap()).unwrap();
        let q = &mut draft.topics[0].questions[0];
        assert_eq!(q.answer_photo.as_deref(), Some("recording"));
        assert_eq!(q.answer_mime.as_deref(), Some("audio/wav"));
        assert!(q.prompt_photo.is_none() && q.prompt_mime.is_none());
        q.prompt_photo = q.answer_photo.clone();
        q.prompt_mime = q.answer_mime.clone();
        q.cutoff_ms = Some(1500);
        edit(&mut draft, swap()).unwrap();
        let q = &draft.topics[0].questions[0];
        assert_eq!(q.clip(false).start_ms, 1500);
        assert_eq!(q.clip(true).end_ms, Some(1500));
        assert!(q.cutoff_ms.is_none());
    }

    #[test]
    fn cutoff_is_only_editable_for_a_shared_recording() {
        let (mut draft, question_id) = recording_draft();
        let set_cutoff = || Edit::SetCutoff {
            question_id,
            cutoff_ms: Some(1500),
        };
        let attach = |id: &str| Edit::SetPhoto {
            question_id,
            answer: true,
            photo_id: Some(id.into()),
            prompt_clip: None,
            answer_clip: None,
        };

        assert!(edit(&mut draft, set_cutoff()).is_err());
        edit(&mut draft, attach("recording")).unwrap();
        edit(&mut draft, set_cutoff()).unwrap();
        assert_eq!(draft.topics[0].questions[0].cutoff_ms, Some(1500));
        edit(&mut draft, attach("another-recording")).unwrap();
        assert_eq!(draft.topics[0].questions[0].cutoff_ms, None);
        assert!(edit(&mut draft, set_cutoff()).is_err());
    }
}
