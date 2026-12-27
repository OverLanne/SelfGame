use crate::final_round::FinalRound;
use crate::pack::{Difficulty, Draft, FINAL_RESERVE, Question, TopicMode, field_quota};
use crate::pack::{FinalConfig, FinalMode, FinalSource};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use uuid::Uuid;

const FINAL_WAIT_MS: u64 = 120_000;
const AUTO_REVEAL_MS: u64 = 1_600;
const SCORE_LIMIT: i64 = (1 << 52) - 1;

fn bounded_score_delta(score: i64, delta: i64) -> i64 {
    score.saturating_add(delta).clamp(-SCORE_LIMIT, SCORE_LIMIT) - score
}

#[derive(Clone, Deserialize, Serialize)]
struct Cell {
    #[serde(with = "crate::live_store::question_id")]
    question: Question,
    used: bool,
    event: Option<Event>,
}
#[derive(Clone, Deserialize, Serialize)]
struct Row {
    #[serde(default)]
    single_answer: bool,
    name: String,
    cells: Vec<Cell>,
}

#[derive(Clone, Deserialize, Serialize)]
pub struct Board {
    #[serde(default)]
    draw: Draw,
    #[serde(default)]
    warmup: bool,
    rounds: Vec<Vec<Row>>,
    #[serde(skip)]
    warmup_candidates: Vec<WarmupCandidate>,
    #[serde(with = "crate::live_store::question_bank")]
    reserve: Vec<(String, Vec<Question>)>,
}

type FinalQuestionKey<'a> = (String, Option<(&'a str, u64, Option<u64>)>);

pub(crate) fn final_question_key(question: &Question) -> FinalQuestionKey<'_> {
    let prompt = question
        .prompt
        .split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase();
    let media = question.prompt_photo.as_deref().map(|id| {
        let clip = question.clip(false);
        (id, clip.start_ms, clip.end_ms)
    });
    (prompt, media)
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct WarmupSettings {
    enabled: bool,
    topic: Option<Uuid>,
    counts: [usize; 3],
    #[serde(default, skip_serializing_if = "Option::is_none")]
    replacement: Option<Uuid>,
}

#[derive(Clone)]
struct WarmupCandidate {
    single_answer: bool,
    id: Uuid,
    name: String,
    // The immutable draw catalog already owns all questions, including attachments.
    topic_index: usize,
    counts: [usize; 3],
    double_points: bool,
    position: Option<(usize, usize)>,
    replacements: Vec<Uuid>,
}

impl WarmupCandidate {
    fn questions<'a>(&self, draw: &'a Draw) -> impl Iterator<Item = &'a Question> {
        draw.topics[self.topic_index]
            .questions
            .iter()
            .filter(|q| !q.special_final && q.final_hints.is_none())
    }

    fn draw_row(&self, draw: &Draw, counts: [usize; 3], double: bool) -> Row {
        let mut cells = Vec::new();
        for (level, count) in counts.into_iter().enumerate() {
            if count == 0 {
                continue;
            }
            let mut choices: Vec<_> = self
                .questions(draw)
                .filter(|q| q.difficulty.index() == level)
                .collect();
            choices.sort_by_cached_key(|q| draw.rank(q));
            choices.truncate(count);
            choices.sort_by_cached_key(|_| Uuid::new_v4());
            cells.extend(choices.into_iter().cloned().map(|question| Cell {
                question,
                used: false,
                event: None,
            }));
        }
        if double && let Some(cell) = cells.iter_mut().min_by_key(|_| Uuid::new_v4()) {
            cell.event = Some(Event::Double);
        }
        Row {
            single_answer: self.single_answer,
            name: self.name.clone(),
            cells,
        }
    }

    fn matches(&self, settings: &WarmupSettings) -> bool {
        settings.topic.is_none_or(|id| id == self.id)
            && match (self.position, settings.replacement) {
                (None, None) => true,
                (Some(_), Some(id)) => {
                    settings.topic == Some(self.id) && self.replacements.contains(&id)
                }
                _ => false,
            }
            && self
                .counts
                .into_iter()
                .zip(settings.counts)
                .all(|(have, need)| have >= need)
    }
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct Draw {
    #[serde(default)]
    config: FinalConfig,
    // Previous games only. The current draw remains stable across reconnects.
    history: HashMap<Uuid, (u64, u64)>,
    discarded: HashSet<Uuid>,
    #[serde(skip)]
    topics: Vec<crate::pack::Topic>,
}
impl Draw {
    fn topic_rank<'a>(&self, cards: impl Iterator<Item = &'a Question>) -> (u64, u64, Uuid) {
        let (plays, recent) = cards
            .filter_map(|q| self.history.get(&q.id))
            .fold((0, 0), |(total, last), &(count, seen)| {
                (total + count, last.max(seen))
            });
        (plays, recent, Uuid::new_v4())
    }

    fn rank(&self, q: &Question) -> ((u64, u64), Uuid) {
        (
            self.history.get(&q.id).copied().unwrap_or_default(),
            Uuid::new_v4(),
        )
    }
}
impl Board {
    fn final_bank(&self) -> Vec<(&str, Vec<&Question>)> {
        if let Some((name, q)) = self.fixed() {
            return vec![(name, vec![q])];
        }
        if self.draw.config.source == FinalSource::Topics {
            return self
                .topic_finals()
                .map(|(name, q)| (name, vec![q]))
                .collect();
        }
        self.random_bank()
    }

    fn topic_finals(&self) -> impl Iterator<Item = (&str, &Question)> {
        self.reserve.iter().filter_map(|(name, cards)| {
            if self.warmup
                && self.rounds[0][0].name.trim().to_lowercase() == name.trim().to_lowercase()
            {
                return None;
            }
            let q = cards.iter().find(|q| q.final_hints.is_some())?;
            if self.draw.config.mode == FinalMode::Hints
                && q.final_hints.as_ref()?.iter().any(|s| s.trim().is_empty())
            {
                return None;
            }
            Some((name.as_str(), q))
        })
    }

    fn fixed(&self) -> Option<(&str, &Question)> {
        if self.draw.config.source == FinalSource::Topics {
            return None;
        }
        self.reserve.iter().find_map(|(name, cards)| {
            cards
                .iter()
                .find(|q| {
                    if self.draw.config.source == FinalSource::Pack {
                        q.final_hints.is_some()
                    } else {
                        q.special_final
                    }
                })
                .map(|q| (name.as_str(), q))
        })
    }

    // Keep two different candidates for a duel until the chosen theme is known.
    fn extra_cards(&self) -> Vec<(&str, &Question)> {
        let mut cards: Vec<_> = self
            .random_bank()
            .into_iter()
            .flat_map(|(name, qs)| qs.into_iter().map(move |q| (name, q)))
            .collect();
        cards.sort_by_cached_key(|(_, q)| self.draw.rank(q));
        let mut seen = HashSet::new();
        if let Some((_, fixed)) = self.fixed() {
            seen.insert(final_question_key(fixed));
        }
        if self.draw.config.source == FinalSource::Topics {
            seen.extend(self.topic_finals().map(|(_, q)| final_question_key(q)));
        }
        cards.retain(|(_, q)| seen.insert(final_question_key(q)));
        cards
    }

    fn required_extra(&self) -> usize {
        match self.draw.config.mode {
            FinalMode::Duel => 2usize,
            FinalMode::Blitz => 3,
            _ => 0,
        }
        .saturating_sub(usize::from(
            self.fixed().is_some() || self.draw.config.source == FinalSource::Topics,
        ))
    }

    // Stop as soon as the reserve is sufficient. Validation runs on every lobby
    // snapshot and must not draw or shuffle the cards.
    fn reserve_keys<'a>(
        &'a self,
        taken: &HashSet<FinalQuestionKey<'a>>,
        needed: usize,
    ) -> HashSet<FinalQuestionKey<'a>> {
        let mut keys = HashSet::new();
        let dedicated: HashSet<_> = if self.draw.config.source == FinalSource::Topics {
            self.topic_finals()
                .map(|(_, q)| final_question_key(q))
                .collect()
        } else {
            HashSet::new()
        };
        for card in self
            .reserve_pool()
            .flat_map(|(_, cards)| cards)
            .filter(|q| q.final_hints.is_none())
        {
            let key = final_question_key(card);
            if !taken.contains(&key)
                && !dedicated.contains(&key)
                && keys.insert(key)
                && keys.len() >= needed
            {
                break;
            }
        }
        keys
    }

    fn enough_extra_cards(&self) -> bool {
        let required = self.required_extra();
        let mut taken = self.occupied_prompts(true);
        if let Some((_, card)) = self.fixed() {
            taken.insert(final_question_key(card));
        }
        self.reserve_keys(&taken, required).len() >= required
    }

    fn final_issue(&self) -> Option<&'static str> {
        if self.draw.config.source == FinalSource::Pack && self.fixed().is_none() {
            return Some("Заполните вопрос и ответ на шаге «Финал».");
        }
        if self.draw.config.source == FinalSource::Topics && self.topic_finals().next().is_none() {
            return Some(if self.draw.config.mode == FinalMode::Hints {
                "В готовой теме заполните карточку «Финал» и три подсказки."
            } else {
                "Заполните карточку «Финал» хотя бы в одной готовой теме."
            });
        }
        match self.draw.config.mode {
            FinalMode::Hints
                if self.draw.config.source != FinalSource::Topics
                    && self.fixed().is_none_or(|(_, q)| {
                        q.final_hints
                            .as_ref()
                            .unwrap_or(&self.draw.config.hints)
                            .iter()
                            .any(|h| h.trim().is_empty())
                    }) =>
            {
                Some(
                    "Для режима «3 подсказки» задайте финальный вопрос и заполните все три подсказки в конструкторе.",
                )
            }
            FinalMode::Blitz | FinalMode::Duel if !self.enough_extra_cards() => Some(
                "В резерве недостаточно разных сложных вопросов для этого режима. Добавьте вопросы в конструкторе.",
            ),
            _ => None,
        }
    }

    fn occupied_prompts(&self, include_unplayed: bool) -> HashSet<FinalQuestionKey<'_>> {
        let mut prompts: HashSet<_> = self
            .rounds
            .iter()
            .flatten()
            .flat_map(|row| &row.cells)
            .filter(|cell| cell.used || include_unplayed)
            .map(|cell| final_question_key(&cell.question))
            .collect();
        // Swapping a card removes it from the field, but not necessarily from
        // the hard reserve. Keep both its ID and equivalent prompts out of play.
        if !self.draw.discarded.is_empty() {
            prompts.extend(
                self.draw
                    .topics
                    .iter()
                    .flat_map(|t| &t.questions)
                    .filter(|q| self.draw.discarded.contains(&q.id))
                    .map(final_question_key),
            );
        }
        prompts
    }

    fn reserve_pool(&self) -> impl Iterator<Item = &(String, Vec<Question>)> {
        let warmup = self
            .warmup
            .then(|| self.rounds[0][0].name.trim().to_lowercase());
        self.reserve
            .iter()
            .filter(move |(name, _)| {
                warmup
                    .as_ref()
                    .is_none_or(|w| *w != name.trim().to_lowercase())
            })
            .filter(|(_, cards)| {
                cards
                    .iter()
                    .filter(|q| q.final_hints.is_none())
                    .take(FINAL_RESERVE)
                    .count()
                    >= FINAL_RESERVE
            })
    }

    fn random_bank(&self) -> Vec<(&str, Vec<&Question>)> {
        let used = self.occupied_prompts(self.required_extra() > 0);
        self.reserve_pool()
            .filter_map(|(name, cards)| {
                let mut fresh: Vec<_> = cards
                    .iter()
                    .filter(|q| q.final_hints.is_none() && !used.contains(&final_question_key(q)))
                    .collect();
                fresh.sort_by_cached_key(|q| self.draw.rank(q));
                (!fresh.is_empty()).then_some((name.as_str(), fresh))
            })
            .collect()
    }

    fn prepare_questions(pack: &mut Draft) {
        for topic in pack
            .topics
            .iter_mut()
            .chain(&mut pack.warmup.topics)
            .chain(&mut pack.final_topic)
        {
            topic.questions.retain(|q| q.ready_for(topic.quiz_count));
            if topic.quiz_count == 0 {
                for question in &mut topic.questions {
                    question.quiz = None;
                }
            }
        }
    }

    #[cfg(test)]
    pub fn from_pack(pack: Draft) -> Self {
        Self::draw(pack, Default::default())
    }
    pub fn draw(mut pack: Draft, mut history: HashMap<Uuid, (u64, u64)>) -> Self {
        Self::prepare_questions(&mut pack);
        let ids: HashSet<_> = pack
            .topics
            .iter()
            .chain(&pack.warmup.topics)
            .chain(&pack.final_topic)
            .flat_map(|t| t.questions.iter().map(|q| q.id))
            .collect();
        history.retain(|id, _| ids.contains(id));
        let draw = Draw {
            config: pack.final_config.clone(),
            history,
            ..Default::default()
        };
        let round_count = pack.rounds.len();
        let mut topics: Vec<_> = pack.active_topics().cloned().collect();
        let capacity = round_count * pack.topics_per_round;
        // Prefer less played topics for spare seats. Shuffle the selected pool
        // independently so favorites and new topics can land in any round.
        topics.sort_by_cached_key(|t| {
            (
                pack.topic_mode == TopicMode::SharedPool && t.exclude_from_rounds,
                pack.topic_mode == TopicMode::SharedPool && !t.favorite,
                draw.topic_rank(t.questions.iter()),
            )
        });
        if pack.topic_mode == TopicMode::SharedPool {
            topics[..capacity].sort_by_cached_key(|_| Uuid::new_v4());
        }
        let mut rounds = Vec::with_capacity(round_count);
        let mut reserve: Vec<(String, Vec<Question>)> = Vec::new();
        for (index, round) in pack.rounds.iter().copied().enumerate() {
            let mut rows = Vec::new();
            for _ in 0..pack.topics_per_round {
                let position = topics
                    .iter()
                    .position(|topic| {
                        pack.topic_mode == TopicMode::SharedPool || topic.round_id == Some(round)
                    })
                    .expect("validated topic quota");
                let mut topic = topics.remove(position);
                topic
                    .questions
                    .sort_by_cached_key(|q| (q.special_final, draw.rank(q)));
                let mut cells = Vec::new();
                for (difficulty, count) in [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard]
                    .into_iter()
                    .zip(field_quota(index, round_count, pack.questions_per_topic))
                {
                    let first = cells.len();
                    for _ in 0..count {
                        let position = topic
                            .questions
                            .iter()
                            .position(|q| q.final_hints.is_none() && q.difficulty == difficulty)
                            .expect("validated question quota");
                        cells.push(Cell {
                            question: topic.questions.remove(position),
                            used: false,
                            event: None,
                        });
                    }
                    cells[first..].sort_by_cached_key(|_| Uuid::new_v4());
                }
                if topic.double_points
                    && let Some(cell) = cells.iter_mut().min_by_key(|_| Uuid::new_v4())
                {
                    cell.event = Some(Event::Double);
                }
                reserve.push((
                    topic.name.clone(),
                    topic
                        .questions
                        .into_iter()
                        .filter(|question| question.difficulty == Difficulty::Hard)
                        .collect(),
                ));
                rows.push(Row {
                    single_answer: topic.single_answer,
                    name: topic.name,
                    cells,
                });
            }
            rows.sort_by_cached_key(|_| Uuid::new_v4());
            rounds.push(rows);
        }
        reserve.extend(
            topics
                .into_iter()
                .filter(|topic| {
                    pack.topic_mode == TopicMode::SharedPool || topic.round_id.is_some()
                })
                .map(|topic| {
                    (
                        topic.name,
                        topic
                            .questions
                            .into_iter()
                            .filter(|q| q.difficulty == Difficulty::Hard)
                            .collect(),
                    )
                }),
        );
        if pack.final_config.source != FinalSource::Topics {
            for (_, cards) in &mut reserve {
                cards.retain(|q| q.final_hints.is_none());
            }
        }
        if pack.final_config.source == FinalSource::Pack
            && let Some(topic) = &pack.final_topic
        {
            reserve.insert(0, (topic.name.clone(), topic.questions.clone()));
        }
        let mut board = Self {
            draw,
            rounds,
            reserve,
            warmup: false,
            warmup_candidates: Vec::new(),
        };
        board.load_warmup_candidates(&pack);
        board
    }

    fn load_warmup_candidates(&mut self, pack: &Draft) {
        self.draw.topics = pack
            .active_topics()
            .chain(&pack.warmup.topics)
            .cloned()
            .collect();
        let mut positions = HashMap::new();
        let mut occupied_names = HashMap::new();
        for (round, rows) in self.rounds.iter().enumerate() {
            for (row, value) in rows.iter().enumerate() {
                if let Some(cell) = value.cells.first() {
                    positions.insert(cell.question.id, (round, row));
                }
                *occupied_names
                    .entry(value.name.trim().to_lowercase())
                    .or_insert(0) += 1;
            }
        }
        let free: Vec<_> = pack
            .active_topics()
            .filter(|t| {
                !t.name.trim().is_empty()
                    && !occupied_names.contains_key(&t.name.trim().to_lowercase())
            })
            .filter(|t| {
                pack.topic_mode != TopicMode::SharedPool || (!t.favorite && !t.exclude_from_rounds)
            })
            .map(|t| {
                let mut counts = [0; 3];
                for question in t
                    .questions
                    .iter()
                    .filter(|q| !q.special_final && q.final_hints.is_none())
                {
                    counts[question.difficulty.index()] += 1;
                }
                (t, counts)
            })
            .collect();
        self.warmup_candidates = pack
            .active_topics()
            .map(|t| (t, false))
            .chain(pack.warmup.topics.iter().map(|t| (t, true)))
            .enumerate()
            .filter_map(|(topic_index, (t, dedicated))| {
                if t.hidden {
                    return None;
                }
                let name = t.name.trim().to_lowercase();
                let position = (!dedicated)
                    .then(|| {
                        t.questions
                            .iter()
                            .find_map(|q| positions.get(&q.id).copied())
                    })
                    .flatten();
                let occupied = occupied_names.get(&name).copied().unwrap_or(0);
                if name.is_empty()
                    || occupied > usize::from(position.is_some())
                    || (!dedicated
                        && position.is_none()
                        && pack.topic_mode == TopicMode::SharedPool
                        && t.favorite)
                {
                    return None;
                }
                let replacements = position.map_or_else(Vec::new, |(round, row)| {
                    let quota = field_quota(
                        round,
                        self.rounds.len(),
                        self.rounds[round][row].cells.len(),
                    );
                    free.iter()
                        .filter(|(free, _)| {
                            pack.topic_mode == TopicMode::SharedPool
                                || free.round_id == Some(pack.rounds[round])
                        })
                        .filter(|(_, counts)| {
                            counts
                                .iter()
                                .copied()
                                .zip(quota)
                                .all(|(have, need)| have >= need)
                        })
                        .map(|(free, _)| free.id)
                        .collect()
                });
                if position.is_some() && replacements.is_empty() {
                    return None;
                }
                let mut counts = [0; 3];
                for q in t
                    .questions
                    .iter()
                    .filter(|q| !q.special_final && q.final_hints.is_none())
                {
                    counts[q.difficulty.index()] += 1;
                }
                counts
                    .iter()
                    .any(|count| *count > 0)
                    .then(|| WarmupCandidate {
                        single_answer: t.single_answer,
                        id: t.id,
                        name: t.name.clone(),
                        topic_index,
                        counts,
                        double_points: t.double_points,
                        position,
                        replacements,
                    })
            })
            .collect();
    }

    fn event_capacity(&self) -> usize {
        self.rounds
            .iter()
            .skip(usize::from(self.warmup))
            .flatten()
            .flat_map(|row| &row.cells)
            .filter(|cell| !matches!(cell.event, Some(Event::Double)))
            .count()
    }

    fn replacement_capacity(
        &self,
        base: usize,
        position: (usize, usize),
        replacement: &WarmupCandidate,
    ) -> usize {
        let (round, row) = position;
        base + usize::from(
            self.rounds[round][row]
                .cells
                .iter()
                .any(|c| matches!(c.event, Some(Event::Double))),
        ) - usize::from(replacement.double_points)
    }

    fn warmup_event_capacity(&self, settings: &WarmupSettings) -> usize {
        if settings.enabled
            && let Some(candidate) = self
                .warmup_candidates
                .iter()
                .find(|c| Some(c.id) == settings.topic)
            && let Some(position) = candidate.position
            && let Some(replacement) = self
                .warmup_candidates
                .iter()
                .find(|c| Some(c.id) == settings.replacement)
        {
            return self.replacement_capacity(self.event_capacity(), position, replacement);
        }
        self.event_capacity()
    }

    fn warmup_topics(&self) -> Vec<Value> {
        // The host receives this on every lobby snapshot. Reference the catalog
        // by index so reserve names are sent once and the frame stays bounded.
        let indices: HashMap<_, _> = self
            .warmup_candidates
            .iter()
            .enumerate()
            .map(|(index, candidate)| (candidate.id, index))
            .collect();
        self.warmup_candidates
            .iter()
            .map(|topic| {
                let replacements = topic.position.map(|_| {
                    topic
                        .replacements
                        .iter()
                        .filter_map(|id| indices.get(id))
                        .collect::<Vec<_>>()
                });
                json!({
                    "id":topic.id,
                    "name":topic.name,
                    "counts":topic.counts,
                    "round":topic.position.map(|(round, _)| round + 1),
                    "doublePoints":topic.double_points,
                    "replacementIndices":replacements,
                })
            })
            .collect()
    }

    fn valid_warmup(&self, settings: &WarmupSettings) -> bool {
        !settings.enabled
            || (settings.counts.iter().any(|&n| n > 0)
                && self
                    .warmup_candidates
                    .iter()
                    .any(|candidate| candidate.matches(settings)))
    }

    fn start_warmup(
        &mut self,
        settings: &WarmupSettings,
        protect_final: bool,
    ) -> Result<(), &'static str> {
        if !settings.enabled || self.warmup {
            return Ok(());
        }
        let mut choices: Vec<_> = self
            .warmup_candidates
            .iter()
            .filter(|candidate| candidate.matches(settings))
            .collect();
        choices.sort_by_cached_key(|t| self.draw.topic_rank(t.questions(&self.draw)));
        let check_reserve = protect_final
            && (self.required_extra() > 0 || self.draw.config.source == FinalSource::Topics);
        let fixed_theme = (protect_final && self.draw.config.source == FinalSource::Reserve)
            .then(|| self.fixed().map(|(name, _)| name.trim().to_lowercase()))
            .flatten();
        for candidate in choices {
            if fixed_theme
                .as_ref()
                .is_some_and(|name| *name == candidate.name.trim().to_lowercase())
            {
                continue;
            }
            let warmup = candidate.draw_row(&self.draw, settings.counts, false);
            let mut used: HashSet<_> = warmup.cells.iter().map(|cell| cell.question.id).collect();
            let mut original = None;
            if let (Some((round, row)), Some(id)) = (candidate.position, settings.replacement) {
                let replacement = self
                    .warmup_candidates
                    .iter()
                    .find(|c| c.id == id)
                    .ok_or("INVALID_SETTINGS")?;
                let quota = field_quota(
                    round,
                    self.rounds.len(),
                    self.rounds[round][row].cells.len(),
                );
                let new_row = replacement.draw_row(&self.draw, quota, replacement.double_points);
                used.extend(new_row.cells.iter().map(|cell| cell.question.id));
                original = Some((
                    round,
                    row,
                    std::mem::replace(&mut self.rounds[round][row], new_row),
                ));
            }
            self.rounds.insert(0, vec![warmup]);
            self.warmup = true;
            // Validation excludes the warmup by name and replacement cards by prompt.
            // Keep the reserve intact until a compatible draw has been found.
            if check_reserve && self.final_issue().is_some() {
                self.rounds.remove(0);
                self.warmup = false;
                if let Some((round, row, old)) = original {
                    self.rounds[round][row] = old;
                }
                continue;
            }
            for (_, bank) in &mut self.reserve {
                bank.retain(|q| !used.contains(&q.id));
            }
            return Ok(());
        }
        Err("FINAL_WARMUP_CONFLICT")
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
enum Phase {
    Lobby,
    Round,
    Themes,
    Building,
    Waiting,
    Field,
    Cat,
    Auction,
    Preparing,
    Reading,
    Buzz,
    Answer,
    Review,
    RoundComplete,
    RoundSummary,
    Final,
    Finished,
    // Before bidding or assigning. Old Preparing checkpoints still open the question directly.
    Teaser,
}

#[derive(Clone, Copy, Deserialize, Serialize)]
enum Event {
    Double,
    RiskFree,
    Cat,
    Auction,
}

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    #[serde(default = "default_prepare")]
    prepare: u64,
    #[serde(default)]
    warmup: WarmupSettings,
    #[serde(default = "default_final_enabled")]
    final_enabled: bool,
    read: u64,
    buzz: u64,
    answer: u64,
    #[serde(default)]
    unlimited_answer: bool,
    cats: usize,
    auctions: usize,
    #[serde(default)]
    risk_free: usize,
    #[serde(default)]
    doubles: usize,
    penalty: bool,
    #[serde(default)]
    autoplay: bool,
    first: Option<String>,
}

fn default_prepare() -> u64 {
    2
}

fn default_final_enabled() -> bool {
    true
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            prepare: default_prepare(),
            warmup: WarmupSettings::default(),
            final_enabled: default_final_enabled(),
            read: 8,
            buzz: 10,
            answer: 10,
            unlimited_answer: true,
            cats: 0,
            auctions: 0,
            risk_free: 0,
            doubles: 0,
            penalty: true,
            autoplay: false,
            first: None,
        }
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "type", content = "payload")]
enum Action {
    #[serde(rename = "room.start")]
    Start {},
    #[serde(rename = "room.settings")]
    Settings(Settings),
    #[serde(rename = "room.review")]
    RoomReview { open: bool },
    #[serde(rename = "game.pause")]
    Pause {},
    #[serde(rename = "cat.assign")]
    Assign { player: String },
    #[serde(rename = "auction.bid")]
    Bid { amount: i64 },
    #[serde(rename = "phase.advance")]
    Advance {},
    #[serde(rename = "question.replace")]
    Replace {},
    #[serde(rename = "media.expand")]
    Expand { answer: bool, expanded: bool },
    #[serde(rename = "media.playback")]
    MediaPlayback {
        asset: String,
        answer: bool,
        playing: bool,
        #[serde(default)]
        full: bool,
        #[serde(rename = "positionMs")]
        position_ms: u64,
    },
    #[serde(rename = "board.choose")]
    Choose { row: usize, column: usize },
    #[serde(rename = "buzz.press")]
    Buzz {},
    #[serde(rename = "buzz.lockAck")]
    LockAck {},
    #[serde(rename = "answer.judge")]
    Judge { correct: bool },
    #[serde(rename = "answer.publish")]
    Publish {},
    #[serde(rename = "board.skip")]
    Skip {},
    #[serde(rename = "score.adjust")]
    Adjust {
        player: String,
        delta: i64,
        reason: String,
    },
    #[serde(rename = "score.transfer")]
    TransferScore {
        from: String,
        to: String,
        amount: i64,
        reason: String,
    },
    #[serde(rename = "game.finish")]
    Finish {},
    #[serde(rename = "turn.transfer")]
    Transfer { player: String },
    #[serde(rename = "final.exclude")]
    Exclude { index: usize },
    #[serde(rename = "final.bet")]
    FinalBet { amount: i64 },
    #[serde(rename = "final.split")]
    FinalSplit { parts: [i64; 3] },
    #[serde(rename = "final.signal")]
    FinalSignal {},
    #[serde(rename = "final.answer")]
    FinalAnswer { answer: Option<String> },
    #[serde(rename = "final.skipPending")]
    FinalSkipPending { players: Vec<String> },
    #[serde(rename = "final.next")]
    FinalNext {},
    #[serde(rename = "final.judge")]
    FinalJudge { correct: bool },
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Command {
    pub id: String,
    pub phase_id: Uuid,
    #[serde(flatten)]
    action: Action,
}

#[derive(Deserialize, Serialize)]
struct Race {
    id: Uuid,
    #[serde(skip, default = "Instant::now")]
    start: Instant,
    entries: Vec<(String, u128)>,
    locked: HashSet<String>,
    eligible: Vec<String>,
    closed: bool,
}

struct Playback {
    full: bool,
    position_ms: u64,
    started: Option<Instant>,
}

impl Playback {
    fn position(&self, now: Instant) -> u64 {
        self.position_ms
            + self.started.map_or(0, |time| {
                now.saturating_duration_since(time).as_millis() as u64
            })
    }

    fn view(&self, now: Instant) -> Value {
        json!({"positionMs":self.position(now),"playing":self.started.is_some(),"full":self.full})
    }
}

#[derive(Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScoreProgress {
    peak: i64,
    last_delta: i64,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
enum AutoReveal {
    Timeout,
    Skip,
}

#[derive(Deserialize, Serialize)]
pub struct Game {
    #[serde(default)]
    expanded: bool,
    #[serde(skip)]
    opened: Vec<Uuid>,
    #[serde(skip)]
    replacement_counts: std::sync::OnceLock<(usize, usize)>,
    #[serde(default = "Uuid::new_v4")]
    id: Uuid,
    board: Board,
    phase: Phase,
    phase_id: Uuid,
    #[serde(skip)]
    deadline: Option<Instant>,
    #[serde(default)]
    buzz_left_ms: Option<u64>,
    round: usize,
    selection: (usize, usize),
    chooser: Option<String>,
    speaker: Option<String>,
    scores: HashMap<String, i64>,
    score_progress: HashMap<String, ScoreProgress>,
    attempted: HashSet<String>,
    race: Option<Race>,
    settings: Settings,
    #[serde(skip)]
    paused_at: Option<Instant>,
    exclusive: Option<String>,
    cat_nominee: Option<String>,
    // The next chooser may change as soon as the answer is scored.
    #[serde(default)]
    cat_sender: Option<String>,
    top_bid: Option<(String, i64)>,
    public_answer: bool,
    #[serde(default)]
    auto_reveal: Option<AutoReveal>,
    #[serde(skip)]
    media_playback: [Option<Playback>; 2],
    start_review: bool,
    round_start_scores: HashMap<String, i64>,
    verdict: Option<Value>,
    bids: Vec<(String, i64)>,
    #[serde(default)]
    journal_count: u64,
    #[serde(skip)]
    journal_updates: Vec<Value>,
    final_round: Option<FinalRound>,
    final_scores: HashMap<String, i64>,
    participants: Vec<String>,
}

impl Game {
    pub fn new(board: Board) -> Self {
        Self {
            id: Uuid::new_v4(),
            board,
            phase: Phase::Lobby,
            phase_id: Uuid::new_v4(),
            deadline: None,
            buzz_left_ms: None,
            round: 0,
            selection: (0, 0),
            chooser: None,
            speaker: None,
            scores: HashMap::new(),
            score_progress: HashMap::new(),
            attempted: HashSet::new(),
            race: None,
            settings: Settings::default(),
            paused_at: None,
            exclusive: None,
            cat_nominee: None,
            cat_sender: None,
            top_bid: None,
            expanded: false,
            opened: vec![],
            replacement_counts: Default::default(),
            public_answer: false,
            auto_reveal: None,
            media_playback: [None, None],
            start_review: false,
            round_start_scores: HashMap::new(),
            verdict: None,
            bids: Vec::new(),
            journal_count: 0,
            journal_updates: Vec::new(),
            final_round: None,
            final_scores: HashMap::new(),
            participants: Vec::new(),
        }
    }

    fn change_score(&mut self, player: &str, delta: i64) -> i64 {
        let score = self.scores.entry(player.to_owned()).or_default();
        let delta = bounded_score_delta(*score, delta);
        *score += delta;
        if delta != 0 {
            let progress = self.score_progress.entry(player.to_owned()).or_default();
            progress.peak = progress.peak.max(*score);
            progress.last_delta = delta;
        }
        delta
    }

    fn set_phase(&mut self, phase: Phase, duration_ms: Option<u64>, now: Instant) {
        self.phase = phase;
        self.auto_reveal = None;
        self.expanded = false;
        self.media_playback = [None, None];
        self.phase_id = Uuid::new_v4();
        self.deadline =
            duration_ms.map(|ms| self.paused_at.unwrap_or(now) + Duration::from_millis(ms));
    }

    fn prepare_question(&mut self, now: Instant) {
        self.set_phase(Phase::Preparing, Some(self.settings.prepare * 1000), now);
    }

    fn begin_reading(&mut self, now: Instant) {
        let clip = self
            .current()
            .question
            .prompt_mime
            .as_deref()
            .is_some_and(|mime| !crate::assets::is_picture(mime));
        self.set_phase(
            Phase::Reading,
            (!clip).then_some(self.settings.read * 1000),
            now,
        );
    }

    fn risk_free(&self) -> bool {
        self.settings.risk_free > 0 && matches!(self.current().event, Some(Event::RiskFree))
    }

    pub fn take_opened(&mut self) -> Vec<Uuid> {
        std::mem::take(&mut self.opened)
    }

    fn can_replace(&self) -> bool {
        !self.public_answer
            && (matches!(self.phase, Phase::Reading | Phase::Preparing)
                || (self.phase == Phase::Answer && self.risk_free()))
    }

    fn replacements(&self) -> Vec<&Question> {
        if !self.can_replace() {
            return vec![];
        }
        let q = &self.current().question;
        let Some(topic) = self
            .board
            .draw
            .topics
            .iter()
            .find(|t| t.questions.iter().any(|c| c.id == q.id))
        else {
            return vec![];
        };
        let mut taken = self.board.occupied_prompts(true);
        let fixed = self.board.fixed();
        if let Some((_, card)) = fixed {
            taken.insert(final_question_key(card));
        }
        if self.settings.final_enabled {
            // Count only enough distinct prompts to allow a swap. Generating a
            // randomized final bank for each host snapshot is unnecessary.
            let by_topic = self.board.draw.config.source == FinalSource::Topics;
            if by_topic {
                taken.extend(
                    self.board
                        .topic_finals()
                        .map(|(_, card)| final_question_key(card)),
                );
            }
            let required = self
                .board
                .required_extra()
                .max(usize::from(!by_topic && fixed.is_none()));
            if required > 0 {
                let reserve = self.board.reserve_keys(&taken, required + 1);
                if reserve.len() <= required {
                    taken.extend(reserve);
                }
            }
        }
        topic
            .questions
            .iter()
            .filter(|c| {
                c.difficulty == q.difficulty
                    && !c.special_final
                    && c.final_hints.is_none()
                    && !taken.contains(&final_question_key(c))
            })
            .collect()
    }

    fn auction_limit(&self, id: &str) -> i64 {
        let score = self.scores.get(id).copied().unwrap_or_default();
        score.max(100).min(SCORE_LIMIT - score.abs())
    }

    fn bid_range(&self, id: &str, now: Instant) -> Option<std::ops::RangeInclusive<i64>> {
        if self.paused_at.is_some() || self.deadline.is_none_or(|end| end <= now) {
            return None;
        }
        let minimum = match &self.top_bid {
            Some((leader, _)) if leader == id => return None,
            Some((_, amount)) => amount + 1,
            None => 100,
        };
        let limit = self.auction_limit(id);
        (minimum <= limit).then_some(minimum..=limit)
    }

    fn question_price(&self) -> i64 {
        let nominal = self.value(self.selection.1);
        if matches!(self.current().event, Some(Event::Double)) {
            return 2 * nominal;
        }
        self.top_bid.as_ref().map_or(nominal, |(_, amount)| *amount)
    }

    fn opened_risk_questions(&self) -> usize {
        self.board
            .rounds
            .iter()
            .flatten()
            .flat_map(|row| &row.cells)
            .filter(|cell| cell.used && matches!(cell.event, Some(Event::RiskFree)))
            .count()
    }

    fn record_risk_pass(&mut self) {
        self.record_journal(json!({"player":self.exclusive,"delta":0,"reason":"Вопрос без риска · без ответа","round":self.round_number()}));
    }

    fn current(&self) -> &Cell {
        &self.board.rounds[self.round][self.selection.0].cells[self.selection.1]
    }

    fn round_number(&self) -> usize {
        self.round + 1 - usize::from(self.board.warmup)
    }

    fn value(&self, column: usize) -> i64 {
        if self.round_number() == 0 {
            return 100;
        }
        ((column + 1) * self.round_number() * 100) as i64
    }

    pub fn view(&self, host: bool, player: Option<&str>, now: Instant) -> Value {
        let participant = player.filter(|id| self.participants.iter().any(|p| p == id));
        let phase = match self.phase {
            Phase::Lobby => "lobby",
            Phase::Round => "round",
            Phase::Themes => "themes",
            Phase::Building => "building",
            Phase::Waiting => "waiting",
            Phase::Field => "field",
            Phase::Cat => "cat",
            Phase::Auction => "auction",
            Phase::Teaser | Phase::Preparing => "preparing",
            Phase::Reading => "reading",
            Phase::Buzz => "buzz",
            Phase::Answer => "answer",
            Phase::Review => "review",
            Phase::RoundComplete => "roundComplete",
            Phase::RoundSummary => "roundSummary",
            Phase::Final => "final",
            Phase::Finished => "finished",
        };
        let visible = matches!(
            self.phase,
            Phase::Reading | Phase::Buzz | Phase::Answer | Phase::Review
        );
        let rows = (matches!(
            self.phase,
            Phase::Themes | Phase::Building | Phase::Waiting | Phase::Field
        ))
        .then(|| {
            self.board.rounds[self.round].iter().map(|row| json!({
                "name": row.name,
                "cells": row.cells.iter().enumerate().map(|(index,cell)|
                    json!({"used":cell.used,"points":self.value(index),"difficulty":cell.question.difficulty})).collect::<Vec<_>>()
            })).collect::<Vec<_>>()
        });
        let question = visible.then(|| {
            json!({
                "prompt": self.current().question.prompt,
                "promptExplanation": self.current().question.prompt_explanation,
                "textStyles": self.current().question.text_styles.visible(true, host || self.public_answer, self.public_answer),
                "options": self.current().question.quiz.as_ref().map(|quiz| &quiz.options),
                "topic":self.board.rounds[self.round][self.selection.0].name,
                "answer": (host || self.public_answer).then(|| &self.current().question.answer),
                "explanation": self.public_answer.then(|| &self.current().question.explanation),
                "points": self.question_price(),
                "specialKind": match self.current().event {
                    Some(Event::Cat) if self.exclusive.is_some() => Some("cat"),
                    Some(Event::Auction) => Some("auction"),
                    Some(Event::Double) => Some("double"),
                    Some(Event::RiskFree) if self.risk_free() => Some("risk"),
                    _ => None,
                },
                "doublePoints": matches!(self.current().event, Some(Event::Double)),
            "promptPhoto": self.current().question.prompt_photo.as_deref(),
            "promptMime": self.current().question.prompt_mime,
            "cutoffMs": self.current().question.clip(false).end_ms,
            "promptStartMs": self.current().question.clip(false).start_ms,
            "answerClip": (host || self.public_answer).then(|| self.current().question.clip(true)),
            "answerMime": (host || self.public_answer).then(|| self.current().question.answer_mime.as_deref()).flatten(),
            "answerPhoto": (host || self.public_answer).then(|| self.current().question.answer_photo.as_deref()).flatten(),
            })
        });
        // Public metadata for the selected cell. The prompt stays private until reading.
        let display_selection = (!host && player.is_none() && matches!(self.phase,
            Phase::Cat | Phase::Auction | Phase::Teaser | Phase::Preparing | Phase::Reading | Phase::Buzz | Phase::Answer | Phase::Review
        )).then(|| json!({
            "topic": self.board.rounds[self.round][self.selection.0].name,
            "points": self.question_price(),
            "sender": self.cat_sender,
            "recipient": if matches!(self.current().event, Some(Event::Cat)) { self.exclusive.as_deref() } else { None },
        }));
        let race = self.race.as_ref();
        let event = matches!(self.phase, Phase::Cat | Phase::Auction).then(|| json!({
            "topic": self.board.rounds[self.round][self.selection.0].name,
            "points": self.value(self.selection.1), "top": self.top_bid, "bids":self.bids,
            "canBid": self.phase == Phase::Auction && participant.and_then(|id| self.bid_range(id, now)).is_some(),
            "bidLimit": participant.map(|id| self.auction_limit(id)),
            "nominee": (self.phase == Phase::Cat).then_some(self.cat_nominee.as_deref()).flatten(),
            "canAssign": self.phase == Phase::Cat && (host || (participant.is_some() && participant == self.chooser.as_deref() && self.cat_nominee.is_none()))
        }));
        let signal_missing = (host)
            .then(|| {
                race.filter(|race| race.closed).map(|race| {
                    race.eligible
                        .iter()
                        .filter(|id| !race.entries.iter().any(|(author, _)| author == *id))
                        .collect::<Vec<_>>()
                })
            })
            .flatten();
        let signal_order = if host || player.is_none() {
            race.map(|race| &race.entries)
        } else {
            None
        };
        let mut view = json!({
            "phase":phase,"phaseId":self.phase_id,"remainingMs":self.deadline.map(|end| end.saturating_duration_since(self.paused_at.unwrap_or(now)).as_millis()),
            "riskFree":(matches!(self.phase,Phase::Preparing | Phase::Answer | Phase::Review) && self.risk_free()).then(|| json!({"recipient":self.exclusive,"topic":self.board.rounds[self.round][self.selection.0].name,"nominal":self.value(self.selection.1)})),
            "settings":self.settings,"buzzLeftMs":self.buzz_left_ms,"displaySelection":display_selection,"event":event,"paused":self.paused_at.is_some(),"startReview":self.start_review,
            "participants":self.participants, "catRecipient":host.then(|| self.cat_recipient()).flatten(),
            "readingRecipient":host.then(|| self.reading_recipient()).flatten(),
            "scoreLimit": SCORE_LIMIT,
            "journalCount":host.then_some(self.journal_count), "publicAnswer":self.public_answer,
            "autoReveal":self.auto_reveal,
            "finalRound":(self.phase == Phase::Final).then(|| self.final_round.as_ref().unwrap().player_view(host,player,&self.scores)),
            "finalAvailable":(host && self.phase == Phase::RoundSummary && self.round + 1 == self.board.rounds.len())
                .then(|| self.settings.final_enabled && !self.participants.is_empty() && self.board.final_issue().is_none()
                    && (self.board.draw.config.source == FinalSource::Topics || self.board.draw.config.mode != FinalMode::Classic || self.board.fixed().is_some()
                        || !self.board.reserve_keys(&self.board.occupied_prompts(false), 1).is_empty())),
            "riskFreeOpened":(self.phase == Phase::Finished && self.settings.risk_free > 0).then(|| self.opened_risk_questions()),
            "finalScores":(self.phase == Phase::Finished).then_some(&self.final_scores),
            "warmupTopics":(host && self.phase == Phase::Lobby).then(|| self.board.warmup_topics()),
            "round":self.round_number(),"warmup":self.board.warmup || (self.phase == Phase::Lobby && self.settings.warmup.enabled),"rounds":self.board.rounds.len()-usize::from(self.board.warmup),"rows":rows,"question":question,
            "roundTopics": self.board.rounds[self.round].len(),
            "roundQuestions": self.board.rounds[self.round].iter().map(|row| row.cells.len()).sum::<usize>(),
            "played":self.board.rounds[self.round].iter().flat_map(|row| &row.cells).filter(|cell| cell.used).count(),
            "verdict":self.verdict,"roundChanges":matches!(self.phase, Phase::RoundComplete | Phase::RoundSummary).then(||
                self.participants.iter().map(|id| (id, self.scores.get(id).copied().unwrap_or(0)-self.round_start_scores.get(id).copied().unwrap_or(0))).collect::<HashMap<_,_>>()),
            "chooser":self.chooser,"speaker":self.speaker,"scores":self.scores,
            "roundScoreProgress":(self.phase == Phase::RoundSummary).then_some(&self.score_progress),
            "canChoose":self.phase == Phase::Field && (host || participant.is_some_and(|id| Some(id) == self.chooser.as_deref())),
            "canBuzz":self.phase == Phase::Buzz && participant.is_some_and(|id| !self.attempted.contains(id)),
            "signalOrder":signal_order,"signalWindow":race.filter(|race| !race.closed && (host || participant.is_some_and(|id| race.eligible.iter().any(|p| p == id)))).map(|race| race.id),"signalMissing":signal_missing
        });
        // Only the host and shared display see the standings before the results.
        if let Some(id) = player.filter(|_| !host && self.phase != Phase::Finished) {
            for key in ["scores", "roundChanges", "roundScoreProgress"] {
                if let Some(scores) = view[key].as_object_mut() {
                    scores.retain(|owner, _| owner == id);
                }
            }
        }
        // Prices may change during bidding. Keep the original board position for the deck.
        if visible
            || matches!(
                self.phase,
                Phase::Teaser | Phase::Preparing | Phase::Cat | Phase::Auction
            )
        {
            view["boardPosition"] = json!({
                "row": self.selection.0, "column": self.selection.1,
                "count": self.board.rounds[self.round][self.selection.0].cells.len()
            });
        }
        // Reveal the result only during the shared, server-timed preparation phase.
        if matches!(self.phase, Phase::Preparing | Phase::Teaser) {
            let kind = match self.current().event {
                Some(Event::Double) => Some("double"),
                Some(Event::Cat) if self.phase == Phase::Teaser => Some("cat"),
                Some(Event::Auction) if self.phase == Phase::Teaser => Some("auction"),
                Some(Event::RiskFree) if self.risk_free() => Some("risk"),
                _ => None,
            };
            if let Some(kind) = kind {
                view["specialIntro"] = json!({
                    "kind": kind, "topic": self.board.rounds[self.round][self.selection.0].name,
                    "points": self.question_price(), "recipient": self.exclusive,
                });
            }
        }
        if host || player.is_none() {
            view["mediaExpanded"] = json!(self.expanded);
        }
        if host && self.can_replace() {
            // Presence, playback and timer updates do not change the alternatives.
            let (available, fresh) = self.replacement_counts.get_or_init(|| {
                let choices = self.replacements();
                let fresh = choices
                    .iter()
                    .filter(|q| !self.board.draw.history.contains_key(&q.id))
                    .count();
                (choices.len(), fresh)
            });
            view["replacement"] = json!({
                "plays":self.board.draw.history.get(&self.current().question.id).map_or(0,|h|h.0),
                "available":available,"fresh":fresh
            });
        }
        if host && self.phase == Phase::Lobby {
            view["finalMode"] = json!(self.board.draw.config.mode);
            view["finalIssue"] = json!(self.board.final_issue());
            view["fixedFinal"] = json!(self.board.fixed().map(|(name, _)| name));
            view["finalSource"] = json!(self.board.draw.config.source);
            view["eventCapacity"] = json!(self.board.event_capacity());
        }
        if (visible || self.phase == Phase::Preparing)
            && matches!(self.current().event, Some(Event::Double))
        {
            view["doublePoints"] = json!(true);
        }
        if !host && player.is_none() {
            view["mediaPlayback"] = json!({
                "prompt":self.media_playback[0].as_ref().map(|media| media.view(now)),
                "answer":self.media_playback[1].as_ref().map(|media| media.view(now))
            });
        }
        if matches!(
            self.phase,
            Phase::Preparing | Phase::Reading | Phase::Answer | Phase::Review
        ) && matches!(self.current().event, Some(Event::Auction))
        {
            view["auctionResult"] = json!({
                "winner":self.top_bid.as_ref().map(|(id, _)| id),
                "points":self.question_price()
            });
        }
        view
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        let mut changed = false;
        if let Some(race) = &mut self.race
            && !race.closed
            && now.saturating_duration_since(race.start) >= Duration::from_millis(500)
        {
            race.closed = true;
            changed = true;
        }
        if self.paused_at.is_some() || self.deadline.is_none_or(|end| end > now) {
            return changed;
        }
        if self.phase == Phase::Final {
            let round = self.final_round.as_mut().unwrap();
            while self.deadline.is_some_and(|end| end <= now) && round.timed_ms().is_some() {
                round.expire();
                self.expanded = false;
                self.deadline = round
                    .timed_ms()
                    .map(|ms| self.deadline.unwrap() + Duration::from_millis(ms));
                if round.id() != self.phase_id {
                    self.phase_id = round.id();
                    self.media_playback = [None, None];
                }
                changed = true;
            }
            return changed;
        }
        self.advance(now) || changed
    }

    fn begin_answer(&mut self, now: Instant) {
        let duration = (!self.settings.unlimited_answer).then(|| self.settings.answer * 1000);
        self.set_phase(Phase::Answer, duration, now);
    }

    fn review_without_answer(&mut self, reason: AutoReveal, now: Instant) {
        if self.risk_free() {
            self.record_risk_pass();
        }
        self.race = None;
        // A previous wrong attempt may have reopened buzzing on the same card.
        self.verdict = None;
        let delay = (!self.public_answer).then_some(AUTO_REVEAL_MS);
        self.set_phase(Phase::Review, delay, now);
        self.auto_reveal = delay.map(|_| reason);
    }

    fn publish_answer(&mut self) {
        self.expanded = false;
        self.public_answer = true;
        self.auto_reveal = None;
        self.deadline = None;
    }

    fn advance(&mut self, now: Instant) -> bool {
        match self.phase {
            Phase::Round => self.set_phase(Phase::Themes, None, now),
            Phase::Teaser => match self.current().event {
                Some(Event::Cat) => self.set_phase(Phase::Cat, None, now),
                Some(Event::Auction) => {
                    self.set_phase(Phase::Auction, Some(self.settings.buzz * 1000), now);
                }
                _ => self.begin_reading(now),
            },
            Phase::Preparing if self.risk_free() => {
                self.speaker = self.exclusive.clone();
                self.begin_answer(now);
            }
            Phase::Preparing => self.begin_reading(now),
            Phase::Themes => self.set_phase(Phase::Building, Some(2800), now),
            Phase::Building => self.set_phase(Phase::Field, None, now),
            Phase::Waiting => self.set_phase(Phase::Field, None, now),
            Phase::Auction => {
                self.exclusive = self.top_bid.as_ref().map(|(id, _)| id.clone());
                self.begin_reading(now);
            }
            Phase::Reading if self.exclusive.is_some() => {
                self.speaker = self.exclusive.clone();
                self.begin_answer(now);
            }
            Phase::Reading => self.set_phase(Phase::Buzz, Some(self.settings.buzz * 1000), now),
            Phase::Buzz => self.review_without_answer(AutoReveal::Timeout, now),
            Phase::Answer if self.risk_free() => {
                self.review_without_answer(AutoReveal::Timeout, now);
            }
            // The speaker may already have answered aloud. Only the host can judge it.
            Phase::Answer => self.deadline = None,
            Phase::Review if self.auto_reveal.is_some() => self.publish_answer(),
            Phase::Review if self.public_answer => {
                self.race = None;
                if self.board.rounds[self.round]
                    .iter()
                    .all(|row| row.cells.iter().all(|cell| cell.used))
                {
                    self.set_phase(Phase::RoundComplete, None, now);
                } else {
                    self.set_phase(Phase::Field, None, now);
                }
            }
            Phase::RoundComplete => self.set_phase(Phase::RoundSummary, None, now),
            Phase::RoundSummary => {
                if self.round + 1 == self.board.rounds.len() {
                    let final_round = if self.settings.final_enabled
                        && !self.participants.is_empty()
                        && self.board.final_issue().is_none()
                    {
                        let config = self.board.draw.config.clone();
                        let mut extra = Vec::new();
                        if matches!(config.mode, FinalMode::Duel | FinalMode::Blitz) {
                            extra = self
                                .board
                                .extra_cards()
                                .into_iter()
                                .take(self.board.required_extra())
                                .map(|(n, q)| (n.to_owned(), vec![q.clone()]))
                                .collect();
                        }
                        let bank = if config.mode == FinalMode::Blitz
                            && config.source != FinalSource::Topics
                        {
                            if let Some((name, q)) = self.board.fixed() {
                                extra.push((name.to_owned(), vec![q.clone()]));
                            }
                            vec![extra.remove(0)]
                        } else {
                            self.board
                                .final_bank()
                                .into_iter()
                                .map(|(name, cards)| {
                                    (name.to_owned(), cards.into_iter().cloned().collect())
                                })
                                .collect()
                        };
                        let played = self
                            .topic_names()
                            .into_iter()
                            .map(|name| name.trim().to_lowercase())
                            .collect();
                        FinalRound::new(bank, &played, self.participants.clone(), &self.scores).map(
                            |mut r| {
                                r.configure(config, extra);
                                r
                            },
                        )
                    } else {
                        None
                    };
                    self.board.reserve.clear();
                    if let Some(final_round) = final_round {
                        self.set_phase(Phase::Final, Some(FINAL_WAIT_MS), now);
                        self.phase_id = final_round.id();
                        self.final_round = Some(final_round);
                    } else {
                        self.set_phase(Phase::Finished, None, now);
                    }
                } else {
                    self.round += 1;
                    self.round_start_scores = self.scores.clone();
                    self.set_phase(Phase::Round, None, now);
                }
            }
            _ => return false,
        }
        true
    }

    pub fn apply(
        &mut self,
        command: Command,
        host: bool,
        player: Option<&str>,
        players: &[String],
        online: &[String],
        now: Instant,
    ) -> Result<bool, &'static str> {
        if matches!(command.action, Action::Pause {})
            && host
            && self.phase_id == command.phase_id
            && !matches!(self.phase, Phase::Lobby | Phase::Finished)
        {
            if self.paused_at.is_some()
                && self
                    .reading_recipient()
                    .is_some_and(|recipient| !online.iter().any(|id| id == recipient))
            {
                return Err("RECIPIENT_OFFLINE");
            }
            if let Some(paused) = self.paused_at.take() {
                if self.phase == Phase::Buzz {
                    // A phone can deliver a buffered press after the host resumes.
                    self.phase_id = Uuid::new_v4();
                }
                self.deadline = self
                    .deadline
                    .map(|end| end + now.saturating_duration_since(paused));
            } else {
                self.pause(now);
            }
            return Ok(true);
        }
        if host
            && self.phase_id == command.phase_id
            && !matches!(self.phase, Phase::Lobby | Phase::Finished)
        {
            match &command.action {
                Action::Adjust {
                    player,
                    delta,
                    reason,
                } => {
                    let reason = reason.trim();
                    if !self.participants.contains(player)
                        || *delta == 0
                        || !(-100000..=100000).contains(delta)
                        || reason.is_empty()
                        || reason.chars().count() > 120
                    {
                        return Err("INVALID_ADJUSTMENT");
                    }
                    if bounded_score_delta(self.scores.get(player).copied().unwrap_or(0), *delta)
                        != *delta
                    {
                        return Err("SCORE_LIMIT");
                    }
                    self.change_score(player, *delta);
                    self.record_journal(
                        json!({"player":player,"delta":delta,"reason":reason,"round":self.round_number()}),
                    );
                    return Ok(true);
                }
                Action::Assign { player: target }
                    if self.paused_at.is_some()
                        && self
                            .cat_recipient()
                            .is_some_and(|id| !online.iter().any(|p| p == id)) =>
                {
                    if !self.participants.contains(target)
                        || !online.contains(target)
                        || Some(target) == self.chooser.as_ref()
                    {
                        return Err("INVALID_RECIPIENT");
                    }
                    self.exclusive = Some(target.clone());
                    self.begin_reading(now);
                    return Ok(true);
                }
                Action::TransferScore {
                    from,
                    to,
                    amount,
                    reason,
                } => {
                    let reason = reason.trim();
                    if from == to
                        || !self.participants.contains(from)
                        || !self.participants.contains(to)
                        || !(1..=100000).contains(amount)
                        || reason.is_empty()
                        || reason.chars().count() > 120
                    {
                        return Err("INVALID_ADJUSTMENT");
                    }
                    if bounded_score_delta(self.scores.get(from).copied().unwrap_or(0), -*amount)
                        != -*amount
                        || bounded_score_delta(self.scores.get(to).copied().unwrap_or(0), *amount)
                            != *amount
                    {
                        return Err("SCORE_LIMIT");
                    }
                    self.change_score(from, -*amount);
                    self.change_score(to, *amount);
                    self.record_journal(
                        json!({"player":from,"delta":-amount,"reason":reason,"round":self.round_number()}),
                    );
                    self.record_journal(
                        json!({"player":to,"delta":amount,"reason":reason,"round":self.round_number()}),
                    );
                    return Ok(true);
                }
                Action::Transfer { player } if self.phase == Phase::Field => {
                    if !self.participants.contains(player) || !online.contains(player) {
                        return Err("INVALID_RECIPIENT");
                    }
                    let from = self.chooser.replace(player.clone());
                    self.record_journal(json!({"player":player,"from":from,"delta":0,"reason":"Передача хода","round":self.round_number()}));
                    return Ok(true);
                }
                Action::Finish {} => {
                    if self.settings.risk_free > 0 {
                        self.record_journal(json!({"player":null,"delta":0,"reason":format!("Вопросы без риска · открыто {} из {}",self.opened_risk_questions(),self.settings.risk_free),"round":self.round_number()}));
                    }
                    self.paused_at = None;
                    self.race = None;
                    self.set_phase(Phase::Finished, None, now);
                    return Ok(true);
                }
                _ => (),
            }
        }
        let can_judge_or_skip =
            host && matches!(command.action, Action::Judge { .. } | Action::Skip {});
        if self.paused_at.is_some() && !can_judge_or_skip {
            return Err("PAUSED");
        }
        if !host
            && self.phase != Phase::Lobby
            && player.is_none_or(|id| !self.participants.iter().any(|p| p == id))
        {
            return Err("NOT_PARTICIPATING");
        }
        let signal = matches!(command.action, Action::Buzz {} | Action::LockAck {});
        if signal && player.is_none() {
            return Err("FORBIDDEN");
        }
        if signal
            && let Some(race) = self
                .race
                .as_mut()
                .filter(|race| race.id == command.phase_id)
        {
            let id = player.unwrap();
            if !race.eligible.iter().any(|p| p == id) {
                return Err("SIGNAL_CLOSED");
            }
            if matches!(command.action, Action::LockAck {}) {
                race.locked.insert(id.to_owned());
                if !race.closed
                    && race
                        .eligible
                        .iter()
                        .all(|player| race.locked.contains(player))
                {
                    race.closed = true;
                    return Ok(true);
                }
                return Ok(false);
            }
            if !race.closed
                && now.saturating_duration_since(race.start) < Duration::from_millis(500)
                && !race.locked.contains(id)
                && !self.attempted.contains(id)
                && !race.entries.iter().any(|(key, _)| key == id)
            {
                race.entries.push((
                    id.to_owned(),
                    now.saturating_duration_since(race.start).as_millis(),
                ));
                return Ok(true);
            }
            return Err("SIGNAL_CLOSED");
        }
        if self.phase_id != command.phase_id {
            return Err("STALE_PHASE");
        }
        match command.action {
            Action::Replace {} if host => {
                let next = self
                    .replacements()
                    .into_iter()
                    .min_by_key(|q| self.board.draw.rank(q))
                    .cloned()
                    .ok_or("COMMAND_UNAVAILABLE")?;
                let old = self.current().question.id;
                self.board.draw.discarded.insert(old);
                self.replacement_counts.take();
                self.opened.push(next.id);
                self.board.rounds[self.round][self.selection.0].cells[self.selection.1].question =
                    next;
                if self.phase == Phase::Preparing {
                    self.prepare_question(now)
                } else if self.risk_free() {
                    self.begin_answer(now)
                } else {
                    self.begin_reading(now)
                }
            }
            Action::Expand { answer, expanded } if host => {
                let visual = if self.phase == Phase::Final {
                    self.final_round.as_ref().unwrap().visual(answer)
                } else if matches!(
                    self.phase,
                    Phase::Reading | Phase::Review | Phase::Answer | Phase::Buzz
                ) && answer == self.public_answer
                {
                    let q = &self.current().question;
                    let (asset, mime) = if answer {
                        (&q.answer_photo, &q.answer_mime)
                    } else {
                        (&q.prompt_photo, &q.prompt_mime)
                    };
                    asset.is_some() && !mime.as_deref().is_some_and(|m| m.starts_with("audio/"))
                } else {
                    false
                };
                if !visual {
                    return Err("COMMAND_UNAVAILABLE");
                }
                self.expanded = expanded;
            }
            Action::MediaPlayback {
                asset,
                answer,
                playing,
                full,
                position_ms,
            } if host => {
                let expected = if self.phase == Phase::Final {
                    self.final_round
                        .as_ref()
                        .and_then(|round| round.playable_asset(answer))
                } else if matches!(
                    self.phase,
                    Phase::Reading | Phase::Review | Phase::Answer | Phase::Buzz
                ) {
                    let question = &self.current().question;
                    let (id, mime) = if answer && self.public_answer {
                        (&question.answer_photo, &question.answer_mime)
                    } else if !answer && !self.public_answer {
                        (&question.prompt_photo, &question.prompt_mime)
                    } else {
                        return Err("COMMAND_UNAVAILABLE");
                    };
                    mime.as_deref()
                        .filter(|mime| !crate::assets::is_picture(mime))
                        .and(id.as_deref())
                } else {
                    None
                };
                if expected != Some(&asset) || position_ms > 86_400_000 {
                    return Err("COMMAND_UNAVAILABLE");
                }
                self.media_playback[usize::from(answer)] = Some(Playback {
                    full: full && !answer && self.phase != Phase::Final,
                    position_ms,
                    started: playing.then_some(now),
                });
            }
            Action::Exclude { index } if self.phase == Phase::Final => {
                self.final_round.as_mut().unwrap().exclude(player, index)?;
            }
            Action::FinalBet { amount } if self.phase == Phase::Final => {
                self.final_round.as_mut().unwrap().bet(
                    player,
                    amount,
                    &self.scores,
                    SCORE_LIMIT,
                )?;
            }
            Action::FinalSplit { parts } if self.phase == Phase::Final => {
                self.final_round.as_mut().unwrap().split(
                    player,
                    parts,
                    &self.scores,
                    SCORE_LIMIT,
                )?;
            }
            Action::FinalSignal {} if self.phase == Phase::Final => {
                self.final_round.as_mut().unwrap().signal(player)?;
            }
            Action::FinalAnswer { answer } if self.phase == Phase::Final => {
                self.final_round.as_mut().unwrap().answer(player, answer)?;
            }
            Action::FinalSkipPending { players } if host && self.phase == Phase::Final => {
                let expired = self.deadline.is_some_and(|end| end <= now);
                self.final_round
                    .as_mut()
                    .unwrap()
                    .skip_pending(&players, online, expired)?;
            }
            Action::FinalNext {} if host && self.phase == Phase::Final => {
                if self.final_round.as_mut().unwrap().advance(&self.scores)? {
                    self.set_phase(Phase::Finished, None, now);
                }
            }
            Action::FinalJudge { correct } if host && self.phase == Phase::Final => {
                let scores = &self.scores;
                let (player, delta) =
                    self.final_round
                        .as_mut()
                        .unwrap()
                        .judge(correct, scores, |id, delta| {
                            bounded_score_delta(scores.get(id).copied().unwrap_or(0), delta)
                        })?;
                self.change_score(&player, delta);
                *self.final_scores.entry(player.clone()).or_default() += delta;
                self.record_journal(
                    json!({"player":player,"delta":delta,"reason":"Финальный вопрос"}),
                );
            }
            Action::Start {} if host && self.phase == Phase::Lobby => {
                if self.settings.risk_free > 0 && online.is_empty() {
                    return Err("RISK_PLAYER_REQUIRED");
                }
                if !self.board.valid_warmup(&self.settings.warmup) {
                    return Err("INVALID_SETTINGS");
                }
                if self.settings.final_enabled && self.board.final_issue().is_some() {
                    return Err("INVALID_FINAL_CONFIG");
                }
                self.board
                    .start_warmup(&self.settings.warmup, self.settings.final_enabled)?;
                self.participants = online.to_vec();
                self.chooser = self
                    .settings
                    .first
                    .clone()
                    .filter(|id| online.contains(id))
                    .or_else(|| online.iter().min_by_key(|_| Uuid::new_v4()).cloned());
                let mut positions = self
                    .board
                    .rounds
                    .iter_mut()
                    .skip(usize::from(self.board.warmup))
                    .flatten()
                    .flat_map(|row| &mut row.cells)
                    .filter(|cell| !matches!(cell.event, Some(Event::Double)))
                    .collect::<Vec<_>>();
                positions.sort_by_cached_key(|_| Uuid::new_v4());
                for (i, cell) in positions.into_iter().enumerate() {
                    cell.event = if i < self.settings.cats {
                        Some(Event::Cat)
                    } else if i < self.settings.cats + self.settings.auctions {
                        Some(Event::Auction)
                    } else if i < self.settings.cats
                        + self.settings.auctions
                        + self.settings.risk_free
                    {
                        Some(Event::RiskFree)
                    } else if i < self.settings.cats
                        + self.settings.auctions
                        + self.settings.risk_free
                        + self.settings.doubles
                    {
                        Some(Event::Double)
                    } else {
                        None
                    };
                }
                self.start_review = false;
                self.set_phase(Phase::Round, None, now);
            }
            Action::RoomReview { open } if host && self.phase == Phase::Lobby => {
                self.start_review = open;
            }
            Action::Settings(settings) if host && self.phase == Phase::Lobby => {
                if !(1..=15).contains(&settings.prepare)
                    || !self.board.valid_warmup(&settings.warmup)
                    || [settings.read, settings.buzz, settings.answer]
                        .into_iter()
                        .any(|seconds| !(1..=120).contains(&seconds))
                    || (!settings.penalty && settings.risk_free != 0)
                    || settings
                        .cats
                        .saturating_add(settings.auctions)
                        .saturating_add(settings.risk_free)
                        .saturating_add(settings.doubles)
                        > self.board.warmup_event_capacity(&settings.warmup)
                    || settings
                        .first
                        .as_ref()
                        .is_some_and(|id| !players.contains(id))
                {
                    return Err("INVALID_SETTINGS");
                }
                self.settings = settings;
            }
            Action::Assign { player: target }
                if self.phase == Phase::Cat
                    && (host
                        || (player.is_some()
                            && player == self.chooser.as_deref()
                            && self.cat_nominee.is_none())) =>
            {
                if !self.participants.contains(&target)
                    || !online.contains(&target)
                    || Some(&target) == self.chooser.as_ref()
                {
                    return Err("INVALID_RECIPIENT");
                }
                if host {
                    self.exclusive = Some(target);
                    self.begin_reading(now);
                } else {
                    self.cat_nominee = Some(target);
                }
            }
            Action::Bid { amount } if self.phase == Phase::Auction && player.is_some() => {
                let id = player.unwrap();
                if !self.participants.iter().any(|p| p == id) {
                    return Err("INVALID_BID");
                }
                if !self
                    .bid_range(id, now)
                    .is_some_and(|range| range.contains(&amount))
                {
                    return Err("INVALID_BID");
                }
                self.deadline = Some(now + Duration::from_secs(self.settings.buzz));
                self.top_bid = Some((id.to_owned(), amount));
                if self.bids.len() == 64 {
                    self.bids.remove(0);
                }
                self.bids.push((id.to_owned(), amount));
            }
            Action::Advance {} if host && self.phase == Phase::Review && self.public_answer => {
                self.advance(now);
            }
            Action::Advance {}
                if host
                    && matches!(
                        self.phase,
                        Phase::Round
                            | Phase::Themes
                            | Phase::Building
                            | Phase::Waiting
                            | Phase::Auction
                            | Phase::Reading
                            | Phase::RoundComplete
                            | Phase::RoundSummary
                    ) =>
            {
                self.advance(now);
            }
            Action::Advance {}
                if host
                    && self.phase == Phase::Cat
                    && !online.iter().any(|id| {
                        self.participants.contains(id) && Some(id) != self.chooser.as_ref()
                    }) =>
            {
                self.begin_reading(now);
            }
            Action::Choose { row, column }
                if self.phase == Phase::Field
                    && (host || player.is_some_and(|id| Some(id) == self.chooser.as_deref())) =>
            {
                let cell = self.board.rounds[self.round]
                    .get_mut(row)
                    .and_then(|row| row.cells.get_mut(column))
                    .filter(|cell| !cell.used)
                    .ok_or("INVALID_CELL")?;
                cell.used = true;
                self.replacement_counts.take();
                self.opened.push(cell.question.id);
                let event = cell.event;
                self.selection = (row, column);
                self.cat_sender = self
                    .chooser
                    .clone()
                    .filter(|_| matches!(event, Some(Event::Cat)));
                self.buzz_left_ms = None;
                self.speaker = None;
                self.exclusive = None;
                self.cat_nominee = None;
                self.top_bid = None;
                self.bids.clear();
                self.verdict = None;
                self.public_answer = false;
                self.attempted.clear();
                match event {
                    Some(Event::RiskFree) => {
                        self.exclusive = self.chooser.clone();
                        self.prepare_question(now);
                    }
                    Some(Event::Cat)
                        if online
                            .iter()
                            .filter(|id| self.participants.contains(id))
                            .nth(1)
                            .is_some() =>
                    {
                        self.set_phase(Phase::Teaser, Some(self.settings.prepare * 1000), now)
                    }
                    Some(Event::Auction) => {
                        self.set_phase(Phase::Teaser, Some(self.settings.prepare * 1000), now)
                    }
                    _ => self.prepare_question(now),
                }
            }
            Action::Buzz {} if self.phase == Phase::Buzz => {
                let id = player.unwrap();
                if self.attempted.contains(id) {
                    return Err("ALREADY_ANSWERED");
                }
                let eligible = online
                    .iter()
                    .filter(|player| {
                        self.participants.contains(player) && !self.attempted.contains(*player)
                    })
                    .cloned()
                    .collect::<Vec<_>>();
                let left = self.deadline.map_or(0, |end| {
                    end.saturating_duration_since(now).as_millis() as u64
                });
                if left == 0 {
                    return Err("COMMAND_UNAVAILABLE");
                }
                self.buzz_left_ms = Some(left);
                let closed = eligible.len() <= 1;
                self.race = Some(Race {
                    id: self.phase_id,
                    start: now,
                    entries: vec![(id.to_owned(), 0)],
                    locked: HashSet::from([id.to_owned()]),
                    eligible,
                    closed,
                });
                self.speaker = Some(id.to_owned());
                self.verdict = None;
                self.begin_answer(now);
            }
            Action::Publish {}
                if host
                    && (self.phase == Phase::Review
                        || self.phase == Phase::Answer
                            && !self.settings.unlimited_answer
                            && self.deadline.is_none_or(|end| end <= now)) =>
            {
                self.publish_answer();
            }
            Action::Skip {}
                if host
                    && (matches!(
                        self.phase,
                        Phase::Reading | Phase::Buzz | Phase::Answer | Phase::Auction | Phase::Cat
                    ) || self.paused_at.is_some()
                        && self.phase == Phase::Preparing
                        && self.risk_free()) =>
            {
                self.review_without_answer(AutoReveal::Skip, now);
            }
            Action::Judge { correct } if host && self.phase == Phase::Answer => {
                let speaker = self.speaker.clone().unwrap();
                let points = self.question_price();
                let delta = if correct {
                    points
                } else if self.settings.penalty && !self.risk_free() {
                    -points
                } else {
                    0
                };
                let delta = self.change_score(&speaker, delta);
                let reason = if matches!(self.current().event, Some(Event::Double)) {
                    if correct {
                        "Вопрос ×2 · верно"
                    } else {
                        "Вопрос ×2 · ошибка"
                    }
                } else {
                    match (self.risk_free(), correct) {
                        (true, true) => "Вопрос без риска · верно",
                        (true, false) => "Вопрос без риска · ошибка",
                        (false, true) => "Верный ответ",
                        (false, false) => "Неверный ответ",
                    }
                };
                self.record_journal(json!({"player":speaker,"delta":delta,"reason":reason,"round":self.round_number()}));
                self.verdict = Some(json!({"player":speaker,"correct":correct,"delta":delta}));
                self.attempted.insert(speaker.clone());
                if correct {
                    self.chooser = Some(speaker);
                }
                if correct
                    || self.current().question.single_answer
                    || self.board.rounds[self.round][self.selection.0].single_answer
                    || self.public_answer
                    || self.exclusive.is_some()
                    || self.attempted.len() == self.participants.len()
                    || self.buzz_left_ms == Some(0)
                {
                    self.set_phase(Phase::Review, None, now);
                } else {
                    self.race = None;
                    self.speaker = None;
                    let remaining = self
                        .buzz_left_ms
                        .take()
                        .unwrap_or(self.settings.buzz * 1000);
                    self.set_phase(Phase::Buzz, Some(remaining), now);
                }
            }
            _ => return Err("COMMAND_UNAVAILABLE"),
        }
        if self.phase == Phase::Final {
            let final_round = self.final_round.as_ref().unwrap();
            if self.phase_id != final_round.id() {
                if let Some(id) = final_round.opened() {
                    self.opened.push(id);
                }
                self.phase_id = final_round.id();
                self.expanded = false;
                self.media_playback = [None, None];
                self.deadline = final_round.awaiting_players().then(|| {
                    now + Duration::from_millis(final_round.timed_ms().unwrap_or(FINAL_WAIT_MS))
                });
            }
        }
        Ok(true)
    }

    pub fn allows_photo(&self, id: &str, host: bool) -> bool {
        if self.phase == Phase::Final {
            return self
                .final_round
                .as_ref()
                .is_some_and(|round| round.allows_photo(id, host));
        }
        if !matches!(
            self.phase,
            Phase::Reading | Phase::Buzz | Phase::Answer | Phase::Review
        ) {
            return false;
        }
        let question = &self.current().question;
        question.prompt_photo.as_deref() == Some(id)
            || (host || self.public_answer) && question.answer_photo.as_deref() == Some(id)
    }

    pub fn pause_if_recipient_offline(&mut self, now: Instant, is_online: impl Fn(&str) -> bool) {
        if self.phase == Phase::Cat && self.cat_nominee.as_deref().is_some_and(|id| !is_online(id))
        {
            self.cat_nominee = None;
        }
        if (matches!(self.phase, Phase::Reading | Phase::Preparing)
            || self.phase == Phase::Answer && self.risk_free())
            && self.exclusive.as_deref().is_some_and(|id| !is_online(id))
        {
            if self.phase == Phase::Preparing && !self.risk_free() {
                self.begin_reading(now);
            }
            self.pause(now);
        }
    }

    fn cat_recipient(&self) -> Option<&str> {
        (self.phase == Phase::Reading && matches!(self.current().event, Some(Event::Cat)))
            .then_some(self.exclusive.as_deref())
            .flatten()
    }

    fn reading_recipient(&self) -> Option<&str> {
        if self.phase == Phase::Reading
            || matches!(self.phase, Phase::Preparing | Phase::Answer) && self.risk_free()
        {
            self.exclusive.as_deref()
        } else {
            None
        }
    }

    pub fn pause(&mut self, now: Instant) -> bool {
        if self.paused_at.is_some() || matches!(self.phase, Phase::Lobby | Phase::Finished) {
            return false;
        }
        for media in self.media_playback.iter_mut().flatten() {
            media.position_ms = media.position(now);
            media.started = None;
        }
        self.paused_at = Some(now);
        true
    }

    fn record_journal(&mut self, entry: Value) {
        self.journal_count += 1;
        self.journal_updates.push(entry);
    }

    pub fn take_journal_updates(&mut self) -> Vec<Value> {
        std::mem::take(&mut self.journal_updates)
    }

    pub fn journal_info(&self) -> (Uuid, u64) {
        (self.id, self.journal_count)
    }

    pub fn topic_names(&self) -> Vec<&str> {
        self.board
            .rounds
            .iter()
            .skip(usize::from(self.board.warmup))
            .flatten()
            .map(|row| row.name.as_str())
            .collect()
    }

    pub fn finished(&self) -> bool {
        self.phase == Phase::Finished
    }

    pub fn checkpoint_time(&self, now: Instant) -> Option<Duration> {
        self.deadline
            .map(|end| end.saturating_duration_since(self.paused_at.unwrap_or(now)))
    }

    pub fn running_timer(&self) -> bool {
        self.paused_at.is_none() && self.deadline.is_some()
    }

    pub fn phase_id(&self) -> Uuid {
        self.phase_id
    }

    pub fn restore_checkpoint(
        &mut self,
        pack: &Draft,
        remaining: Option<Duration>,
        now: Instant,
    ) -> Result<(), &'static str> {
        let mut pack = pack.clone();
        Board::prepare_questions(&mut pack);
        let catalog = pack
            .topics
            .iter()
            .chain(&pack.warmup.topics)
            .chain(&pack.final_topic)
            .flat_map(|topic| &topic.questions)
            .map(|question| (question.id, question))
            .collect::<HashMap<_, _>>();
        if self.phase == Phase::Lobby {
            if self.board.warmup {
                self.board.rounds.remove(0);
                self.board.warmup = false;
            }
            self.board.load_warmup_candidates(&pack);
            if !self.board.valid_warmup(&self.settings.warmup) {
                self.settings.warmup = WarmupSettings::default();
            }
        } else {
            self.board.draw.topics = pack
                .active_topics()
                .chain(&pack.warmup.topics)
                .cloned()
                .collect();
        }
        if self.board.rounds.get(self.round).is_none() {
            return Err("live game references a missing round");
        }
        for cell in self
            .board
            .rounds
            .iter_mut()
            .flatten()
            .flat_map(|row| &mut row.cells)
        {
            crate::live_store::restore_question(&mut cell.question, &catalog)?;
        }
        for question in self.board.reserve.iter_mut().flat_map(|(_, cards)| cards) {
            crate::live_store::restore_question(question, &catalog)?;
        }
        if let Some(final_round) = &mut self.final_round {
            final_round.restore_questions(&catalog)?;
        }
        if let Some(race) = &mut self.race {
            race.closed = true;
        }
        if self.phase == Phase::Waiting {
            self.set_phase(Phase::Field, None, now);
        }
        self.deadline = match self.phase {
            Phase::Round | Phase::Themes => None,
            _ => remaining.and_then(|remaining| now.checked_add(remaining)),
        };
        self.pause(now);
        Ok(())
    }

    pub fn accepting_players(&self) -> bool {
        self.phase == Phase::Lobby
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn question() -> Question {
        Question {
            single_answer: false,
            special_final: false,
            final_hints: None,
            quiz: None,
            id: Uuid::new_v4(),
            difficulty: Difficulty::Hard,
            slot: None,
            prompt: "Вопрос".into(),
            answer: "Ответ".into(),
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
        }
    }

    #[test]
    fn final_setting_skips_final_or_chooses_a_fresh_question_in_a_played_topic() {
        let mut old_settings = serde_json::to_value(Settings::default()).unwrap();
        old_settings.as_object_mut().unwrap().remove("finalEnabled");
        let settings: Settings = serde_json::from_value(old_settings).unwrap();
        assert!(settings.final_enabled);

        let now = Instant::now();
        for (enabled, has_fresh_question) in [(false, true), (true, false), (true, true)] {
            let played = question();
            let repeated = Question {
                prompt: "  вОПРОС  ".into(),
                ..question()
            };
            let last_card = Question {
                prompt: if has_fresh_question {
                    "Новый вопрос".into()
                } else {
                    played.prompt.clone()
                },
                ..question()
            };
            let mut game = Game::new(Board {
                draw: Default::default(),
                warmup: true,
                warmup_candidates: vec![],
                rounds: vec![
                    vec![Row {
                        single_answer: false,
                        name: "Разминка".into(),
                        cells: vec![Cell {
                            question: played,
                            used: true,
                            event: None,
                        }],
                    }],
                    vec![Row {
                        single_answer: false,
                        name: "Сыгранная тема".into(),
                        cells: vec![Cell {
                            question: Question {
                                prompt: "Ещё один".into(),
                                ..question()
                            },
                            used: true,
                            event: None,
                        }],
                    }],
                ],
                reserve: vec![("Сыгранная тема".into(), vec![repeated, last_card])],
            });
            game.round = 1;
            game.participants = vec!["player".into()];
            game.settings.final_enabled = enabled;
            game.set_phase(Phase::RoundSummary, None, now);
            let final_expected = enabled && has_fresh_question;
            assert_eq!(game.view(true, None, now)["finalAvailable"], final_expected);
            assert!(game.advance(now));
            if final_expected {
                let final_round = game.final_round.as_mut().unwrap();
                assert_eq!(final_round.view(true)["themes"], json!(["Сыгранная тема"]));
                final_round
                    .bet(Some("player"), 0, &game.scores, SCORE_LIMIT)
                    .unwrap();
                assert_eq!(final_round.view(true)["prompt"], "Новый вопрос");
            } else {
                assert!(game.finished());
            }
        }
    }

    #[test]
    fn quiz_requires_all_distinct_options_and_one_matching_solution() {
        let mut q = question();
        assert!(q.ready_for(0));
        assert!(!q.ready_for(2));
        q.quiz = Some(crate::pack::QuizAnswers {
            options: vec!["Ответ".into(), "Другой".into()],
            correct: Some(0),
        });
        assert!(q.ready_for(2));
        assert!(!q.ready_for(3));
        q.quiz.as_mut().unwrap().correct = None;
        assert!(!q.ready_for(2));
        let quiz = q.quiz.as_mut().unwrap();
        quiz.correct = Some(0);
        quiz.options[1] = " ответ ".into();
        assert!(!q.ready_for(2));
    }

    fn command(
        game: &mut Game,
        action: Action,
        player: Option<&str>,
        seats: &[String],
        online: &[String],
        now: Instant,
    ) -> Result<bool, &'static str> {
        game.apply(
            Command {
                id: Uuid::new_v4().to_string(),
                phase_id: game.phase_id,
                action,
            },
            player.is_none(),
            player,
            seats,
            online,
            now,
        )
    }

    fn topic(round_id: Option<Uuid>) -> crate::pack::Topic {
        crate::pack::Topic {
            quiz_count: 0,
            hidden: false,
            single_answer: false,
            favorite: false,
            exclude_from_rounds: false,
            double_points: false,
            id: Uuid::new_v4(),
            name: "Тема".into(),
            round_id,
            round_slot: None,
            pool_slot: None,
            questions: [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard]
                .into_iter()
                .flat_map(|difficulty| {
                    (0..4).map(move |_| Question {
                        difficulty,
                        ..question()
                    })
                })
                .collect(),
        }
    }

    #[test]
    fn excluded_pool_topics_only_supply_warmup_and_final() {
        let mut pack = pool_with_topics(6);
        pack.topics[0].exclude_from_rounds = true;
        let reserved = &pack.topics[0];
        assert!(pack.playable_topics().unwrap().contains(&reserved.id));
        for _ in 0..12 {
            let board = Board::from_pack(pack.clone());
            assert!(
                board
                    .rounds
                    .iter()
                    .flatten()
                    .all(|row| row.name != reserved.name)
            );
            assert!(board.reserve.iter().any(|(name, _)| name == &reserved.name));
            assert!(
                board
                    .warmup_candidates
                    .iter()
                    .any(|candidate| candidate.id == reserved.id)
            );
            assert!(
                board
                    .warmup_candidates
                    .iter()
                    .all(|candidate| !candidate.replacements.contains(&reserved.id))
            );
        }
        let capacity = pack.topics_per_round * pack.rounds.len();
        pack.topics.truncate(capacity);
        assert!(!pack.themes_ready());
        assert!(pack.game_copy().is_none());
    }

    #[test]
    fn favorites_are_guaranteed_in_rounds_skip_random_warmup_and_keep_final_reserve() {
        let mut pack = Draft::new("Пул".into());
        pack.topic_mode = TopicMode::SharedPool;
        for n in 0..20 {
            let mut item = topic(None);
            item.name = format!("Тема {n}");
            item.favorite = n < 13;
            item.hidden = n == 0;
            item.questions.push(question());
            pack.topics.push(item);
        }
        assert!(pack.ready());
        for _ in 0..12 {
            let board = Board::from_pack(pack.clone());
            let names: HashSet<_> = board.rounds.iter().flatten().map(|row| &row.name).collect();
            assert_eq!(names.len(), 12);
            assert!(!names.contains(&pack.topics[0].name));
            assert!(!board.warmup_candidates.is_empty());
            for item in &pack.topics[1..13] {
                assert!(names.contains(&item.name));
                assert!(
                    board
                        .warmup_candidates
                        .iter()
                        .all(|t| t.id != item.id || t.position.is_some())
                );
                assert!(
                    board
                        .reserve
                        .iter()
                        .any(|(name, cards)| name == &item.name && cards.len() >= FINAL_RESERVE)
                );
            }
        }
        pack.topics[0].hidden = false;
        assert!(!pack.ready());
        pack.topics_per_round = 6;
        assert!(pack.ready());
        let board = Board::from_pack(pack.clone());
        assert!(board.rounds.iter().all(|rows| rows.len() == 6));
        pack.topics_per_round = 2;
        assert!(!pack.ready());
        for t in pack.topics.iter_mut().skip(6) {
            t.favorite = false;
        }
        assert!(pack.ready());
        assert!(
            Board::from_pack(pack)
                .rounds
                .iter()
                .all(|rows| rows.len() == 2)
        );
    }

    #[test]
    fn draft_zip_uses_all_ready_pool_topics_only_in_game() {
        let mut pack = Draft::new("Пул".into());
        pack.topic_mode = TopicMode::SharedPool;
        pack.topics_per_round = 3;
        for i in 0..20 {
            let mut t = topic(None);
            t.name = format!("Тема {i}");
            t.hidden = i >= 18;
            t.questions.push(question());
            match i {
                10 => t.name.clear(),
                11 => t.quiz_count = 2,
                12 => t.questions.last_mut().unwrap().answer.clear(),
                13..=17 => t.questions.clear(),
                _ => {}
            }
            pack.topics.push(t);
        }
        assert!(!pack.ready());
        let folder = tempfile::tempdir().unwrap();
        let load = |play| {
            let file = crate::archive::encode(pack.clone(), folder.path(), &|| Ok(())).unwrap();
            crate::archive::decode_with_progress(file, folder.path(), play, &|| Ok(()), |_, _| {
                Ok(())
            })
            .unwrap()
        };
        let game = load(true);
        assert!(game.ready());
        assert_eq!(game.active_topics().count(), 10);
        assert_eq!(game.topics.len(), 10);
        let board = Board::from_pack(game);
        assert_eq!(board.rounds.len(), 3);
        assert!(board.rounds.iter().all(|round| round.len() == 3));
        assert_eq!(board.reserve.len(), 10);
        let editor = load(false);
        assert_eq!(editor.active_topics().count(), 18);
        assert_eq!(editor.topics.len(), 20);
        assert!(!editor.topics[12].hidden);
        assert!(editor.topics[18].hidden);
        for (mode, expected) in [
            (crate::archive::ExportMode::Draft, 20),
            (crate::archive::ExportMode::Game, 10),
        ] {
            let file = crate::archive::encode_mode(
                pack.clone(),
                folder.path(),
                mode,
                crate::media_compaction::Quality::Compact,
                &|| Ok(()),
                None,
                None,
            )
            .unwrap();
            let reopened = crate::archive::decode_with_progress(
                file,
                folder.path(),
                false,
                &|| Ok(()),
                |_, _| Ok(()),
            )
            .unwrap();
            assert_eq!(reopened.topics.len(), expected);
            assert_eq!(reopened.playable_topics().unwrap().len(), 10);
        }
    }

    #[test]
    fn draft_zip_requires_correct_quota_in_each_round() {
        let mut pack = Draft::new("Раунды".into());
        pack.topics_per_round = 3;
        for (r, n) in [4, 3, 3].into_iter().enumerate() {
            for i in 0..n {
                let mut t = topic(Some(pack.rounds[r]));
                t.name = format!("Тема {i}");
                if r == 2 && i > 0 {
                    t.questions.push(question());
                }
                pack.topics.push(t);
            }
        }
        // Nine topics are ready, but the last round lacks a hard reserve question.
        assert!(pack.playable_topics().is_none());
        let folder = tempfile::tempdir().unwrap();
        let file = crate::archive::encode(pack.clone(), folder.path(), &|| Ok(())).unwrap();
        assert!(
            crate::archive::decode_with_progress(file, folder.path(), true, &|| Ok(()), |_, _| Ok(
                ()
            ))
            .is_err()
        );
        pack.topics[7].questions.push(question());
        pack.topics[0].questions.clear();
        assert_eq!(pack.playable_topics().unwrap().len(), 9);
        pack.topics[1].hidden = true;
        assert!(pack.playable_topics().is_none());
    }

    #[test]
    fn playable_zip_skips_attachments_outside_the_active_rounds() {
        let mut pack = Draft::new("Игра".into());
        pack.rounds.truncate(1);
        pack.topics_per_round = 2;
        for name in ["Кино", "Музыка"] {
            let mut t = topic(Some(pack.rounds[0]));
            t.name = name.into();
            pack.topics.push(t);
        }
        let hidden = Uuid::new_v4();
        pack.hidden_rounds.push(hidden);
        for round in [Some(hidden), None] {
            let mut unused = topic(round);
            unused.questions[0].prompt_photo = Some("absent".into());
            pack.topics.push(unused);
        }
        assert!(pack.ready());
        let folder = tempfile::tempdir().unwrap();
        let file = crate::archive::encode(pack, folder.path(), &|| Ok(())).unwrap();
        let imported =
            crate::archive::decode_with_progress(file, folder.path(), true, &|| Ok(()), |_, _| {
                Ok(())
            })
            .unwrap();
        assert_eq!(imported.topics.len(), 2);
        let mut game = Game::new(Board::from_pack(imported));
        let now = Instant::now();
        let events = |cats| {
            Action::Settings(Settings {
                cats,
                ..Settings::default()
            })
        };
        assert!(command(&mut game, events(11), None, &[], &[], now).is_err());
        command(&mut game, events(10), None, &[], &[], now).unwrap();
    }

    #[test]
    fn warmup_draw_restores_cards_and_preserves_round_prices() {
        use crate::pack::Warmup;
        let mut draft = Draft::new("Пак".into());
        draft.rounds.truncate(1);
        draft.topics = (0..4).map(|_| topic(Some(draft.rounds[0]))).collect();
        let mut chosen = topic(None);
        chosen.name = "Отдельная разминка".into();
        let selected = chosen.id;
        let ids: HashSet<_> = chosen.questions.iter().map(|q| q.id).collect();
        draft.warmup = Warmup {
            enabled: true,
            selected: Some(selected),
            topics: vec![topic(None), chosen],
        };
        let now = Instant::now();
        let mut game = Game::new(Board::from_pack(draft.clone()));
        game.settings.warmup = WarmupSettings {
            enabled: true,
            topic: Some(selected),
            counts: [3, 3, 3],
            replacement: None,
        };
        command(&mut game, Action::Start {}, None, &[], &[], now).unwrap();
        assert_eq!(game.round_number(), 0);
        let cells = &game.board.rounds[0][0].cells;
        assert_eq!(cells.len(), 9);
        let mut seen = HashSet::new();
        for (i, c) in cells.iter().enumerate() {
            assert!(ids.contains(&c.question.id) && seen.insert(c.question.id));
            assert!(c.event.is_none());
            assert_eq!(
                c.question.difficulty,
                [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard][i / 3]
            );
            assert_eq!(game.value(i), 100);
        }
        let mut restored: Game =
            serde_json::from_value(serde_json::to_value(&game).unwrap()).unwrap();
        restored.restore_checkpoint(&draft, None, now).unwrap();
        assert_eq!(
            restored.board.rounds[0][0].cells[8].question.prompt,
            "Вопрос"
        );
        game.set_phase(Phase::RoundSummary, None, now);
        game.advance(now);
        assert_eq!(game.round_number(), 1);
        assert_eq!(game.value(4), 500);
        draft.warmup.topics[0].questions.clear();
        assert!(draft.warmup.ready());
        draft.warmup.selected = None;
        assert!(!draft.warmup.ready());
    }

    #[test]
    fn risk_free_is_hidden_then_exclusive_and_never_charges_a_penalty() {
        let now = Instant::now();
        let seats = ["one".to_owned(), "two".to_owned()];
        let cells = (0..5)
            .map(|_| Cell {
                question: question(),
                used: false,
                event: None,
            })
            .collect();
        let mut game = Game::new(Board {
            draw: Default::default(),
            warmup: false,
            warmup_candidates: vec![],
            rounds: vec![vec![Row {
                single_answer: false,
                name: "Тема".into(),
                cells,
            }]],
            reserve: vec![],
        });
        game.settings.first = Some(seats[0].clone());
        game.settings.risk_free = 4;
        game.settings.cats = 1;
        assert_eq!(
            command(&mut game, Action::Start {}, None, &seats, &[], now),
            Err("RISK_PLAYER_REQUIRED")
        );
        command(&mut game, Action::Start {}, None, &seats, &seats, now).unwrap();
        let cells: Vec<_> = game.board.rounds[0][0]
            .cells
            .iter()
            .enumerate()
            .filter_map(|(i, c)| matches!(c.event, Some(Event::RiskFree)).then_some(i))
            .collect();
        assert_eq!(cells.len(), 4);
        for (attempt, column) in cells.into_iter().enumerate() {
            game.set_phase(Phase::Field, None, now);
            assert!(game.view(true, None, now)["riskFree"].is_null());
            game.settings.unlimited_answer = attempt != 3;
            command(
                &mut game,
                Action::Choose { row: 0, column },
                Some("one"),
                &seats,
                &seats,
                now,
            )
            .unwrap();
            for (host, player) in [
                (true, None),
                (false, Some("one")),
                (false, Some("two")),
                (false, None),
            ] {
                let intro = game.view(host, player, now);
                assert_eq!(intro["riskFree"]["recipient"], "one");
                assert_eq!(intro["specialIntro"]["kind"], "risk");
                assert!(intro["question"].is_null());
            }
            if attempt == 0 {
                game.pause_if_recipient_offline(now, |id| id != "one");
                let later = now + Duration::from_secs(7);
                assert!(!game.tick(later));
                assert!(
                    game.phase == Phase::Preparing
                        && game.view(false, Some("two"), later)["question"].is_null()
                );
                assert_eq!(
                    command(
                        &mut game,
                        Action::Pause {},
                        None,
                        &seats,
                        &seats[1..],
                        later
                    ),
                    Err("RECIPIENT_OFFLINE")
                );
                command(&mut game, Action::Pause {}, None, &seats, &seats, later).unwrap();
            }
            let opens = game.deadline.unwrap();
            assert!(game.tick(opens));
            assert!(game.phase == Phase::Answer);
            assert_eq!(game.speaker.as_deref(), Some("one"));
            assert!(
                command(
                    &mut game,
                    Action::Buzz {},
                    Some("two"),
                    &seats,
                    &seats,
                    opens
                )
                .is_err()
            );
            let before = game.scores.get("one").copied().unwrap_or(0);
            if attempt < 2 {
                command(
                    &mut game,
                    Action::Judge {
                        correct: attempt == 0,
                    },
                    None,
                    &seats,
                    &seats,
                    opens,
                )
                .unwrap();
            } else if attempt == 2 {
                command(&mut game, Action::Skip {}, None, &seats, &seats, opens).unwrap();
            } else {
                game.advance(game.deadline.unwrap());
            }
            assert!(game.phase == Phase::Review && !game.public_answer);
            if attempt < 2 {
                assert!(game.auto_reveal.is_none() && game.deadline.is_none());
            } else {
                assert_eq!(
                    game.view(false, None, opens)["autoReveal"],
                    if attempt == 2 { "skip" } else { "timeout" }
                );
                assert!(game.tick(game.deadline.unwrap()));
                assert!(game.public_answer);
            }
            assert_eq!(
                game.scores["one"] - before,
                if attempt == 0 { game.value(column) } else { 0 }
            );
        }
    }

    #[test]
    fn single_answer_topics_close_after_the_first_verdict() {
        let now = Instant::now();
        let seats = ["one".to_owned(), "two".to_owned()];
        for (single_answer, individual, correct) in [
            (false, false, false),
            (true, false, false),
            (true, false, true),
            (false, true, false),
        ] {
            let mut game = Game::new(Board {
                draw: Default::default(),
                warmup: false,
                warmup_candidates: Vec::new(),
                rounds: vec![vec![Row {
                    single_answer,
                    name: "Тема".into(),
                    cells: vec![Cell {
                        question: Question {
                            single_answer: individual,
                            ..question()
                        },
                        used: false,
                        event: None,
                    }],
                }]],
                reserve: Vec::new(),
            });
            game.participants = seats.to_vec();
            game.set_phase(Phase::Buzz, Some(10_000), now);
            let buzz = now + Duration::from_secs(4);
            command(
                &mut game,
                Action::Buzz {},
                Some("one"),
                &seats,
                &seats,
                buzz,
            )
            .unwrap();
            assert_eq!(game.buzz_left_ms, Some(6000));
            assert!(game.deadline.is_none());
            let judge = buzz + Duration::from_secs(30);
            command(
                &mut game,
                Action::Judge { correct },
                None,
                &seats,
                &seats,
                judge,
            )
            .unwrap();
            if single_answer || individual {
                assert!(game.phase == Phase::Review);
                assert!(
                    command(
                        &mut game,
                        Action::Buzz {},
                        Some("two"),
                        &seats,
                        &seats,
                        judge
                    )
                    .is_err()
                );
            } else {
                assert_eq!(game.deadline, Some(judge + Duration::from_secs(6)));
                command(
                    &mut game,
                    Action::Buzz {},
                    Some("two"),
                    &seats,
                    &seats,
                    judge,
                )
                .unwrap();
            }
        }
    }

    #[test]
    fn display_media_follows_playback_and_keeps_unpublished_answers_private() {
        let now = Instant::now();
        let mut game = Game::new(Board {
            draw: Default::default(),
            warmup: false,
            warmup_candidates: Vec::new(),
            rounds: vec![vec![Row {
                single_answer: false,
                name: "Тема".into(),
                cells: vec![Cell {
                    question: Question {
                        prompt_photo: Some("prompt".into()),
                        prompt_mime: Some("video/mp4".into()),
                        answer_photo: Some("answer".into()),
                        answer_mime: Some("audio/wav".into()),
                        ..question()
                    },
                    used: true,
                    event: None,
                }],
            }]],
            reserve: Vec::new(),
        });
        game.set_phase(Phase::Reading, None, now);
        let display = game.view(false, None, now);
        assert_eq!(display["question"]["promptPhoto"], "prompt");
        assert_eq!(display["question"]["answerPhoto"], Value::Null);
        assert!(!game.allows_photo("answer", false));
        let playback = |asset: &str, answer| Action::MediaPlayback {
            asset: asset.into(),
            answer,
            playing: true,
            full: true,
            position_ms: 500,
        };
        assert!(command(&mut game, playback("answer", true), None, &[], &[], now).is_err());
        command(&mut game, playback("prompt", false), None, &[], &[], now).unwrap();
        let later = now + Duration::from_secs(1);
        assert_eq!(
            game.view(false, None, later)["mediaPlayback"]["prompt"]["positionMs"],
            1500
        );
        game.pause(later);
        let paused = game.view(false, None, later + Duration::from_secs(1));
        assert_eq!(
            paused["mediaPlayback"]["prompt"],
            json!({"positionMs":1500,"playing":false,"full":true})
        );
        game.paused_at = None;
        game.set_phase(Phase::Review, None, later);
        assert_eq!(
            game.view(false, None, later)["mediaPlayback"]["prompt"],
            Value::Null
        );
        game.public_answer = true;
        assert!(game.allows_photo("answer", false));
        command(&mut game, playback("answer", true), None, &[], &[], later).unwrap();
        assert_eq!(
            game.view(false, None, later)["mediaPlayback"]["answer"]["positionMs"],
            500
        );
    }

    #[test]
    fn accepted_auction_bids_restart_the_clock() {
        let now = Instant::now();
        let seats = ["one".to_owned(), "two".to_owned()];
        let mut game = Game::new(Board {
            draw: Default::default(),
            warmup: false,
            warmup_candidates: Vec::new(),
            rounds: vec![vec![Row {
                single_answer: false,
                name: "Тема".into(),
                cells: vec![Cell {
                    question: question(),
                    used: false,
                    event: Some(Event::Auction),
                }],
            }]],
            reserve: Vec::new(),
        });
        game.participants = seats.to_vec();
        game.set_phase(Phase::Field, None, now);
        command(
            &mut game,
            Action::Choose { row: 0, column: 0 },
            None,
            &seats,
            &seats,
            now,
        )
        .unwrap();
        for (host, player) in [(true, None), (false, None), (false, Some("one"))] {
            let view = game.view(host, player, now);
            assert_eq!(view["specialIntro"]["kind"], "auction");
            assert_eq!(view["specialIntro"]["points"], 100);
            assert!(
                view["auctionResult"].is_null()
                    && view["event"].is_null()
                    && view["question"].is_null()
            );
        }
        let opens = game.deadline.unwrap();
        assert!(!game.tick(opens - Duration::from_millis(1)));
        assert!(game.tick(opens));
        assert_eq!(game.view(true, None, opens)["phase"], "auction");
        assert_eq!(
            game.deadline,
            Some(opens + Duration::from_secs(game.settings.buzz))
        );
        let mut no_bids: Game =
            serde_json::from_value(serde_json::to_value(&game).unwrap()).unwrap();
        no_bids.deadline = game.deadline;
        assert!(no_bids.tick(no_bids.deadline.unwrap()));
        assert_eq!(no_bids.view(true, None, opens)["phase"], "reading");
        assert!(no_bids.tick(no_bids.deadline.unwrap()));
        assert_eq!(no_bids.view(true, None, opens)["phase"], "buzz");
        game.change_score("one", -1200);
        assert_eq!(
            game.view(false, Some("one"), opens)["event"]["bidLimit"],
            100
        );
        assert!(
            command(
                &mut game,
                Action::Bid { amount: 101 },
                Some("one"),
                &seats,
                &seats,
                opens
            )
            .is_err()
        );
        game.change_score("two", 200);
        for (second, player, amount) in [(8, "one", 100), (15, "two", 200)] {
            let bid_time = now + Duration::from_secs(second);
            command(
                &mut game,
                Action::Bid { amount },
                Some(player),
                &seats,
                &seats,
                bid_time,
            )
            .unwrap();
            assert_eq!(
                game.deadline,
                Some(bid_time + Duration::from_secs(game.settings.buzz))
            );
        }
        let deadline = game.deadline.unwrap();
        for id in ["one", "two"] {
            assert_eq!(game.view(false, Some(id), now)["event"]["canBid"], false);
        }
        assert!(
            command(
                &mut game,
                Action::Bid { amount: 200 },
                Some("one"),
                &seats,
                &seats,
                deadline
            )
            .is_err()
        );
        assert_eq!(game.deadline, Some(deadline));
        assert!(game.view(true, None, now).get("specialIntro").is_none());
        assert!(game.tick(deadline));
        let view = game.view(false, Some("two"), deadline);
        assert_eq!(view["phase"], "reading");
        assert!(view["specialIntro"].is_null());
        assert_eq!(view["auctionResult"]["winner"], "two");
        assert_eq!(view["question"]["points"], 200);
        assert_eq!(view["question"]["specialKind"], "auction");
        assert!(game.tick(game.deadline.unwrap()));
        assert_eq!(game.speaker.as_deref(), Some("two"));
    }

    #[test]
    fn host_can_start_without_players() {
        let now = Instant::now();
        let mut game = Game::new(Board {
            draw: Default::default(),
            warmup: false,
            warmup_candidates: Vec::new(),
            rounds: vec![Vec::new()],
            reserve: Vec::new(),
        });
        assert_eq!(
            command(&mut game, Action::Start {}, None, &[], &[], now),
            Ok(true)
        );
        assert!(game.participants.is_empty());
        assert!(game.chooser.is_none());
        assert!(game.phase == Phase::Round);
        let later = now + Duration::from_secs(60);
        assert!(!game.tick(later));
        assert_eq!(
            command(&mut game, Action::Advance {}, None, &[], &[], later),
            Ok(true)
        );
        assert!(game.phase == Phase::Themes);
        assert!(!game.tick(later + Duration::from_secs(60)));
        assert_eq!(
            command(&mut game, Action::Advance {}, None, &[], &[], later),
            Ok(true)
        );
        assert!(game.phase == Phase::Building);
    }

    #[test]
    fn start_excludes_reserved_offline_seats() {
        let now = Instant::now();
        let mut game = Game::new(Board {
            draw: Default::default(),
            warmup: false,
            warmup_candidates: Vec::new(),
            rounds: vec![Vec::new()],
            reserve: Vec::new(),
        });
        let seats = ["online", "offline"].map(str::to_owned);
        game.settings.first = Some(seats[1].clone());
        assert_eq!(
            command(&mut game, Action::Start {}, None, &seats, &seats[..1], now),
            Ok(true)
        );
        assert_eq!(game.chooser.as_deref(), Some("online"));
        assert_eq!(game.participants, seats[..1]);
        game.set_phase(Phase::Buzz, Some(1000), now);
        assert_eq!(
            command(
                &mut game,
                Action::Buzz {},
                Some("offline"),
                &seats,
                &seats,
                now
            ),
            Err("NOT_PARTICIPATING")
        );
    }

    #[test]
    fn oral_answer_deadline_respects_lobby_setting() {
        let now = Instant::now();
        let seats = ["first".to_string()];
        for unlimited in [false, true] {
            for exclusive in [false, true] {
                let mut game = Game::new(Board {
                    draw: Default::default(),
                    warmup: false,
                    warmup_candidates: Vec::new(),
                    rounds: vec![vec![Row {
                        single_answer: false,
                        name: "Тема".into(),
                        cells: vec![Cell {
                            question: question(),
                            used: false,
                            event: None,
                        }],
                    }]],
                    reserve: Vec::new(),
                });
                game.settings.unlimited_answer = unlimited;
                game.participants = seats.to_vec();
                if exclusive {
                    game.exclusive = Some(seats[0].clone());
                    game.set_phase(Phase::Reading, None, now);
                    assert!(game.advance(now));
                } else {
                    game.set_phase(Phase::Buzz, Some(1000), now);
                    command(
                        &mut game,
                        Action::Buzz {},
                        Some("first"),
                        &seats,
                        &seats,
                        now,
                    )
                    .unwrap();
                }
                assert!(game.phase == Phase::Answer);
                assert_eq!(
                    game.deadline,
                    (!unlimited).then_some(now + Duration::from_secs(10))
                );
                let later = now + Duration::from_secs(600);
                if unlimited {
                    assert!(!game.tick(later));
                }
                command(
                    &mut game,
                    Action::Judge { correct: true },
                    None,
                    &seats,
                    &seats,
                    later,
                )
                .unwrap();
                assert!(game.phase == Phase::Review);
            }
        }
    }

    #[test]
    fn buzz_resume_rejects_buffered_press_and_keeps_remaining_time() {
        let now = Instant::now();
        let mut game = Game::new(Board {
            draw: Default::default(),
            warmup: false,
            warmup_candidates: Vec::new(),
            rounds: vec![Vec::new()],
            reserve: Vec::new(),
        });
        let seats = ["first".into(), "second".into()];
        game.participants = seats.to_vec();
        game.set_phase(Phase::Buzz, Some(8000), now);
        let previous_window = game.phase_id;
        game.pause(now + Duration::from_secs(1));
        let resumed = now + Duration::from_secs(25);
        command(&mut game, Action::Pause {}, None, &seats, &seats, resumed).unwrap();
        assert_eq!(game.deadline, Some(resumed + Duration::from_secs(7)));
        let press = |phase_id| Command {
            id: Uuid::new_v4().to_string(),
            phase_id,
            action: Action::Buzz {},
        };
        assert_eq!(
            game.apply(
                press(previous_window),
                false,
                Some("first"),
                &seats,
                &seats,
                resumed
            ),
            Err("STALE_PHASE")
        );
        game.apply(
            press(game.phase_id),
            false,
            Some("second"),
            &seats,
            &seats,
            resumed,
        )
        .unwrap();
        assert_eq!(game.speaker.as_deref(), Some("second"));
    }

    #[test]
    fn final_fallback_preserves_submissions_and_pauses_the_wait() {
        let now = Instant::now();
        let seats = ["first".into(), "second".into()];
        let mut game = Game::new(Board {
            draw: Default::default(),
            warmup: false,
            warmup_candidates: Vec::new(),
            rounds: vec![Vec::new()],
            reserve: (0..3)
                .map(|n| (format!("Тема {n}"), vec![question(), question()]))
                .collect(),
        });
        game.participants = seats.to_vec();
        game.change_score("second", 100);
        game.set_phase(Phase::RoundSummary, None, now);
        assert!(game.advance(now));

        let skip = |players: &[String]| Action::FinalSkipPending {
            players: players.to_vec(),
        };
        assert_eq!(
            command(&mut game, skip(&seats[..1]), None, &seats, &seats[1..], now),
            Ok(true)
        );
        assert_eq!(game.view(true, None, now)["finalRound"]["turn"], "second");

        let paused = now + Duration::from_secs(10);
        assert_eq!(
            command(&mut game, Action::Pause {}, None, &seats, &seats, paused),
            Ok(true)
        );
        let resumed = paused + Duration::from_secs(50);
        assert_eq!(game.view(true, None, resumed)["remainingMs"], 110_000);
        assert_eq!(
            command(&mut game, Action::Pause {}, None, &seats, &seats, resumed),
            Ok(true)
        );
        assert_eq!(
            command(
                &mut game,
                skip(&seats[1..]),
                None,
                &seats,
                &seats,
                now + Duration::from_secs(169)
            ),
            Err("FINAL_ACTION_UNAVAILABLE")
        );
        let expired = now + Duration::from_secs(170);
        assert_eq!(
            command(&mut game, skip(&seats[1..]), None, &seats, &seats, expired),
            Ok(true)
        );
        assert_eq!(game.view(true, None, expired)["remainingMs"], FINAL_WAIT_MS);

        assert_eq!(
            command(
                &mut game,
                Action::FinalBet { amount: 25 },
                Some("second"),
                &seats,
                &seats[1..],
                expired
            ),
            Ok(true)
        );
        assert_eq!(
            command(
                &mut game,
                skip(&seats[..1]),
                None,
                &seats,
                &seats[1..],
                expired
            ),
            Ok(true)
        );
        assert_eq!(
            command(
                &mut game,
                Action::FinalAnswer {
                    answer: Some("Готовый ответ".into())
                },
                Some("first"),
                &seats,
                &seats[..1],
                expired
            ),
            Ok(true)
        );
        assert_eq!(
            command(
                &mut game,
                skip(&seats[1..]),
                None,
                &seats,
                &seats[..1],
                expired
            ),
            Ok(true)
        );
        assert_eq!(
            command(
                &mut game,
                Action::FinalNext {},
                None,
                &seats,
                &seats[..1],
                expired
            ),
            Ok(true)
        );
        let revealed = game.view(true, None, expired);
        assert_eq!(
            revealed["finalRound"]["revealed"]["answer"],
            "Готовый ответ"
        );
        assert_eq!(revealed["finalRound"]["revealed"]["bet"], 0);
        assert_eq!(
            command(
                &mut game,
                Action::FinalJudge { correct: true },
                None,
                &seats,
                &seats[..1],
                expired
            ),
            Ok(true)
        );
        assert_eq!(
            command(
                &mut game,
                Action::FinalNext {},
                None,
                &seats,
                &seats[..1],
                expired
            ),
            Ok(true)
        );
        let revealed = game.view(true, None, expired);
        assert!(revealed["finalRound"]["revealed"]["answer"].is_null());
        assert_eq!(revealed["finalRound"]["revealed"]["bet"], 25);
        assert_eq!(
            command(
                &mut game,
                Action::FinalJudge { correct: false },
                None,
                &seats,
                &seats[..1],
                expired
            ),
            Ok(true)
        );
        assert_eq!(game.scores["second"], 75);
    }

    #[test]
    fn chooser_waits_for_the_same_reveal_as_every_other_role() {
        let now = Instant::now();
        let seats = ["one".to_owned(), "two".to_owned()];
        let mut game = Game::new(Board {
            draw: Default::default(),
            warmup: false,
            warmup_candidates: Vec::new(),
            rounds: vec![vec![Row {
                single_answer: false,
                name: "Тема".into(),
                cells: vec![Cell {
                    question: Question {
                        prompt_explanation: "Уточнение".into(),
                        explanation: "Пояснение".into(),
                        text_styles: serde_json::from_value(json!({
                            "prompt": [{"start":0, "end":6, "styles":["bold"]}],
                            "promptExplanation": [{"start":0, "end":9, "styles":["italic"]}],
                            "answer": [{"start":0, "end":5, "styles":["code"]}],
                            "explanation": [{"start":0, "end":9, "styles":["underline"]}]
                        }))
                        .unwrap(),
                        ..question()
                    },
                    used: false,
                    event: None,
                }],
            }]],
            reserve: Vec::new(),
        });
        game.participants = seats.to_vec();
        game.chooser = Some(seats[0].clone());
        game.set_phase(Phase::Field, None, now);
        command(
            &mut game,
            Action::Choose { row: 0, column: 0 },
            Some("one"),
            &seats,
            &seats,
            now,
        )
        .unwrap();
        let roles = [
            (true, None),
            (false, Some("one")),
            (false, Some("two")),
            (false, None),
        ];
        assert!(!game.tick(now + Duration::from_millis(1999)));
        for (host, player) in roles {
            let view = game.view(host, player, now);
            assert_eq!(view["phase"], "preparing");
            assert!(view.get("specialIntro").is_none());
            assert!(view["question"].is_null());
        }
        let reveal = now + Duration::from_secs(2);
        assert!(game.tick(reveal));
        for (host, player) in roles {
            let view = game.view(host, player, reveal);
            assert_eq!(view["phase"], "reading");
            assert_eq!(view["question"]["promptExplanation"], "Уточнение");
            assert!(view["question"]["explanation"].is_null());
            let styles = &view["question"]["textStyles"];
            assert_eq!(styles["prompt"][0]["styles"][0], "bold");
            assert_eq!(styles["promptExplanation"][0]["styles"][0], "italic");
            assert_eq!(styles["answer"].is_array(), host);
            assert!(styles["explanation"].is_null());
            assert!(view["question"]["prompt"].is_string());
            assert_eq!(view["remainingMs"], 8000);
        }
        let buzz = reveal + Duration::from_secs(8);
        assert!(game.tick(buzz));
        let review = buzz + Duration::from_secs(10);
        assert!(game.tick(review));
        assert!(game.view(false, None, review)["question"]["answer"].is_null());
        assert!(command(&mut game, Action::Advance {}, None, &seats, &seats, review).is_err());
        command(&mut game, Action::Publish {}, None, &seats, &seats, review).unwrap();
        assert!(game.auto_reveal.is_none() && game.deadline.is_none());
        assert!(!game.tick(review + Duration::from_secs(10)));
        assert!(game.view(false, None, review)["question"]["answer"].is_string());
        for (host, player) in roles {
            let view = game.view(host, player, review);
            assert_eq!(view["question"]["explanation"], "Пояснение");
            let styles = &view["question"]["textStyles"];
            assert_eq!(styles["answer"][0]["styles"][0], "code");
            assert_eq!(styles["explanation"][0]["styles"][0], "underline");
        }
        command(&mut game, Action::Advance {}, None, &seats, &seats, review).unwrap();
    }

    #[test]
    fn automatic_reveal_survives_restore_and_waits_for_the_host_after_publication() {
        let mut pack = Draft::new("Пак".into());
        pack.rounds.truncate(1);
        pack.topics_per_round = 2;
        for name in ["А", "Б"] {
            let mut item = topic(Some(pack.rounds[0]));
            item.name = name.into();
            for card in &mut item.questions {
                card.answer_photo = Some("solution".into());
                card.explanation = "Почему".into();
            }
            pack.topics.push(item);
        }
        for (source, event, reason) in [
            (Phase::Reading, None, "skip"),
            (Phase::Cat, Some(Event::Cat), "skip"),
            (Phase::Auction, Some(Event::Auction), "skip"),
            (Phase::Preparing, Some(Event::RiskFree), "skip"),
            (Phase::Buzz, None, "timeout"),
            (Phase::Answer, Some(Event::RiskFree), "timeout"),
        ] {
            let now = Instant::now();
            let mut game = Game::new(Board::from_pack(pack.clone()));
            let cell = &mut game.board.rounds[0][0].cells[0];
            cell.used = true;
            cell.event = event;
            if matches!(event, Some(Event::RiskFree)) {
                game.settings.risk_free = 1;
                game.exclusive = Some("one".into());
            }
            let now = if reason == "skip" {
                game.set_phase(source, Some(1000), now);
                game.pause(now);
                command(&mut game, Action::Skip {}, None, &[], &[], now).unwrap();
                let resume = now + Duration::from_secs(10);
                assert!(!game.tick(resume));
                command(&mut game, Action::Pause {}, None, &[], &[], resume).unwrap();
                resume
            } else {
                game.set_phase(source, Some(0), now);
                assert!(game.tick(now));
                now
            };
            let phase = game.phase_id();
            let elapsed = now + Duration::from_millis(400);
            let remaining = game.checkpoint_time(elapsed);
            assert_eq!(remaining, Some(Duration::from_millis(AUTO_REVEAL_MS - 400)));
            let mut game: Game =
                serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
            game.restore_checkpoint(&pack, remaining, elapsed).unwrap();
            let resume = elapsed + Duration::from_secs(30);
            assert!(!game.tick(resume));
            command(&mut game, Action::Pause {}, None, &[], &[], resume).unwrap();
            let reveal = resume + remaining.unwrap();
            let before = reveal - Duration::from_millis(1);
            assert!(!game.tick(before));
            assert!(!game.allows_photo("solution", false));
            for player in [None, Some("one")] {
                let view = game.view(false, player, before);
                assert_eq!(view["autoReveal"], reason);
                assert_eq!(view["remainingMs"], 1);
                assert!(view["question"]["answer"].is_null());
                assert!(view["question"]["explanation"].is_null());
            }
            assert!(game.tick(reveal));
            assert_eq!(game.phase_id(), phase);
            assert!(game.allows_photo("solution", false));
            for player in [None, Some("one")] {
                let view = game.view(false, player, reveal);
                assert!(view["autoReveal"].is_null() && view["remainingMs"].is_null());
                assert_eq!(view["question"]["answer"], "Ответ");
                assert_eq!(view["question"]["explanation"], "Почему");
            }
            let later = reveal + Duration::from_secs(60);
            assert!(!game.tick(later));
            command(&mut game, Action::Advance {}, None, &[], &[], later).unwrap();
            assert!(game.phase == Phase::Field);
        }
    }

    #[test]
    fn offline_cat_recipient_can_be_reassigned_without_losing_pause() {
        let now = Instant::now();
        let seats = ["chooser".into(), "alternative".into(), "recipient".into()];
        let mut game = Game::new(Board {
            draw: Default::default(),
            warmup: false,
            warmup_candidates: Vec::new(),
            rounds: vec![vec![Row {
                single_answer: false,
                name: "Тема".into(),
                cells: vec![Cell {
                    question: question(),
                    used: false,
                    event: Some(Event::Cat),
                }],
            }]],
            reserve: Vec::new(),
        });
        game.participants = seats.to_vec();
        game.chooser = Some(seats[0].clone());
        game.set_phase(Phase::Field, None, now);
        assert_eq!(
            command(
                &mut game,
                Action::Choose { row: 0, column: 0 },
                None,
                &seats,
                &seats,
                now
            ),
            Ok(true)
        );
        let intro = game.view(false, None, now);
        assert_eq!(intro["specialIntro"]["kind"], "cat");
        assert!(intro["specialIntro"]["recipient"].is_null());
        assert!(intro["event"].is_null() && intro["question"].is_null());
        let now = game.deadline.unwrap();
        assert!(game.tick(now));
        assert_eq!(game.view(true, None, now)["phase"], "cat");
        assert_eq!(
            command(
                &mut game,
                Action::Assign {
                    player: seats[2].clone()
                },
                None,
                &seats,
                &seats,
                now
            ),
            Ok(true)
        );
        let display = game.view(false, None, now);
        assert_eq!(display["displaySelection"]["recipient"], "recipient");
        assert_eq!(display["displaySelection"]["sender"], seats[0]);
        assert!(display["specialIntro"].is_null());
        assert_eq!(display["phase"], "reading");
        assert_eq!(display["question"]["specialKind"], "cat");
        assert_eq!(display["displaySelection"]["topic"], "Тема");
        assert!(display["question"]["answer"].is_null());
        assert!(game.view(false, Some("chooser"), now)["displaySelection"].is_null());
        let disconnected = now + Duration::from_secs(1);
        game.pause_if_recipient_offline(disconnected, |id| id != "recipient");
        let reassigned = disconnected + Duration::from_secs(30);
        assert_eq!(
            command(
                &mut game,
                Action::Assign {
                    player: seats[1].clone()
                },
                None,
                &seats,
                &seats[..2],
                reassigned
            ),
            Ok(true)
        );
        assert_eq!(
            game.view(true, None, reassigned)["catRecipient"],
            "alternative"
        );
        assert_eq!(game.paused_at, Some(disconnected));
        assert_eq!(
            command(
                &mut game,
                Action::Pause {},
                None,
                &seats,
                &seats[..2],
                reassigned
            ),
            Ok(true)
        );
        assert_eq!(game.view(true, None, reassigned)["remainingMs"], 8_000);
    }

    #[test]
    fn scores_remain_precise_after_an_extreme_accepted_wager() {
        let mut game = Game::new(Board {
            draw: Default::default(),
            warmup: false,
            warmup_candidates: Vec::new(),
            rounds: vec![Vec::new()],
            reserve: Vec::new(),
        });
        assert_eq!(
            game.change_score("player", SCORE_LIMIT - 20),
            SCORE_LIMIT - 20
        );
        assert_eq!(game.change_score("player", i64::MAX), 20);
        assert_eq!(game.change_score("player", i64::MIN), -2 * SCORE_LIMIT);
        assert_eq!(game.scores["player"], -SCORE_LIMIT);
    }

    #[test]
    fn standings_are_private_until_the_game_ends() {
        let now = Instant::now();
        let mut game = Game::new(Board {
            draw: Default::default(),
            warmup: false,
            warmup_candidates: Vec::new(),
            rounds: vec![Vec::new()],
            reserve: Vec::new(),
        });
        game.participants = vec!["one".into(), "two".into()];
        game.change_score("one", 150);
        game.change_score("two", 600);
        game.set_phase(Phase::RoundSummary, None, now);
        for key in ["scores", "roundChanges", "roundScoreProgress"] {
            let private = game.view(false, Some("one"), now);
            assert!(private[key]["one"].is_object() || private[key]["one"] == 150);
            assert!(private[key]["two"].is_null());
            assert!(
                game.view(false, Some("observer"), now)[key]
                    .as_object()
                    .unwrap()
                    .is_empty()
            );
            assert_eq!(
                game.view(true, None, now)[key].as_object().unwrap().len(),
                2
            );
            assert_eq!(
                game.view(false, None, now)[key].as_object().unwrap().len(),
                2
            );
        }
        game.set_phase(Phase::Finished, None, now);
        assert_eq!(game.view(false, Some("one"), now)["scores"]["two"], 600);
    }

    #[test]
    fn round_summary_tracks_peak_and_last_change_across_rounds() {
        let now = Instant::now();
        let mut game = Game::new(Board {
            draw: Default::default(),
            warmup: false,
            warmup_candidates: Vec::new(),
            rounds: vec![Vec::new(), Vec::new()],
            reserve: Vec::new(),
        });
        game.participants = vec!["player".into()];
        game.set_phase(Phase::Field, None, now);

        game.change_score("player", 200);
        game.change_score("player", -100);
        game.change_score("player", 0);
        game.set_phase(Phase::RoundSummary, None, now);
        let summary = game.view(true, None, now);
        assert_eq!(summary["roundChanges"]["player"], 100);
        assert_eq!(summary["roundScoreProgress"]["player"]["peak"], 200);
        assert_eq!(summary["roundScoreProgress"]["player"]["lastDelta"], -100);

        assert!(game.advance(now));
        assert!(game.view(true, None, now)["roundScoreProgress"].is_null());
        game.change_score("player", 150);
        game.set_phase(Phase::RoundSummary, None, now);
        let summary = game.view(false, Some("player"), now);
        assert_eq!(summary["scores"]["player"], 250);
        assert_eq!(summary["roundChanges"]["player"], 150);
        assert_eq!(summary["roundScoreProgress"]["player"]["peak"], 250);
        assert_eq!(summary["roundScoreProgress"]["player"]["lastDelta"], 150);
    }

    fn pool_with_topics(count: usize) -> Draft {
        let mut pack = Draft::new("Пул".into());
        pack.rounds.truncate(1);
        pack.topic_mode = TopicMode::SharedPool;
        for i in 0..count {
            let mut t = topic(None);
            t.name = format!("Тема {i}");
            for q in &mut t.questions {
                q.prompt = q.id.to_string();
            }
            pack.topics.push(t);
        }
        pack
    }

    #[test]
    fn risk_and_double_use_separate_cells_and_prices() {
        let mut game = Game::new(Board::from_pack(pool_with_topics(5)));
        let seats = vec!["one".to_owned()];
        let now = Instant::now();
        let settings = Settings {
            risk_free: 3,
            doubles: 4,
            ..Default::default()
        };
        command(
            &mut game,
            Action::Settings(settings),
            None,
            &seats,
            &seats,
            now,
        )
        .unwrap();
        command(&mut game, Action::Start {}, None, &seats, &seats, now).unwrap();
        let mut counts = [0, 0];
        for (r, row) in game.board.rounds[0].iter().enumerate() {
            for (c, cell) in row.cells.iter().enumerate() {
                game.selection = (r, c);
                match cell.event {
                    Some(Event::RiskFree) => {
                        counts[0] += 1;
                        assert_eq!(game.question_price(), game.value(c));
                    }
                    Some(Event::Double) => {
                        counts[1] += 1;
                        assert_eq!(game.question_price(), game.value(c) * 2);
                    }
                    _ => {}
                }
            }
        }
        assert_eq!(counts, [3, 4]);
    }

    #[test]
    fn history_uses_recency_to_break_ties_between_equally_played_topics() {
        let pack = pool_with_topics(5);
        let history = pack
            .topics
            .iter()
            .enumerate()
            .map(|(i, t)| (t.questions[0].id, (1, i as u64 + 1)))
            .collect();
        let board = Board::draw(pack, history);
        assert!(board.rounds[0].iter().all(|row| row.name != "Тема 4"));
    }

    #[test]
    fn history_replacement_exhaustion_preserves_the_last_unseen_reserve() {
        let mut pack = pool_with_topics(2);
        pack.topics_per_round = 2;
        let history = pack
            .topics
            .iter()
            .flat_map(|t| &t.questions)
            .filter(|q| q.difficulty == Difficulty::Hard)
            .map(|q| (q.id, (2, 1)))
            .collect();
        let mut game = Game::new(Board::draw(pack.clone(), history));
        // Only three hard reserve cards in the chosen topic are distinct.
        game.board
            .reserve
            .retain(|(name, _)| name == &game.board.rounds[0][0].name);
        let now = Instant::now();
        game.set_phase(Phase::Field, None, now);
        command(
            &mut game,
            Action::Choose { row: 0, column: 4 },
            None,
            &[],
            &[],
            now,
        )
        .unwrap();
        game.begin_reading(now);
        for available in [3, 2] {
            let counts = &game.view(true, None, now)["replacement"];
            assert_eq!(counts, &json!({"plays":2,"available":available,"fresh":0}));
            command(&mut game, Action::Replace {}, None, &[], &[], now).unwrap();
        }
        assert_eq!(game.view(true, None, now)["replacement"]["available"], 0);
        assert_eq!(
            command(&mut game, Action::Replace {}, None, &[], &[], now),
            Err("COMMAND_UNAVAILABLE")
        );
        let opened = game.take_opened();
        let mut restored: Game =
            serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        restored.restore_checkpoint(&pack, None, now).unwrap();
        assert!(restored.replacements().is_empty());
        let bank = restored.board.final_bank();
        assert_eq!(bank.len(), 1);
        assert_eq!(bank[0].1.len(), 1);
        assert!(!opened.contains(&bank[0].1[0].id));
    }

    #[test]
    fn history_draw_and_replacement_keep_the_fixed_final_private() {
        let mut pack = pool_with_topics(5);
        let fixed = pack.topics[0]
            .questions
            .iter_mut()
            .find(|q| q.difficulty == Difficulty::Hard)
            .unwrap();
        fixed.special_final = true;
        let id = fixed.id;
        let board = Board::from_pack(pack.clone());
        let seen: HashMap<_, _> = board.rounds[0]
            .iter()
            .map(|row| (row.cells[0].question.id, (1, 1)))
            .collect();
        let mut game = Game::new(Board::draw(pack.clone(), seen.clone()));
        for row in &game.board.rounds[0] {
            assert!(!seen.contains_key(&row.cells[0].question.id));
            assert!(row.cells.iter().all(|c| c.question.id != id));
        }
        let now = Instant::now();
        game.set_phase(Phase::Field, None, now);
        command(
            &mut game,
            Action::Choose { row: 0, column: 0 },
            None,
            &[],
            &[],
            now,
        )
        .unwrap();
        let first = game.current().question.clone();
        game.begin_reading(now);
        assert!(game.view(false, None, now)["replacement"].is_null());
        command(&mut game, Action::Replace {}, None, &[], &[], now).unwrap();
        assert_ne!(first.id, game.current().question.id);
        assert_eq!(first.difficulty, game.current().question.difficulty);
        assert!(!seen.contains_key(&game.current().question.id));
        assert_eq!(
            game.take_opened(),
            vec![first.id, game.current().question.id]
        );
        let mut restored: Game =
            serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        restored.restore_checkpoint(&pack, None, now).unwrap();
        assert!(restored.replacements().iter().all(|q| q.id != first.id));
        assert_eq!(restored.board.final_bank()[0].1[0].id, id);
    }

    #[test]
    fn expanded_media_is_public_only_on_the_correct_side_and_resets_on_timeout() {
        let mut game = Game::new(Board::from_pack(pool_with_topics(5)));
        let now = Instant::now();
        let q = &mut game.board.rounds[0][0].cells[0].question;
        q.prompt_photo = Some("image".into());
        q.answer_photo = Some("solution".into());
        game.begin_reading(now);
        let expand = |answer| Action::Expand {
            answer,
            expanded: true,
        };
        assert!(command(&mut game, expand(true), None, &[], &[], now).is_err());
        command(&mut game, expand(false), None, &[], &[], now).unwrap();
        assert_eq!(game.view(false, None, now)["mediaExpanded"], true);
        game.tick(game.deadline.unwrap());
        assert!(!game.expanded);
        game.set_phase(Phase::Review, None, now);
        game.publish_answer();
        command(&mut game, expand(true), None, &[], &[], now).unwrap();
        assert!(game.expanded);
    }

    fn competition(mode: FinalMode, players: &[&str], now: Instant) -> (Draft, Game) {
        let mut pack = pool_with_topics(5);
        pack.final_config = FinalConfig {
            source: Default::default(),
            mode,
            hints: ["Первая".into(), "Вторая".into(), "Третья".into()],
        };
        pack.topics[0]
            .questions
            .iter_mut()
            .find(|q| q.difficulty == Difficulty::Hard)
            .unwrap()
            .special_final = true;
        let mut game = Game::new(Board::from_pack(pack.clone()));
        game.participants = players.iter().map(|p| p.to_string()).collect();
        game.set_phase(Phase::RoundSummary, None, now);
        assert!(game.advance(now));
        assert!(game.phase == Phase::Final);
        (pack, game)
    }

    #[test]
    fn dedicated_finals_follow_the_selected_theme_and_survive_resume() {
        let now = Instant::now();
        let mut pack = pool_with_topics(5);
        pack.final_config.source = FinalSource::Topics;
        pack.final_config.mode = FinalMode::Hints;
        assert!(Board::from_pack(pack.clone()).final_issue().is_some());
        for t in &mut pack.topics[..2] {
            t.questions.push(Question {
                prompt: format!("Финал {}", t.name),
                final_hints: Some([t.name.clone(), "2".into(), "3".into()]),
                ..question()
            });
        }
        let mut game = Game::new(Board::from_pack(pack.clone()));
        assert_eq!(game.board.final_bank().len(), 2);
        assert!(
            game.board
                .random_bank()
                .iter()
                .flat_map(|(_, cards)| cards)
                .all(|q| q.final_hints.is_none())
        );
        let seats = vec!["a".to_owned(), "b".to_owned()];
        game.participants = seats.clone();
        game.set_phase(Phase::RoundSummary, None, now);
        assert!(game.advance(now));
        let view = game.view(true, None, now);
        let stage = &view["finalRound"];
        let winning = stage["themes"][1].as_str().unwrap();
        command(
            &mut game,
            Action::Exclude { index: 0 },
            stage["turn"].as_str(),
            &seats,
            &seats,
            now,
        )
        .unwrap();
        for id in &seats {
            command(
                &mut game,
                Action::FinalBet { amount: 100 },
                Some(id),
                &seats,
                &seats,
                now,
            )
            .unwrap();
        }
        let left = game.checkpoint_time(now);
        let mut game: Game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        game.restore_checkpoint(&pack, left, now).unwrap();
        assert_eq!(
            game.view(false, None, now)["finalRound"]["prompt"],
            format!("Финал {winning}")
        );
        command(&mut game, Action::Pause {}, None, &seats, &seats, now).unwrap();
        let later = now + Duration::from_secs(15);
        assert!(game.tick(later));
        assert_eq!(
            game.view(false, None, later)["finalRound"]["hints"],
            json!([winning])
        );

        pack.final_config.source = FinalSource::Pack;
        assert!(Board::from_pack(pack.clone()).final_issue().is_some());
        let mut global = topic(None);
        global.name = "Финал".into();
        global.questions = vec![Question {
            prompt: "Общий".into(),
            final_hints: Some(["1".into(), "2".into(), "3".into()]),
            ..question()
        }];
        pack.final_topic = Some(global);
        let board = Board::from_pack(pack);
        assert_eq!(board.final_issue(), None);
        assert_eq!(board.final_bank()[0].1[0].prompt, "Общий");
    }

    #[test]
    fn legacy_hints_import_without_inventing_a_third_hint() {
        let (mut pack, _) = competition(FinalMode::Hints, &["a"], Instant::now());
        pack.final_config =
            serde_json::from_value(json!({"mode":"hints","hints":["А","Б"]})).unwrap();
        assert_eq!(pack.final_config.hints, ["А", "Б", ""]);
        assert!(Board::from_pack(pack).final_issue().is_some());
    }

    #[test]
    fn hints_debt_relief_never_reduces_the_reward() {
        let now = Instant::now();
        let (_, mut game) = competition(FinalMode::Hints, &["a", "b"], now);
        let seats = game.participants.clone();
        for (id, score) in [("a", -150), ("b", -800)] {
            game.scores.insert(id.into(), score);
            command(
                &mut game,
                Action::FinalBet { amount: 100 },
                Some(id),
                &seats,
                &seats,
                now,
            )
            .unwrap();
        }
        for id in &seats {
            command(
                &mut game,
                Action::FinalAnswer {
                    answer: Some("Ответ".into()),
                },
                Some(id),
                &seats,
                &seats,
                now,
            )
            .unwrap();
        }
        for _ in &seats {
            command(&mut game, Action::FinalNext {}, None, &seats, &seats, now).unwrap();
            command(
                &mut game,
                Action::FinalJudge { correct: true },
                None,
                &seats,
                &seats,
                now,
            )
            .unwrap();
        }
        assert_eq!((game.scores["a"], game.scores["b"]), (100, 0));
    }

    #[test]
    fn hint_clock_preserves_private_answers_and_multiplier_on_resume() {
        let now = Instant::now();
        let (pack, mut game) = competition(FinalMode::Hints, &["a", "b", "c", "d", "e"], now);
        let seats = game.participants.clone();
        for id in &seats {
            command(
                &mut game,
                Action::FinalBet { amount: 99 },
                Some(id),
                &seats,
                &seats,
                now,
            )
            .unwrap();
        }
        let answer = || Action::FinalAnswer {
            answer: Some("Мой ответ".into()),
        };
        command(&mut game, answer(), Some("a"), &seats, &seats, now).unwrap();
        let view = game.view(false, Some("b"), now);
        assert_eq!(view["finalRound"]["hints"], json!([]));
        assert!(view["finalRound"]["ownAnswer"].is_null());
        let later = now + Duration::from_secs(15);
        assert!(game.tick(later));
        assert_eq!(
            game.view(false, None, later)["finalRound"]["hints"],
            json!(["Первая"])
        );
        assert!(command(&mut game, answer(), Some("a"), &seats, &seats, later).is_err());
        command(&mut game, answer(), Some("b"), &seats, &seats, later).unwrap();
        let left = game.checkpoint_time(later);
        let mut game: Game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
        game.restore_checkpoint(&pack, left, later).unwrap();
        let resume = later + Duration::from_secs(60);
        assert!(!game.tick(resume));
        command(&mut game, Action::Pause {}, None, &seats, &seats, resume).unwrap();
        assert_eq!(
            game.view(false, Some("b"), resume)["finalRound"]["ownAnswer"],
            "Мой ответ"
        );
        assert!(game.tick(resume + Duration::from_secs(15)));
        assert_eq!(
            game.view(false, None, resume)["finalRound"]["hints"],
            json!(["Первая", "Вторая"])
        );
        command(
            &mut game,
            answer(),
            Some("c"),
            &seats,
            &seats,
            resume + Duration::from_secs(15),
        )
        .unwrap();
        let third = resume + Duration::from_secs(30);
        assert!(game.tick(third));
        assert_eq!(
            game.view(false, None, third)["finalRound"]["hints"],
            json!(["Первая", "Вторая", "Третья"])
        );
        command(&mut game, answer(), Some("d"), &seats, &seats, third).unwrap();
        let end = resume + Duration::from_secs(45);
        assert!(game.tick(end));
        for _ in &seats {
            command(&mut game, Action::FinalNext {}, None, &seats, &seats, end).unwrap();
            command(
                &mut game,
                Action::FinalJudge { correct: true },
                None,
                &seats,
                &seats,
                end,
            )
            .unwrap();
        }
        assert_eq!(
            seats.iter().map(|id| game.scores[id]).collect::<Vec<_>>(),
            vec![247, 198, 148, 99, -99]
        );
    }

    #[test]
    fn blitz_keeps_future_bets_private_and_reserves_fixed_question_for_last() {
        let now = Instant::now();
        let (pack, mut game) = competition(FinalMode::Blitz, &["a"], now);
        let seats = game.participants.clone();
        game.scores.insert("a".into(), -800);
        let split = |parts| Action::FinalSplit { parts };
        assert!(
            command(
                &mut game,
                split([50, 50, 1]),
                Some("a"),
                &seats,
                &seats,
                now
            )
            .is_err()
        );
        assert!(command(&mut game, split([-1, 1, 0]), Some("a"), &seats, &seats, now).is_err());
        command(
            &mut game,
            split([20, 30, 50]),
            Some("a"),
            &seats,
            &seats,
            now,
        )
        .unwrap();
        for (index, delta) in [20, 30, 750].into_iter().enumerate() {
            let remaining = game.checkpoint_time(now);
            assert_eq!(remaining, Some(Duration::from_secs(20)));
            game = serde_json::from_slice(&serde_json::to_vec(&game).unwrap()).unwrap();
            game.restore_checkpoint(&pack, remaining, now).unwrap();
            command(&mut game, Action::Pause {}, None, &seats, &seats, now).unwrap();
            let view = game.view(false, None, now);
            assert!(view["finalRound"]["ownParts"].is_null());
            let fixed = pack.topics[0]
                .questions
                .iter()
                .find(|q| q.special_final)
                .unwrap();
            assert_eq!(view["finalRound"]["prompt"] == fixed.prompt, index == 2);
            command(
                &mut game,
                Action::FinalAnswer {
                    answer: Some("Ответ".into()),
                },
                Some("a"),
                &seats,
                &seats,
                now,
            )
            .unwrap();
            command(&mut game, Action::FinalNext {}, None, &seats, &seats, now).unwrap();
            command(
                &mut game,
                Action::FinalJudge { correct: true },
                None,
                &seats,
                &seats,
                now,
            )
            .unwrap();
            assert_eq!(
                game.view(true, None, now)["finalRound"]["revealed"]["delta"],
                delta
            );
            command(&mut game, Action::FinalNext {}, None, &seats, &seats, now).unwrap();
        }
        assert!(game.finished());
        assert_eq!(game.scores["a"], 0);
        assert_eq!(game.final_scores["a"], 800);
    }

    #[test]
    fn duel_tie_includes_all_runners_up_and_only_one_signal_per_player() {
        let now = Instant::now();
        for gap in [100, 101] {
            let (_, mut game) = competition(FinalMode::Duel, &["a", "b", "c", "d"], now);
            let seats = game.participants.clone();
            game.scores.insert("a".into(), gap);
            game.scores.insert("d".into(), -1);
            for id in &seats {
                command(
                    &mut game,
                    Action::FinalBet { amount: 0 },
                    Some(id),
                    &seats,
                    &seats,
                    now,
                )
                .unwrap();
            }
            for id in &seats {
                command(
                    &mut game,
                    Action::FinalAnswer { answer: None },
                    Some(id),
                    &seats,
                    &seats,
                    now,
                )
                .unwrap();
            }
            let next = || Action::FinalNext {};
            for _ in &seats {
                command(&mut game, next(), None, &seats, &seats, now).unwrap();
                command(
                    &mut game,
                    Action::FinalJudge { correct: false },
                    None,
                    &seats,
                    &seats,
                    now,
                )
                .unwrap();
            }
            command(&mut game, next(), None, &seats, &seats, now).unwrap();
            if gap > 100 {
                assert!(game.finished());
                continue;
            }
            let signal = |game: &mut Game, id: &str| {
                command(game, Action::FinalSignal {}, Some(id), &seats, &seats, now)
            };
            assert!(signal(&mut game, "b").is_err());
            command(&mut game, next(), None, &seats, &seats, now).unwrap();
            assert!(signal(&mut game, "d").is_err());
            signal(&mut game, "b").unwrap();
            assert!(signal(&mut game, "b").is_err());
            signal(&mut game, "c").unwrap();
            assert!(game.view(false, None, now)["finalRound"]["solution"].is_null());
            for correct in [false, true] {
                command(
                    &mut game,
                    Action::FinalJudge { correct },
                    None,
                    &seats,
                    &seats,
                    now,
                )
                .unwrap();
            }
            assert_eq!(game.scores["c"], 200);
            assert_eq!(game.scores["b"], 0);
            command(&mut game, next(), None, &seats, &seats, now).unwrap();
            assert!(game.finished());
        }
    }

    #[test]
    fn negative_score_final_limits_loss_and_can_clear_debt() {
        let now = Instant::now();
        for correct in [true, false] {
            let mut game = Game::new(Board::from_pack(pool_with_topics(5)));
            game.participants = vec!["p".into()];
            game.scores.insert("p".into(), -800);
            game.final_round = FinalRound::new(
                vec![("Тема".into(), vec![question()])],
                &HashSet::new(),
                game.participants.clone(),
                &game.scores,
            );
            game.set_phase(Phase::Final, None, now);
            let seats = game.participants.clone();
            let mut play = |action, player| command(&mut game, action, player, &seats, &seats, now);
            assert!(play(Action::FinalBet { amount: 101 }, Some("p")).is_err());
            play(Action::FinalBet { amount: 100 }, Some("p")).unwrap();
            play(
                Action::FinalAnswer {
                    answer: Some("ответ".into()),
                },
                Some("p"),
            )
            .unwrap();
            play(Action::FinalNext {}, None).unwrap();
            play(Action::FinalJudge { correct }, None).unwrap();
            assert_eq!(game.scores["p"], if correct { 0 } else { -900 });
        }
    }

    #[test]
    fn full_warmup_catalog_fits_in_a_host_websocket_frame() {
        let mut pack = pool_with_topics(200);
        pack.rounds = (0..20).map(|_| Uuid::new_v4()).collect();
        pack.topics_per_round = 5;
        for (index, topic) in pack.topics.iter_mut().enumerate() {
            topic.name = format!("{index:03} {}", "🎲".repeat(112));
        }
        let game = Game::new(Board::from_pack(pack));
        let host_view = game.view(true, None, Instant::now());
        let catalog = host_view["warmupTopics"].as_array().unwrap();
        assert_eq!(catalog.len(), 200);
        let occupied = catalog
            .iter()
            .find(|topic| topic["round"].is_number())
            .unwrap();
        let replacements = occupied["replacementIndices"].as_array().unwrap();
        assert_eq!(replacements.len(), 100);
        assert!(replacements.iter().all(|index| {
            let entry = &catalog[index.as_u64().unwrap() as usize];
            entry["round"].is_null() && entry["name"].is_string()
        }));
        assert!(serde_json::to_vec(&host_view).unwrap().len() < 200 * 1024);
    }

    #[test]
    fn warmup_draw_retries_without_sacrificing_the_only_final_theme() {
        let mut pack = pool_with_topics(6);
        for topic in &mut pack.topics[..4] {
            topic.favorite = true;
        }
        pack.final_config.source = FinalSource::Topics;
        pack.topics[4].questions.push(Question {
            final_hints: Some(Default::default()),
            ..question()
        });
        let history = pack.topics[5]
            .questions
            .iter()
            .map(|q| (q.id, (1, 1)))
            .collect();
        let mut game = Game::new(Board::draw(pack.clone(), history));
        let now = Instant::now();
        game.settings.warmup = WarmupSettings {
            enabled: true,
            counts: [1, 0, 0],
            topic: Some(pack.topics[4].id),
            replacement: None,
        };
        let before = serde_json::to_value(&game.board).unwrap();
        assert_eq!(
            command(&mut game, Action::Start {}, None, &[], &[], now),
            Err("FINAL_WARMUP_CONFLICT")
        );
        assert_eq!(serde_json::to_value(&game.board).unwrap(), before);
        game.settings.warmup.topic = None;
        command(&mut game, Action::Start {}, None, &[], &[], now).unwrap();
        assert_eq!(game.board.rounds[0][0].name, pack.topics[5].name);
        assert_eq!(game.board.final_bank()[0].0, pack.topics[4].name);
    }

    #[test]
    fn replacements_preserve_topic_final_prompts_but_can_use_the_last_ordinary_reserve() {
        let mut pack = pool_with_topics(4);
        pack.final_config.source = FinalSource::Topics;
        let mut game = Game::new(Board::from_pack(pack));
        let name = game.board.rounds[0][0].name.clone();
        game.board.reserve.retain(|(n, _)| *n == name);
        let cards = &mut game.board.reserve[0].1;
        let duplicate = cards[0].clone();
        cards.push(Question {
            prompt: duplicate.prompt.clone(),
            final_hints: Some(Default::default()),
            ..question()
        });
        let now = Instant::now();
        game.set_phase(Phase::Field, None, now);
        command(
            &mut game,
            Action::Choose { row: 0, column: 4 },
            None,
            &[],
            &[],
            now,
        )
        .unwrap();
        game.begin_reading(now);
        for count in [2, 1] {
            assert_eq!(game.replacements().len(), count);
            command(&mut game, Action::Replace {}, None, &[], &[], now).unwrap();
            assert_ne!(game.current().question.id, duplicate.id);
        }
        assert!(game.replacements().is_empty());
        assert_eq!(game.board.final_bank()[0].1[0].prompt, duplicate.prompt);
    }

    #[test]
    fn warmup_never_reuses_a_round_or_final_topic() {
        let settings = WarmupSettings {
            enabled: true,
            topic: None,
            counts: [3, 3, 3],
            replacement: None,
        };
        let full = Board::from_pack(pool_with_topics(4));
        assert!(!full.valid_warmup(&settings));
        for count in [5, 6, 9] {
            for _ in 0..8 {
                let mut game = Game::new(Board::from_pack(pool_with_topics(count)));
                assert_eq!(
                    game.board
                        .warmup_candidates
                        .iter()
                        .filter(|t| t.position.is_none())
                        .count(),
                    count - 4
                );
                game.board.start_warmup(&settings, true).unwrap();
                let warm = game.board.rounds[0][0].name.clone();
                let names = game
                    .topic_names()
                    .into_iter()
                    .map(str::to_owned)
                    .collect::<HashSet<_>>();
                assert!(!names.contains(&warm));
                let now = Instant::now();
                game.round = 1;
                game.participants = vec!["a".into(), "b".into()];
                game.set_phase(Phase::RoundSummary, None, now);
                assert!(game.advance(now));
                let view = game.final_round.as_ref().unwrap().view(true);
                let themes = view["themes"].as_array().unwrap();
                assert_eq!(themes.len(), 3);
                assert!(!themes.iter().any(|t| t == &warm));
                assert_eq!(
                    themes
                        .iter()
                        .filter(|t| !names.contains(t.as_str().unwrap()))
                        .count(),
                    (count - 5).min(3)
                );
            }
        }
    }

    #[test]
    fn warmup_swaps_an_occupied_topic_only_with_a_confirmed_reserve() {
        let mut pack = pool_with_topics(6);
        for topic in &mut pack.topics[..4] {
            topic.favorite = true;
        }
        pack.topics[4].double_points = true;
        pack.topics[4].single_answer = true;
        let (target, reserve, other_occupied) = (&pack.topics[0], &pack.topics[4], &pack.topics[1]);
        let now = Instant::now();
        let mut game = Game::new(Board::from_pack(pack.clone()));
        assert!(game.topic_names().contains(&target.name.as_str()));
        let mut settings = Settings {
            warmup: WarmupSettings {
                enabled: true,
                topic: Some(target.id),
                counts: [3, 3, 3],
                replacement: None,
            },
            ..Default::default()
        };
        assert!(!game.board.valid_warmup(&settings.warmup));
        settings.warmup.replacement = Some(other_occupied.id);
        assert!(!game.board.valid_warmup(&settings.warmup));
        settings.warmup.replacement = Some(reserve.id);
        let capacity = game.board.warmup_event_capacity(&settings.warmup);
        assert_eq!(capacity + 1, game.board.event_capacity());
        let invalid = Settings {
            cats: capacity + 1,
            warmup: settings.warmup.clone(),
            ..Settings::default()
        };
        assert_eq!(
            command(&mut game, Action::Settings(invalid), None, &[], &[], now),
            Err("INVALID_SETTINGS")
        );
        command(&mut game, Action::Settings(settings), None, &[], &[], now).unwrap();
        assert!(game.topic_names().contains(&target.name.as_str()));

        let mut game: Game = serde_json::from_value(serde_json::to_value(game).unwrap()).unwrap();
        game.restore_checkpoint(&pack, None, now).unwrap();
        command(&mut game, Action::Start {}, None, &[], &[], now).unwrap();
        assert_eq!(game.round_number(), 0);
        let warmup = &game.board.rounds[0][0];
        assert_eq!(warmup.name, target.name);
        assert!(
            warmup
                .cells
                .iter()
                .all(|cell| target.questions.iter().any(|q| q.id == cell.question.id))
        );
        assert!(!game.topic_names().contains(&target.name.as_str()));
        let row = game.board.rounds[1]
            .iter()
            .find(|row| row.name == reserve.name)
            .unwrap();
        assert!(row.single_answer);
        assert_eq!(
            row.cells
                .iter()
                .filter(|cell| matches!(cell.event, Some(Event::Double)))
                .count(),
            1
        );
        let ids: HashSet<_> = row.cells.iter().map(|cell| cell.question.id).collect();
        assert!(
            ids.iter()
                .all(|id| reserve.questions.iter().any(|q| q.id == *id))
        );
        let bank = game
            .board
            .reserve
            .iter()
            .find(|(name, _)| name == &reserve.name)
            .unwrap();
        assert!(bank.1.iter().all(|q| !ids.contains(&q.id)));
        assert!(
            game.board
                .final_bank()
                .iter()
                .all(|(name, _)| *name != target.name)
        );
    }

    #[test]
    fn warmup_replacement_respects_explicit_round_assignments() {
        let mut pack = Draft::new("Темы по раундам".into());
        pack.topic_mode = TopicMode::PerRound;
        pack.rounds.truncate(2);
        for (index, &round) in pack.rounds.iter().enumerate() {
            for slot in 0..pack.topics_per_round + 1 {
                let mut entry = topic(Some(round));
                entry.name = format!("Раунд {index}, тема {slot}");
                pack.topics.push(entry);
            }
        }
        let board = Board::from_pack(pack);
        let options = |i| {
            board
                .warmup_candidates
                .iter()
                .find(|candidate| candidate.position.is_some_and(|(round, _)| round == i))
                .unwrap()
        };
        let first = options(0);
        let second = options(1);
        assert_eq!(first.replacements.len(), 1);
        assert_eq!(second.replacements.len(), 1);
        let mut settings = WarmupSettings {
            enabled: true,
            topic: Some(first.id),
            counts: [1, 0, 0],
            replacement: Some(second.replacements[0]),
        };
        assert!(!board.valid_warmup(&settings));
        settings.replacement = Some(first.replacements[0]);
        assert!(board.valid_warmup(&settings));
    }

    #[test]
    fn variable_fields_reserve_one_double_and_keep_it_across_restore() {
        for size in crate::pack::QUESTION_RANGE {
            let mut pack = pool_with_topics(4);
            pack.questions_per_topic = size;
            pack.topics[0].double_points = true;
            assert!(pack.ready());
            let mut game = Game::new(Board::from_pack(pack.clone()));
            let now = Instant::now();
            let seats = ["one".to_string()];
            assert_eq!(game.board.event_capacity(), size * 4 - 1);
            game.settings.cats = size * 4 - 1;
            command(&mut game, Action::Start {}, None, &seats, &seats, now).unwrap();
            let rows = &game.board.rounds[0];
            assert!(rows.iter().all(|r| r.cells.len() == size));
            assert_eq!(
                rows.iter()
                    .flat_map(|r| &r.cells)
                    .filter(|c| matches!(c.event, Some(Event::Cat)))
                    .count(),
                size * 4 - 1
            );
            let row = rows.iter().position(|r| r.name == "Тема 0").unwrap();
            let col = rows[row]
                .cells
                .iter()
                .position(|c| matches!(c.event, Some(Event::Double)))
                .unwrap();
            game.set_phase(Phase::Field, None, now);
            for (host, player) in [(true, None), (false, None), (false, Some("one"))] {
                let view = game.view(host, player, now);
                assert!(view.get("doublePoints").is_none());
                assert!(view.get("boardPosition").is_none());
                assert!(view.get("specialIntro").is_none());
                assert!(view["question"].is_null() && view["displaySelection"].is_null());
                let cell = &view["rows"][row]["cells"][col];
                assert_eq!(cell["points"], game.value(col));
                assert!(cell.get("doublePoints").is_none());
            }
            let mut restored: Game =
                serde_json::from_value(serde_json::to_value(&game).unwrap()).unwrap();
            restored.restore_checkpoint(&pack, None, now).unwrap();
            assert!(matches!(
                restored.board.rounds[0][row].cells[col].event,
                Some(Event::Double)
            ));
            command(
                &mut game,
                Action::Choose { row, column: col },
                Some("one"),
                &seats,
                &seats,
                now,
            )
            .unwrap();
            for (host, player) in [(true, None), (false, None), (false, Some("one"))] {
                let view = game.view(host, player, now);
                assert_eq!(view["phase"], "preparing");
                assert_eq!(
                    view["boardPosition"],
                    json!({"row":row,"column":col,"count":size})
                );
                assert_eq!(view["specialIntro"]["kind"], "double");
                assert_eq!(view["specialIntro"]["points"], 2 * game.value(col));
                assert_eq!(view["doublePoints"], true);
                assert!(view["question"].is_null());
            }
            game.advance(now);
            for (host, player) in [(true, None), (false, None), (false, Some("one"))] {
                let v = game.view(host, player, now);
                assert_eq!(v["question"]["points"], 2 * game.value(col));
                assert_eq!(v["doublePoints"], true);
            }
            for (correct, penalty, mult) in [(true, false, 2), (false, true, -2), (false, false, 0)]
            {
                game.settings.penalty = penalty;
                game.speaker = Some("one".into());
                game.set_phase(Phase::Answer, None, now);
                command(
                    &mut game,
                    Action::Judge { correct },
                    None,
                    &seats,
                    &seats,
                    now,
                )
                .unwrap();
                assert_eq!(
                    game.verdict.as_ref().unwrap()["delta"],
                    mult * game.value(col)
                );
            }
        }
    }
}
