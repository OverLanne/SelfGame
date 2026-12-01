use crate::{
    archive, assets,
    lobby::{ApiError, Lobby},
    pack::{Difficulty, Draft, Question, Topic, TopicMode},
};
use axum::{
    Json, Router,
    body::Body,
    extract::{Path, State},
    http::{HeaderMap, StatusCode},
    routing::{get, post},
};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{path::PathBuf, sync::Arc};
use tokio::sync::Semaphore;
use uuid::Uuid;

#[derive(Clone)]
struct Store {
    lobby: Lobby,
    path: PathBuf,
    photos: PathBuf,
    writer: Arc<Semaphore>,
    readers: Arc<Semaphore>,
}

pub fn routes(lobby: Lobby, path: PathBuf, photos: PathBuf) -> Router {
    let store = Store {
        lobby,
        path,
        photos,
        writer: Arc::new(Semaphore::new(1)),
        readers: Arc::new(Semaphore::new(4)),
    };
    Router::new()
        .route("/api/v1/drafts", post(create).get(list))
        .route("/api/v1/drafts/{id}", get(read).patch(update))
        .route("/api/v1/drafts/{id}/exports", post(export))
        .route("/api/v1/drafts/{id}/assets", post(upload_photo))
        .route("/api/v1/drafts/{id}/assets/{photo}", get(preview_photo))
        .route("/api/v1/drafts/import", post(import))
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
    async fn access<T: Send + 'static>(
        &self,
        headers: HeaderMap,
        write: bool,
        operation: impl FnOnce(Connection) -> Result<T, ApiError> + Send + 'static,
    ) -> Result<T, ApiError> {
        self.lobby.verify_host(&headers)?;
        let pool = if write { &self.writer } else { &self.readers };
        let permit = pool.clone().acquire_owned().await.map_err(database)?;
        let path = self.path.clone();
        tokio::task::spawn_blocking(move || {
            let _permit = permit;
            let conn = Connection::open(path).map_err(database)?;
            operation(conn)
        })
        .await
        .map_err(database)?
    }
}

fn load(db: &Connection, id: Uuid) -> Result<Draft, ApiError> {
    let body: Option<String> = db
        .query_row(
            "SELECT body FROM drafts WHERE id = ?",
            [id.to_string()],
            |row| row.get(0),
        )
        .optional()
        .map_err(database)?;
    serde_json::from_str(&body.ok_or_else(missing)?).map_err(database)
}

fn view(draft: Draft) -> Value {
    let progress = draft.progress();
    let themes_ready = draft.themes_ready();
    let ready =
        themes_ready && progress.ready == progress.required && !draft.title.trim().is_empty();
    let quotas: Vec<_> = (0..draft.rounds.len())
        .map(|index| draft.quota(index))
        .collect();
    json!({"draftId":draft.id,"revision":draft.revision,"progress":progress,"themesReady":themes_ready,
        "ready":ready,"roundQuotas":quotas,"poolQuota":draft.pool_quota(),"draft":draft})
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
        .access(headers, true, move |db| {
            let draft = Draft::new(trim_limit(input.title, 120)?);
            db.execute(
                "INSERT INTO drafts(id, body) VALUES (?, ?)",
                params![
                    draft.id.to_string(),
                    serde_json::to_string(&draft).map_err(database)?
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
    headers: HeaderMap,
) -> Result<Json<Value>, ApiError> {
    store
        .access(headers, false, move |db| Ok(Json(view(load(&db, id)?))))
        .await
}

async fn read_question(
    State(store): State<Store>,
    Path((id, question)): Path<(Uuid, Uuid)>,
    headers: HeaderMap,
) -> Result<Json<Question>, ApiError> {
    store
        .access(headers, false, move |db| {
            load(&db, id)?
                .topics
                .into_iter()
                .flat_map(|topic| topic.questions)
                .find(|item| item.id == question)
                .map(Json)
                .ok_or_else(missing)
        })
        .await
}

#[derive(Serialize)]
struct Summary {
    id: Uuid,
    title: String,
    rounds: usize,
    progress: crate::pack::Progress,
}

async fn list(
    State(store): State<Store>,
    headers: HeaderMap,
) -> Result<Json<Vec<Summary>>, ApiError> {
    store
        .access(headers, false, |db| {
            let mut statement = db
                .prepare("SELECT body FROM drafts ORDER BY updated_at DESC, rowid DESC")
                .map_err(database)?;
            let bodies = statement
                .query_map([], |row| row.get::<_, String>(0))
                .map_err(database)?;
            let summaries = bodies
                .map(|body| {
                    let draft: Draft =
                        serde_json::from_str(&body.map_err(database)?).map_err(database)?;
                    Ok(Summary {
                        id: draft.id,
                        rounds: draft.rounds.len(),
                        progress: draft.progress(),
                        title: draft.title,
                    })
                })
                .collect::<Result<Vec<_>, ApiError>>()?;
            Ok(Json(summaries))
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
#[serde(
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    tag = "type",
    content = "payload"
)]
enum Edit {
    SetInfo {
        title: String,
    },
    SetRounds {
        count: usize,
        #[serde(default)]
        confirm: bool,
    },
    SetTopicMode {
        mode: TopicMode,
    },
    UpsertTopic {
        topic_id: Uuid,
        slot: Option<usize>,
        round_id: Option<Uuid>,
        name: String,
    },
    RemoveTopic {
        topic_id: Uuid,
        #[serde(default)]
        confirm: bool,
    },
    UpsertQuestion {
        topic_id: Uuid,
        question_id: Uuid,
        difficulty: Difficulty,
        slot: Option<usize>,
        prompt: Option<String>,
        answer: Option<String>,
    },
    SetPhoto {
        question_id: Uuid,
        answer: bool,
        photo_id: Option<String>,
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
    match operation {
        Edit::SetInfo { title } => draft.title = trim_limit(title, 120)?,
        Edit::SetRounds { count, confirm } => {
            if !(1..=20).contains(&count) {
                return Err(invalid());
            }
            if count < draft.rounds.len() {
                let cut = &draft.rounds[count..];
                let affected = |topic: &Topic| topic.round_id.is_some_and(|id| cut.contains(&id));
                if draft.topics.iter().any(affected)
                    && !confirm
                    && draft.topic_mode == TopicMode::PerRound
                {
                    return Err(confirm_required());
                }
                if draft.topic_mode == TopicMode::PerRound {
                    draft.topics.retain(|topic| !affected(topic));
                } else {
                    draft
                        .topics
                        .iter_mut()
                        .filter(|topic| affected(topic))
                        .for_each(|topic| topic.round_id = None);
                }
            }
            draft.rounds.resize_with(count, Uuid::new_v4);
        }
        Edit::SetTopicMode { mode } => draft.topic_mode = mode,
        Edit::UpsertTopic {
            topic_id,
            slot,
            round_id,
            name,
        } => {
            let name = trim_limit(name, 120)?;
            if round_id.is_some_and(|id| !draft.rounds.contains(&id)) {
                return Err(invalid());
            }
            let pooled = draft.topic_mode == TopicMode::SharedPool;
            if let Some(position) = slot
                && (position >= 200
                    || draft.topics.iter().any(|topic| {
                        topic.id != topic_id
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
                if slot.is_some() {
                    if pooled {
                        topic.pool_slot = slot;
                    } else {
                        topic.round_slot = slot;
                    }
                } else if !pooled && topic.round_id != round_id {
                    topic.round_slot = None;
                }
                topic.name = name;
                if round_id.is_some() || draft.topic_mode == TopicMode::PerRound {
                    topic.round_id = round_id;
                }
            } else {
                if draft.topics.len() >= 200 {
                    return Err(invalid());
                }
                draft.topics.push(Topic {
                    id: topic_id,
                    round_id,
                    round_slot: if pooled { None } else { slot },
                    pool_slot: if pooled { slot } else { None },
                    name,
                    questions: Vec::new(),
                });
            }
        }
        Edit::RemoveTopic { topic_id, confirm } => {
            let position = draft
                .topics
                .iter()
                .position(|topic| topic.id == topic_id)
                .ok_or_else(missing)?;
            let topic = &draft.topics[position];
            if !confirm && (!topic.questions.is_empty() || !topic.name.is_empty()) {
                return Err(confirm_required());
            }
            draft.topics.remove(position);
        }
        Edit::UpsertQuestion {
            topic_id,
            question_id,
            difficulty,
            slot,
            prompt,
            answer,
        } => {
            if draft.topics.iter().any(|topic| {
                topic.id != topic_id && topic.questions.iter().any(|q| q.id == question_id)
            }) {
                return Err(invalid());
            }
            let topic = draft
                .topics
                .iter_mut()
                .find(|topic| topic.id == topic_id)
                .ok_or_else(missing)?;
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
                    if topic.questions.len() >= 100 {
                        return Err(invalid());
                    }
                    topic.questions.push(Question {
                        id: question_id,
                        difficulty,
                        slot,
                        prompt: String::new(),
                        answer: String::new(),
                        prompt_photo: None,
                        answer_photo: None,
                        prompt_mime: None,
                        answer_mime: None,
                        cutoff_ms: None,
                    });
                    topic.questions.last_mut().unwrap()
                };
            question.difficulty = difficulty;
            if slot.is_some() {
                question.slot = slot;
            }
            if let Some(prompt) = prompt {
                question.prompt = trim_limit(prompt, 4000)?;
            }
            if let Some(answer) = answer {
                question.answer = trim_limit(answer, 4000)?;
            }
            draft.cursor = Some(question_id);
        }
        Edit::SetPhoto {
            question_id,
            answer,
            photo_id,
        } => {
            let question = draft
                .topics
                .iter_mut()
                .flat_map(|topic| &mut topic.questions)
                .find(|question| question.id == question_id)
                .ok_or_else(missing)?;
            if answer {
                if question.answer_photo != photo_id || photo_id != question.prompt_photo {
                    question.cutoff_ms = None;
                }
                question.answer_photo = photo_id;
            } else {
                question.prompt_photo = photo_id;
            }
        }
        Edit::SetCutoff {
            question_id,
            cutoff_ms,
        } => {
            let card = draft
                .topics
                .iter_mut()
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
            card.cutoff_ms = cutoff_ms;
        }
        Edit::RemoveQuestion {
            question_id,
            confirm,
        } => {
            let questions = draft
                .topics
                .iter_mut()
                .find(|topic| topic.questions.iter().any(|q| q.id == question_id))
                .map(|topic| &mut topic.questions)
                .ok_or_else(missing)?;
            let index = questions.iter().position(|q| q.id == question_id).unwrap();
            let question = &questions[index];
            if !confirm && (!question.prompt.is_empty() || !question.answer.is_empty()) {
                return Err(confirm_required());
            }
            questions.remove(index);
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
        .access(headers, true, move |mut db| {
            let tx = db
                .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
                .map_err(database)?;
            let mut draft = load(&tx, id)?;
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
                Edit::SetPhoto { question_id, answer, photo_id } => Some((*question_id, *answer,
                    photo_id.as_deref().map(|id| assets::media_type(&photos,id)).transpose()?)),
                _ => None,
            };
            edit(&mut draft, input.edit)?;
            if let Some((id, answer, mime)) = media
                && let Some(card) = draft.topics.iter_mut().flat_map(|topic| &mut topic.questions).find(|card| card.id == id)
            {
                if answer { card.answer_mime = mime.map(str::to_owned); } else { card.prompt_mime = mime.map(str::to_owned);
                    card.cutoff_ms = None; }
            }
            draft.revision += 1;
            tx.execute(
                "UPDATE drafts SET body=?, updated_at=unixepoch() WHERE id=?",
                params![
                    serde_json::to_string(&draft).map_err(database)?,
                    id.to_string()
                ],
            )
            .map_err(database)?;
            tx.execute(
                "INSERT INTO draft_receipts VALUES (?, ?, ?)",
                params![id.to_string(), input.operation_id.to_string(), i64::try_from(draft.revision).map_err(database)?],
            )
            .map_err(database)?;
            tx.commit().map_err(database)?;
            Ok(Json(view(draft)))
        })
        .await
}

#[derive(Deserialize)]
struct Export {
    revision: u64,
}

async fn export(
    State(store): State<Store>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    Json(input): Json<Export>,
) -> Result<axum::response::Response, ApiError> {
    let photos = store.photos.clone();
    let content = store
        .access(headers, false, move |db| {
            let draft = load(&db, id)?;
            if draft.revision != input.revision {
                return Err(ApiError::new(StatusCode::CONFLICT, "REVISION_CONFLICT"));
            }
            archive::encode(draft, &photos)
        })
        .await?;
    archive::response(content).await
}

async fn import(
    State(store): State<Store>,
    headers: HeaderMap,
    body: Body,
) -> Result<(StatusCode, Json<Value>), ApiError> {
    store.lobby.verify_host(&headers)?;
    let photos = store.photos.clone();
    let file = archive::receive(body, &photos).await?;
    let mut draft = store
        .access(headers.clone(), false, move |_| {
            archive::decode(file, &photos, false)
        })
        .await?;
    draft.id = Uuid::new_v4();
    draft.revision = 0;
    let result = store
        .access(headers, true, move |db| {
            db.execute(
                "INSERT INTO drafts(id, body) VALUES (?, ?)",
                params![
                    draft.id.to_string(),
                    serde_json::to_string(&draft).map_err(database)?
                ],
            )
            .map_err(database)?;
            Ok(view(draft))
        })
        .await?;
    Ok((StatusCode::CREATED, Json(result)))
}

async fn upload_photo(
    State(store): State<Store>,
    Path(id): Path<Uuid>,
    headers: HeaderMap,
    body: Body,
) -> Result<(StatusCode, Json<assets::Media>), ApiError> {
    store.lobby.verify_host(&headers)?;
    let photos = store.photos.clone();
    let input = archive::receive_limited(body, &photos, assets::MEDIA_LIMIT).await?;
    let media = store
        .access(headers, false, move |db| {
            load(&db, id)?;
            let mut staging = tempfile::NamedTempFile::new_in(&photos).map_err(database)?;
            let media = assets::copy_and_hash(input, staging.as_file_mut(), assets::MEDIA_LIMIT)?;
            assets::install(staging, &media, &photos)?;
            Ok(media)
        })
        .await?;
    Ok((StatusCode::CREATED, Json(media)))
}

async fn preview_photo(
    State(store): State<Store>,
    Path((id, photo)): Path<(Uuid, String)>,
    headers: HeaderMap,
) -> Result<axum::response::Response, ApiError> {
    store
        .access(headers.clone(), false, move |db| {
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
        .await?;
    assets::serve(&store.photos, &photo, &headers).await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cutoff_is_only_editable_for_a_shared_recording() {
        let mut draft = Draft::new("Пак".into());
        let question_id = Uuid::new_v4();
        draft.topics.push(Topic {
            id: Uuid::new_v4(),
            round_id: Some(draft.rounds[0]),
            round_slot: Some(0),
            pool_slot: None,
            name: "Тема".into(),
            questions: vec![crate::pack::Question {
                id: question_id,
                difficulty: Difficulty::Easy,
                slot: Some(0),
                prompt: "Вопрос".into(),
                answer: "Ответ".into(),
                prompt_photo: Some("recording".into()),
                answer_photo: None,
                prompt_mime: Some("audio/wav".into()),
                answer_mime: None,
                cutoff_ms: None,
            }],
        });
        let set_cutoff = || Edit::SetCutoff {
            question_id,
            cutoff_ms: Some(1500),
        };
        let attach = |id: &str| Edit::SetPhoto {
            question_id,
            answer: true,
            photo_id: Some(id.into()),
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
