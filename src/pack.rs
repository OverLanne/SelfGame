use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use uuid::Uuid;

pub const TOPIC_RANGE: std::ops::RangeInclusive<usize> = 2..=6;
fn default_topics_per_round() -> usize {
    4
}
pub const QUESTION_RANGE: std::ops::RangeInclusive<usize> = 3..=7;
fn default_questions_per_topic() -> usize {
    5
}
pub const FINAL_RESERVE: usize = 2;

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum TopicMode {
    PerRound,
    SharedPool,
}

#[derive(Clone, Copy, Debug, Serialize, Deserialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "camelCase")]
pub enum Difficulty {
    Easy,
    Medium,
    Hard,
}

impl Difficulty {
    pub fn index(self) -> usize {
        match self {
            Self::Easy => 0,
            Self::Medium => 1,
            Self::Hard => 2,
        }
    }
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FinalMode {
    #[default]
    Classic,
    Hints,
    Blitz,
    Duel,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum FinalSource {
    #[default]
    Reserve,
    Pack,
    Topics,
}

#[derive(Clone, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FinalConfig {
    #[serde(default)]
    pub source: FinalSource,
    pub mode: FinalMode,
    #[serde(default, deserialize_with = "read_hints")]
    pub hints: [String; 3],
}

// Older packs, drafts and checkpoints contain two fields, even in classic mode.
fn read_hints<'de, D: serde::Deserializer<'de>>(d: D) -> Result<[String; 3], D::Error> {
    let mut hints = Vec::<String>::deserialize(d)?;
    if hints.len() == 2 {
        hints.push(String::new());
    }
    hints
        .try_into()
        .map_err(|_| serde::de::Error::custom("expected three hints"))
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Draft {
    #[serde(default)]
    pub final_config: FinalConfig,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_topic: Option<Topic>,
    pub id: Uuid,
    pub revision: u64,
    pub title: String,
    pub rounds: Vec<Uuid>,
    #[serde(default = "default_topics_per_round")]
    pub topics_per_round: usize,
    #[serde(default = "default_questions_per_topic")]
    pub questions_per_topic: usize,
    #[serde(default)]
    pub hidden_rounds: Vec<Uuid>,
    pub topic_mode: TopicMode,
    pub topics: Vec<Topic>,
    #[serde(default)]
    pub warmup: Warmup,
    pub cursor: Option<Uuid>,
}

#[derive(Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Warmup {
    pub enabled: bool,
    pub selected: Option<Uuid>,
    pub topics: Vec<Topic>,
}

impl Warmup {
    pub fn valid(&self, regular: &[Topic], rounds: &[Uuid]) -> bool {
        let mut ids: std::collections::HashSet<_> = rounds.iter().copied().collect();
        for topic in regular {
            ids.insert(topic.id);
            ids.extend(topic.questions.iter().map(|q| q.id));
        }
        self.topics.len() <= 100
            && self
                .selected
                .is_none_or(|id| self.topics.iter().any(|t| t.id == id))
            && self.topics.iter().all(|t| {
                ids.insert(t.id)
                    && t.quiz_count != 1
                    && t.quiz_count <= 100
                    && t.name.chars().count() <= 120
                    && t.round_id.is_none()
                    && t.round_slot.is_none()
                    && t.pool_slot.is_none()
                    && t.questions.len() <= 100
                    && t.questions.iter().all(|q| {
                        ids.insert(q.id)
                            && !q.special_final
                            && q.final_hints.is_none()
                            && q.quiz.as_ref().is_none_or(QuizAnswers::valid)
                            && q.prompt.chars().count() <= 4000
                            && q.answer.chars().count() <= 4000
                            && q.prompt_explanation.chars().count() <= 4000
                            && q.explanation.chars().count() <= 4000
                            && q.text_styles.valid(q)
                    })
            })
    }

    fn progress(&self) -> Progress {
        let mut progress = Progress {
            ready: 0,
            required: 0,
        };
        if self.enabled {
            progress.add_group(
                self.topics
                    .iter()
                    .filter(|t| !t.hidden && self.selected.is_none_or(|id| t.id == id)),
                [3, 3, 3],
                1,
            );
        }
        progress
    }

    pub fn ready(&self) -> bool {
        let progress = self.progress();
        progress.ready == progress.required
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Topic {
    pub id: Uuid,
    pub round_id: Option<Uuid>,
    #[serde(default)]
    pub hidden: bool,
    #[serde(default)]
    pub single_answer: bool,
    #[serde(default)]
    pub double_points: bool,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub exclude_from_rounds: bool,
    #[serde(default)]
    pub quiz_count: usize,
    #[serde(default)]
    pub round_slot: Option<usize>,
    #[serde(default)]
    pub pool_slot: Option<usize>,
    pub name: String,
    pub questions: Vec<Question>,
}

#[derive(Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MediaClip {
    #[serde(default)]
    pub start_ms: u64,
    pub end_ms: Option<u64>,
}

impl MediaClip {
    pub fn valid(self) -> bool {
        const LIMIT: u64 = 24 * 60 * 60 * 1000;
        self.start_ms < LIMIT
            && self
                .end_ms
                .is_none_or(|end| end > self.start_ms && end <= LIMIT)
    }
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Question {
    #[serde(default)]
    pub single_answer: bool,
    #[serde(default)]
    pub special_final: bool,
    // Only dedicated final cards own hints, even when all three fields are empty.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub final_hints: Option<[String; 3]>,
    pub id: Uuid,
    pub difficulty: Difficulty,
    #[serde(default)]
    pub slot: Option<usize>,
    pub prompt: String,
    pub answer: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub prompt_explanation: String,
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub explanation: String,
    #[serde(default, skip_serializing_if = "QuestionTextStyles::is_empty")]
    pub text_styles: QuestionTextStyles,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub quiz: Option<QuizAnswers>,
    #[serde(default)]
    pub prompt_photo: Option<String>,
    #[serde(default)]
    pub answer_photo: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_mime: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cutoff_ms: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub prompt_clip: Option<MediaClip>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub answer_clip: Option<MediaClip>,
}

#[derive(Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TextStyle {
    Bold,
    Italic,
    Code,
    Underline,
    Strike,
}

#[derive(Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextSpan {
    // DOM textarea selections use UTF-16 code units.
    start: usize,
    end: usize,
    styles: Vec<TextStyle>,
}

#[derive(Clone, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields, default)]
pub struct QuestionTextStyles {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub prompt: Vec<TextSpan>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub answer: Vec<TextSpan>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub prompt_explanation: Vec<TextSpan>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub explanation: Vec<TextSpan>,
}

impl QuestionTextStyles {
    fn is_empty(&self) -> bool {
        self.prompt.is_empty()
            && self.answer.is_empty()
            && self.prompt_explanation.is_empty()
            && self.explanation.is_empty()
    }

    pub fn valid(&self, question: &Question) -> bool {
        [
            (&self.prompt, &question.prompt),
            (&self.answer, &question.answer),
            (&self.prompt_explanation, &question.prompt_explanation),
            (&self.explanation, &question.explanation),
        ]
        .into_iter()
        .all(|(spans, text)| {
            if spans.is_empty() {
                return true;
            }
            let units: Vec<_> = text.encode_utf16().collect();
            let boundary = |i| units.get(i).is_none_or(|n| !(0xdc00..=0xdfff).contains(n));
            let mut end = 0;
            spans.iter().all(|span| {
                let valid = end <= span.start
                    && span.start < span.end
                    && span.end <= units.len()
                    && boundary(span.start)
                    && boundary(span.end)
                    && (1..=5).contains(&span.styles.len())
                    && span
                        .styles
                        .iter()
                        .enumerate()
                        .all(|(i, style)| !span.styles[..i].contains(style));
                end = span.end;
                valid
            })
        })
    }

    pub fn visible(&self, prompt: bool, answer: bool, explanation: bool) -> serde_json::Value {
        let mut fields = serde_json::Map::new();
        for (name, visible, spans) in [
            ("prompt", prompt, &self.prompt),
            ("promptExplanation", prompt, &self.prompt_explanation),
            ("answer", answer, &self.answer),
            ("explanation", explanation, &self.explanation),
        ] {
            if visible && !spans.is_empty() {
                fields.insert(name.into(), serde_json::json!(spans));
            }
        }
        serde_json::Value::Object(fields)
    }
}

#[derive(Clone, Serialize, Deserialize)]
pub struct QuizAnswers {
    pub options: Vec<String>,
    pub correct: Option<usize>,
}

impl QuizAnswers {
    pub fn valid(&self) -> bool {
        self.options.len() <= 100
            && self.options.iter().all(|s| s.chars().count() <= 4000)
            && self.correct.is_none_or(|i| i < self.options.len())
    }

    pub fn solution(&self) -> Option<&str> {
        self.options.get(self.correct?).map(|s| s.trim())
    }
}

impl Question {
    pub fn clip(&self, answer: bool) -> MediaClip {
        if answer {
            self.answer_clip.unwrap_or(MediaClip {
                start_ms: if self.prompt_photo == self.answer_photo {
                    self.cutoff_ms.unwrap_or(0)
                } else {
                    0
                },
                end_ms: None,
            })
        } else {
            self.prompt_clip.unwrap_or(MediaClip {
                start_ms: 0,
                end_ms: self.cutoff_ms,
            })
        }
    }

    pub fn migrate_cutoff(&mut self) {
        if self.cutoff_ms.is_some() {
            self.prompt_clip = Some(self.clip(false));
            if self.answer_photo.is_some() && self.answer_photo == self.prompt_photo {
                self.answer_clip = Some(self.clip(true));
            }
            self.cutoff_ms = None;
        }
    }

    pub fn ready_for(&self, count: usize) -> bool {
        !self.prompt.trim().is_empty()
            && !self.answer.trim().is_empty()
            && (self.final_hints.is_some()
                || count == 0
                || self.quiz.as_ref().is_some_and(|quiz| {
                    quiz.options.len() == count
                        && quiz.solution() == Some(self.answer.trim())
                        && quiz.options.iter().all(|s| !s.trim().is_empty())
                        && quiz
                            .options
                            .iter()
                            .map(|s| s.trim().to_lowercase())
                            .collect::<std::collections::HashSet<_>>()
                            .len()
                            == count
                }))
    }
}

#[derive(Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Progress {
    pub ready: usize,
    pub required: usize,
}

pub fn field_quota(index: usize, rounds: usize, size: usize) -> [usize; 3] {
    let position = index * 3;
    let last = rounds - 1;
    let major = size.div_ceil(2);
    if position < last {
        [major, size - major, 0]
    } else if position > last * 2 {
        [0, size - major, major]
    } else {
        // Keep each quota monotone when a pack grows by one question.
        let easy = 1 + usize::from(size >= 7);
        let hard = 1 + usize::from(size >= 6);
        [easy, size - easy - hard, hard]
    }
}

fn bank_quota(mut quota: [usize; 3]) -> [usize; 3] {
    quota[2] += FINAL_RESERVE;
    quota
}

impl Draft {
    pub fn timed_photo_ids(&self) -> HashSet<&str> {
        self.topics
            .iter()
            .chain(&self.warmup.topics)
            .chain(&self.final_topic)
            .flat_map(|topic| &topic.questions)
            .flat_map(|q| {
                [
                    (q.clip(false) != Default::default())
                        .then_some(q.prompt_photo.as_deref())
                        .flatten(),
                    (q.clip(true) != Default::default())
                        .then_some(q.answer_photo.as_deref())
                        .flatten(),
                ]
            })
            .flatten()
            .collect()
    }

    pub fn photo_ids(&self) -> std::collections::HashSet<&str> {
        self.topics
            .iter()
            .chain(&self.warmup.topics)
            .chain(&self.final_topic)
            .flat_map(|topic| &topic.questions)
            .flat_map(|question| {
                [
                    question.prompt_photo.as_deref(),
                    question.answer_photo.as_deref(),
                ]
            })
            .flatten()
            .collect()
    }

    pub fn new(title: String) -> Self {
        Self {
            id: Uuid::new_v4(),
            revision: 0,
            final_config: Default::default(),
            final_topic: None,
            title,
            hidden_rounds: Vec::new(),
            topics_per_round: default_topics_per_round(),
            questions_per_topic: default_questions_per_topic(),
            rounds: (0..3).map(|_| Uuid::new_v4()).collect(),
            topic_mode: TopicMode::PerRound,
            topics: Vec::new(),
            warmup: Warmup::default(),
            cursor: None,
        }
    }

    pub fn active_topics(&self) -> impl Iterator<Item = &Topic> {
        self.topics.iter().filter(|t| {
            !t.hidden
                && !t
                    .round_id
                    .is_some_and(|id| self.hidden_rounds.contains(&id))
                && (self.topic_mode == TopicMode::SharedPool || t.round_id.is_some())
        })
    }

    pub fn favorites_fit(&self) -> bool {
        self.topic_mode != TopicMode::SharedPool
            || self.active_topics().filter(|topic| topic.favorite).count()
                <= self.rounds.len() * self.topics_per_round
    }

    pub fn pool_quota(&self) -> [usize; 3] {
        let mut max = [0; 3];
        for round in 0..self.rounds.len() {
            for (index, count) in field_quota(round, self.rounds.len(), self.questions_per_topic)
                .into_iter()
                .enumerate()
            {
                max[index] = max[index].max(count);
            }
        }
        bank_quota(max)
    }

    pub fn quota(&self, round: usize) -> [usize; 3] {
        bank_quota(field_quota(
            round,
            self.rounds.len(),
            self.questions_per_topic,
        ))
    }

    pub fn progress(&self) -> Progress {
        let mut progress = Progress {
            ready: 0,
            required: 0,
        };
        if self.topic_mode == TopicMode::SharedPool {
            progress.add_group(
                self.active_topics(),
                self.pool_quota(),
                self.rounds.len() * self.topics_per_round,
            );
        } else {
            for (index, round) in self.rounds.iter().enumerate() {
                progress.add_group(
                    self.active_topics()
                        .filter(|topic| topic.round_id == Some(*round)),
                    self.quota(index),
                    self.topics_per_round,
                );
            }
        }
        progress
    }

    pub fn ready(&self) -> bool {
        self.ready_with_progress(&self.progress(), self.themes_ready())
    }

    pub fn ready_with_progress(&self, progress: &Progress, themes_ready: bool) -> bool {
        !self.title.trim().is_empty() && themes_ready && progress.ready == progress.required
    }

    /// A draft can supply a complete game even when some extra topics are unfinished.
    /// Keep every eligible topic for the draw and the reserve.
    pub fn playable_topics(&self) -> Option<HashSet<Uuid>> {
        if self.title.trim().is_empty() {
            return None;
        }
        let pool = self.pool_quota();
        let quotas: Vec<_> = (0..self.rounds.len()).map(|i| self.quota(i)).collect();
        let mut eligible = HashSet::new();
        for topic in self.active_topics() {
            let quota = match self.topic_mode {
                TopicMode::SharedPool => pool,
                TopicMode::PerRound => {
                    let index = self
                        .rounds
                        .iter()
                        .position(|id| Some(*id) == topic.round_id)?;
                    quotas[index]
                }
            };
            if !topic.name.trim().is_empty()
                && topic
                    .complete_counts()
                    .into_iter()
                    .zip(quota)
                    .all(|(have, need)| have >= need)
            {
                eligible.insert(topic.id);
            }
        }
        self.groups_ready(|t| eligible.contains(&t.id))
            .then_some(eligible)
    }

    pub fn themes_ready(&self) -> bool {
        self.groups_ready(|_| true)
    }

    pub fn game_copy(mut self) -> Option<Self> {
        let playable = self.playable_topics()?;
        self.topics.retain(|topic| playable.contains(&topic.id));
        self.warmup
            .topics
            .retain(|topic| !topic.hidden && !topic.name.trim().is_empty());
        for topic in self
            .topics
            .iter_mut()
            .chain(&mut self.warmup.topics)
            .chain(&mut self.final_topic)
        {
            topic
                .questions
                .retain(|question| question.ready_for(topic.quiz_count));
        }
        self.warmup
            .topics
            .retain(|topic| !topic.questions.is_empty());
        self.warmup.selected = self
            .warmup
            .selected
            .filter(|id| self.warmup.topics.iter().any(|topic| topic.id == *id));
        self.cursor = self.cursor.filter(|id| {
            self.topics
                .iter()
                .chain(&self.warmup.topics)
                .chain(&self.final_topic)
                .any(|topic| topic.questions.iter().any(|question| question.id == *id))
        });
        Some(self)
    }

    fn groups_ready(&self, include: impl Fn(&Topic) -> bool) -> bool {
        fn complete<'a>(topics: impl Iterator<Item = &'a Topic>, minimum: usize) -> bool {
            let mut names = std::collections::HashSet::new();
            topics
                .map(|topic| topic.name.trim().to_lowercase())
                .all(|name| !name.is_empty() && names.insert(name))
                && names.len() >= minimum
        }
        if self.topic_mode == TopicMode::SharedPool {
            let capacity = self.rounds.len() * self.topics_per_round;
            let included = || self.active_topics().filter(|t| include(t));
            included().filter(|t| t.favorite).count() <= capacity
                && included().filter(|t| !t.exclude_from_rounds).count() >= capacity
                && complete(included(), capacity)
        } else {
            self.rounds.iter().all(|round| {
                complete(
                    self.active_topics()
                        .filter(|topic| topic.round_id == Some(*round) && include(topic)),
                    self.topics_per_round,
                )
            })
        }
    }
}

impl Topic {
    fn complete_counts(&self) -> [usize; 3] {
        let mut complete = [0; 3];
        for question in &self.questions {
            if question.final_hints.is_none() && question.ready_for(self.quiz_count) {
                complete[question.difficulty.index()] += 1;
            }
        }
        complete
    }
}

impl Progress {
    fn add_group<'a>(
        &mut self,
        topics: impl Iterator<Item = &'a Topic>,
        quota: [usize; 3],
        minimum: usize,
    ) {
        let mut count = 0;
        for topic in topics {
            count += 1;
            if topic.name.trim().is_empty() {
                continue;
            }
            self.ready += quota
                .iter()
                .zip(topic.complete_counts())
                .map(|(required, ready)| ready.min(*required))
                .sum::<usize>();
        }
        self.required += count.max(minimum) * quota.iter().sum::<usize>();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn field_sizes_preserve_existing_difficulty_slots() {
        for rounds in 1..=20 {
            for index in 0..rounds {
                let mut last = [0; 3];
                for size in QUESTION_RANGE {
                    let quota = field_quota(index, rounds, size);
                    assert_eq!(quota.iter().sum::<usize>(), size);
                    assert!(quota.into_iter().zip(last).all(|(n, old)| n >= old));
                    last = quota;
                }
            }
        }
    }

    #[test]
    fn standard_pack_includes_final_reserve() {
        let mut draft = Draft::new("Пак".into());
        assert_eq!(field_quota(0, 3, 5), [3, 2, 0]);
        assert_eq!(field_quota(1, 3, 5), [1, 3, 1]);
        assert_eq!(field_quota(2, 3, 5), [0, 2, 3]);
        assert_eq!(field_quota(0, 1, 5), [1, 3, 1]);
        assert_eq!(
            draft.progress(),
            Progress {
                ready: 0,
                required: 84
            }
        );
        draft.topic_mode = TopicMode::SharedPool;
        assert_eq!(draft.pool_quota(), [3, 3, 5]);
        assert_eq!(
            draft.progress(),
            Progress {
                ready: 0,
                required: 132
            }
        );
    }
}
