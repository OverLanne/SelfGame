use crate::final_round::FinalRound;
use crate::pack::{Difficulty, Draft, Question, TopicMode, field_quota};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use uuid::Uuid;

struct Cell {
    question: Question,
    used: bool,
    event: Option<Event>,
}
struct Row {
    name: String,
    cells: Vec<Cell>,
}

pub struct Board {
    rounds: Vec<Vec<Row>>,
    reserve: Vec<(String, Vec<Question>)>,
}

impl Board {
    pub fn from_pack(pack: Draft) -> Self {
        let round_count = pack.rounds.len();
        let mut topics = pack.topics;
        topics.sort_by_cached_key(|_| Uuid::new_v4());
        let mut rounds = Vec::with_capacity(round_count);
        let mut reserve = Vec::new();
        for (index, round) in pack.rounds.into_iter().enumerate() {
            let mut rows = Vec::new();
            for _ in 0..4 {
                let position = topics
                    .iter()
                    .position(|topic| {
                        pack.topic_mode == TopicMode::SharedPool || topic.round_id == Some(round)
                    })
                    .expect("validated topic quota");
                let mut topic = topics.remove(position);
                topic
                    .questions
                    .retain(|q| !q.prompt.trim().is_empty() && !q.answer.trim().is_empty());
                topic.questions.sort_by_cached_key(|_| Uuid::new_v4());
                let mut cells = Vec::new();
                for (difficulty, count) in [Difficulty::Easy, Difficulty::Medium, Difficulty::Hard]
                    .into_iter()
                    .zip(field_quota(index, round_count))
                {
                    for _ in 0..count {
                        let position = topic
                            .questions
                            .iter()
                            .position(|q| q.difficulty == difficulty)
                            .expect("validated question quota");
                        cells.push(Cell {
                            question: topic.questions.remove(position),
                            used: false,
                            event: None,
                        });
                    }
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
                    name: topic.name,
                    cells,
                });
            }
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
                            .filter(|q| {
                                q.difficulty == Difficulty::Hard
                                    && !q.prompt.trim().is_empty()
                                    && !q.answer.trim().is_empty()
                            })
                            .collect(),
                    )
                }),
        );
        Self { rounds, reserve }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Lobby,
    Round,
    Themes,
    Building,
    Waiting,
    Field,
    Cat,
    Auction,
    Reading,
    Buzz,
    Answer,
    Review,
    RoundComplete,
    RoundSummary,
    Final,
    Finished,
}

#[derive(Clone, Copy)]
enum Event {
    Cat,
    Auction,
}

#[derive(Deserialize, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    read: u64,
    buzz: u64,
    answer: u64,
    cats: usize,
    auctions: usize,
    penalty: bool,
    #[serde(default)]
    autoplay: bool,
    first: Option<String>,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            read: 8,
            buzz: 10,
            answer: 10,
            cats: 0,
            auctions: 0,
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
    #[serde(rename = "final.answer")]
    FinalAnswer { answer: Option<String> },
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

impl Command {
    pub fn cat_recipient(&self) -> Option<&str> {
        match &self.action {
            Action::Assign { player } => Some(player),
            _ => None,
        }
    }
}

struct Race {
    id: Uuid,
    start: Instant,
    entries: Vec<(String, u128)>,
    locked: HashSet<String>,
    eligible: Vec<String>,
    closed: bool,
}

#[derive(Default, Serialize)]
#[serde(rename_all = "camelCase")]
struct ScoreProgress {
    peak: i64,
    last_delta: i64,
}

pub struct Game {
    board: Board,
    phase: Phase,
    phase_id: Uuid,
    deadline: Option<Instant>,
    round: usize,
    selection: (usize, usize),
    chooser: Option<String>,
    speaker: Option<String>,
    scores: HashMap<String, i64>,
    score_progress: HashMap<String, ScoreProgress>,
    attempted: HashSet<String>,
    race: Option<Race>,
    settings: Settings,
    paused_at: Option<Instant>,
    exclusive: Option<String>,
    cat_nominee: Option<String>,
    top_bid: Option<(String, i64)>,
    auction_limits: HashMap<String, i64>,
    public_answer: bool,
    start_review: bool,
    round_start_scores: HashMap<String, i64>,
    verdict: Option<Value>,
    bids: Vec<(String, i64)>,
    journal: Vec<Value>,
    final_round: Option<FinalRound>,
    final_scores: HashMap<String, i64>,
    participants: Vec<String>,
}

impl Game {
    pub fn new(board: Board) -> Self {
        Self {
            board,
            phase: Phase::Lobby,
            phase_id: Uuid::new_v4(),
            deadline: None,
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
            top_bid: None,
            auction_limits: HashMap::new(),
            public_answer: false,
            start_review: false,
            round_start_scores: HashMap::new(),
            verdict: None,
            bids: Vec::new(),
            journal: Vec::new(),
            final_round: None,
            final_scores: HashMap::new(),
            participants: Vec::new(),
        }
    }

    fn change_score(&mut self, player: &str, delta: i64) {
        let score = self.scores.entry(player.to_owned()).or_default();
        *score += delta;
        if delta != 0 {
            let progress = self.score_progress.entry(player.to_owned()).or_default();
            progress.peak = progress.peak.max(*score);
            progress.last_delta = delta;
        }
    }

    fn set_phase(&mut self, phase: Phase, duration_ms: Option<u64>, now: Instant) {
        self.phase = phase;
        self.phase_id = Uuid::new_v4();
        self.deadline = duration_ms.map(|ms| now + Duration::from_millis(ms));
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

    fn current(&self) -> &Cell {
        &self.board.rounds[self.round][self.selection.0].cells[self.selection.1]
    }

    fn value(&self, column: usize) -> i64 {
        ((column + 1) * (self.round + 1) * 100) as i64
    }

    pub fn view(&self, host: bool, player: Option<&str>, now: Instant) -> Value {
        let phase = match self.phase {
            Phase::Lobby => "lobby",
            Phase::Round => "round",
            Phase::Themes => "themes",
            Phase::Building => "building",
            Phase::Waiting => "waiting",
            Phase::Field => "field",
            Phase::Cat => "cat",
            Phase::Auction => "auction",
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
                    json!({"used":cell.used,"points":self.value(index)})).collect::<Vec<_>>()
            })).collect::<Vec<_>>()
        });
        let question = visible.then(|| {
            json!({
                "prompt": self.current().question.prompt,
                "topic":self.board.rounds[self.round][self.selection.0].name,
                "answer": (host || self.public_answer).then(|| &self.current().question.answer),
                "points": self.top_bid.as_ref().map_or_else(|| self.value(self.selection.1), |(_, value)| *value),
            "promptPhoto": (host || player.is_some() || self.current().question.prompt_mime.as_deref().is_none_or(crate::assets::is_picture)).then(|| self.current().question.prompt_photo.as_deref()).flatten(),
            "promptMime": self.current().question.prompt_mime,
            "cutoffMs": self.current().question.cutoff_ms,
            "answerMime": (host || self.public_answer).then(|| self.current().question.answer_mime.as_deref()).flatten(),
            "answerPhoto": (host || self.public_answer && (player.is_some() || self.current().question.answer_mime.as_deref().is_none_or(crate::assets::is_picture))).then(|| self.current().question.answer_photo.as_deref()).flatten(),
            })
        });
        let race = self.race.as_ref();
        let event = matches!(self.phase, Phase::Cat | Phase::Auction).then(|| json!({
            "topic": self.board.rounds[self.round][self.selection.0].name,
            "points": self.value(self.selection.1), "top": self.top_bid, "bids":self.bids,
            "canBid": self.phase == Phase::Auction && player.is_some_and(|id| self.top_bid.as_ref().is_none_or(|(leader,_)| leader != id)),
            "bidLimit": player.and_then(|id| self.auction_limits.get(id)),
            "nominee": (self.phase == Phase::Cat).then_some(self.cat_nominee.as_deref()).flatten(),
            "canAssign": self.phase == Phase::Cat && (host || (player.is_some() && player == self.chooser.as_deref() && self.cat_nominee.is_none()))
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
        let signal_order = if host {
            race.map(|race| &race.entries)
        } else {
            None
        };
        json!({
            "phase":phase,"phaseId":self.phase_id,"remainingMs":self.deadline.map(|end| end.saturating_duration_since(self.paused_at.unwrap_or(now)).as_millis()),
            "settings":self.settings,"event":event,"paused":self.paused_at.is_some(),"startReview":self.start_review,
            "journalCount":host.then_some(self.journal.len()), "publicAnswer":self.public_answer,
            "finalRound":(self.phase == Phase::Final).then(|| self.final_round.as_ref().unwrap().view(host, player.is_some())),
            "finalScores":(self.phase == Phase::Finished).then_some(&self.final_scores),
            "round":self.round+1,"rounds":self.board.rounds.len(),"rows":rows,"question":question,
            "roundTopics": self.board.rounds[self.round].len(),
            "roundQuestions": self.board.rounds[self.round].iter().map(|row| row.cells.len()).sum::<usize>(),
            "played":self.board.rounds[self.round].iter().flat_map(|row| &row.cells).filter(|cell| cell.used).count(),
            "verdict":self.verdict,"roundChanges":matches!(self.phase, Phase::RoundComplete | Phase::RoundSummary).then(||
                self.participants.iter().map(|id| (id, self.scores.get(id).copied().unwrap_or(0)-self.round_start_scores.get(id).copied().unwrap_or(0))).collect::<HashMap<_,_>>()),
            "chooser":self.chooser,"speaker":self.speaker,"scores":self.scores,
            "roundScoreProgress":(self.phase == Phase::RoundSummary).then_some(&self.score_progress),
            "canChoose":self.phase == Phase::Field && (host || player.is_some_and(|id| Some(id) == self.chooser.as_deref())),
            "canBuzz":self.phase == Phase::Buzz && player.is_some_and(|id| !self.attempted.contains(id)),
            "signalOrder":signal_order,"signalWindow":race.map(|race| race.id),"signalMissing":signal_missing
        })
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
        self.advance(now) || changed
    }

    fn advance(&mut self, now: Instant) -> bool {
        match self.phase {
            Phase::Round => self.set_phase(Phase::Themes, Some(3000), now),
            Phase::Themes => self.set_phase(Phase::Building, Some(900), now),
            Phase::Building => self.set_phase(Phase::Waiting, Some(1500), now),
            Phase::Waiting => self.set_phase(Phase::Field, None, now),
            Phase::Auction => {
                self.exclusive = self.top_bid.as_ref().map(|(id, _)| id.clone());
                self.begin_reading(now);
            }
            Phase::Reading if self.exclusive.is_some() => {
                self.speaker = self.exclusive.clone();
                self.set_phase(Phase::Answer, Some(self.settings.answer * 1000), now);
            }
            Phase::Reading => self.set_phase(Phase::Buzz, Some(self.settings.buzz * 1000), now),
            Phase::Buzz => self.set_phase(Phase::Review, None, now),
            Phase::Answer => self.deadline = None,
            Phase::Review => {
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
                    let final_round = FinalRound::new(
                        std::mem::take(&mut self.board.reserve),
                        self.participants.clone(),
                        &self.scores,
                    );
                    self.set_phase(Phase::Final, None, now);
                    self.phase_id = final_round.id();
                    self.final_round = Some(final_round);
                } else {
                    self.round += 1;
                    self.round_start_scores = self.scores.clone();
                    self.set_phase(Phase::Round, Some(2000), now);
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
        has_multiple_online: bool,
        now: Instant,
    ) -> Result<bool, &'static str> {
        if matches!(command.action, Action::Pause {})
            && host
            && self.phase_id == command.phase_id
            && !matches!(self.phase, Phase::Lobby | Phase::Finished)
        {
            if let Some(paused) = self.paused_at.take() {
                self.deadline = self
                    .deadline
                    .map(|end| end + now.saturating_duration_since(paused));
            } else {
                self.paused_at = Some(now);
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
                    if !players.contains(player)
                        || *delta == 0
                        || !(-100000..=100000).contains(delta)
                        || reason.is_empty()
                        || reason.chars().count() > 120
                    {
                        return Err("INVALID_ADJUSTMENT");
                    }
                    self.change_score(player, *delta);
                    self.journal.push(
                        json!({"player":player,"delta":delta,"reason":reason,"round":self.round+1}),
                    );
                    return Ok(true);
                }
                Action::Skip {} if self.paused_at.is_some() && self.phase == Phase::Reading => {
                    self.paused_at = None;
                    self.set_phase(Phase::Review, None, now);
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
                        || !players.contains(from)
                        || !players.contains(to)
                        || !(1..=100000).contains(amount)
                        || reason.is_empty()
                        || reason.chars().count() > 120
                    {
                        return Err("INVALID_ADJUSTMENT");
                    }
                    self.change_score(from, -*amount);
                    self.change_score(to, *amount);
                    self.journal.extend([
                        json!({"player":from,"delta":-amount,"reason":reason,"round":self.round+1}),
                        json!({"player":to,"delta":amount,"reason":reason,"round":self.round+1}),
                    ]);
                    return Ok(true);
                }
                Action::Transfer { player } if self.phase == Phase::Field => {
                    if !players.contains(player) {
                        return Err("INVALID_RECIPIENT");
                    }
                    let from = self.chooser.replace(player.clone());
                    self.journal.push(json!({"player":player,"from":from,"delta":0,"reason":"Передача хода","round":self.round+1}));
                    return Ok(true);
                }
                Action::Finish {} => {
                    self.paused_at = None;
                    self.race = None;
                    self.set_phase(Phase::Finished, None, now);
                    return Ok(true);
                }
                _ => (),
            }
        }
        if self.paused_at.is_some() {
            return Err("PAUSED");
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
            Action::Exclude { index } if self.phase == Phase::Final => {
                self.final_round.as_mut().unwrap().exclude(player, index)?;
            }
            Action::FinalBet { amount } if self.phase == Phase::Final => {
                self.final_round
                    .as_mut()
                    .unwrap()
                    .bet(player, amount, &self.scores)?;
            }
            Action::FinalAnswer { answer } if self.phase == Phase::Final => {
                self.final_round.as_mut().unwrap().answer(player, answer)?;
            }
            Action::FinalNext {} if host && self.phase == Phase::Final => {
                if self.final_round.as_mut().unwrap().next()? {
                    self.set_phase(Phase::Finished, None, now);
                }
            }
            Action::FinalJudge { correct } if host && self.phase == Phase::Final => {
                let (player, delta) = self.final_round.as_mut().unwrap().judge(correct)?;
                self.change_score(&player, delta);
                self.final_scores.insert(player.clone(), delta);
                self.journal
                    .push(json!({"player":player,"delta":delta,"reason":"Финальный вопрос"}));
            }
            Action::Start {} if host && self.phase == Phase::Lobby && !players.is_empty() => {
                self.participants = players.to_vec();
                self.chooser = self
                    .settings
                    .first
                    .clone()
                    .filter(|id| players.contains(id))
                    .or_else(|| players.iter().min_by_key(|_| Uuid::new_v4()).cloned());
                let mut positions = self
                    .board
                    .rounds
                    .iter_mut()
                    .flatten()
                    .flat_map(|row| &mut row.cells)
                    .collect::<Vec<_>>();
                positions.sort_by_cached_key(|_| Uuid::new_v4());
                for (i, cell) in positions.into_iter().enumerate() {
                    cell.event = if i < self.settings.cats {
                        Some(Event::Cat)
                    } else if i < self.settings.cats + self.settings.auctions {
                        Some(Event::Auction)
                    } else {
                        None
                    };
                }
                self.start_review = false;
                self.set_phase(Phase::Round, Some(2000), now);
            }
            Action::RoomReview { open } if host && self.phase == Phase::Lobby => {
                self.start_review = open;
            }
            Action::Settings(settings) if host && self.phase == Phase::Lobby => {
                if [settings.read, settings.buzz, settings.answer]
                    .into_iter()
                    .any(|seconds| !(1..=120).contains(&seconds))
                    || settings.cats.saturating_add(settings.auctions)
                        > self.board.rounds.len() * 20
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
                if !players.contains(&target) || Some(&target) == self.chooser.as_ref() {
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
                let nominal = self.value(self.selection.1);
                let limit = *self.auction_limits.get(id).ok_or("INVALID_BID")?;
                if amount < nominal
                    || amount > limit
                    || self
                        .top_bid
                        .as_ref()
                        .is_some_and(|(leader, bid)| leader == id || amount <= *bid)
                {
                    return Err("INVALID_BID");
                }
                self.top_bid = Some((id.to_owned(), amount));
                if self.bids.len() == 64 {
                    self.bids.remove(0);
                }
                self.bids.push((id.to_owned(), amount));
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
                            | Phase::Review
                            | Phase::RoundComplete
                            | Phase::RoundSummary
                    ) =>
            {
                self.advance(now);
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
                let event = cell.event;
                self.selection = (row, column);
                self.speaker = None;
                self.exclusive = None;
                self.cat_nominee = None;
                self.top_bid = None;
                self.bids.clear();
                self.verdict = None;
                self.public_answer = false;
                self.attempted.clear();
                match event {
                    Some(Event::Cat) if has_multiple_online => {
                        self.set_phase(Phase::Cat, None, now)
                    }
                    Some(Event::Auction) => {
                        let nominal = self.value(column);
                        self.auction_limits = players
                            .iter()
                            .map(|id| {
                                (
                                    id.clone(),
                                    nominal.max(self.scores.get(id).copied().unwrap_or(0)),
                                )
                            })
                            .collect();
                        self.set_phase(Phase::Auction, Some(self.settings.buzz * 1000), now)
                    }
                    _ => self.begin_reading(now),
                }
            }
            Action::Buzz {} if self.phase == Phase::Buzz => {
                let id = player.unwrap();
                if self.attempted.contains(id) {
                    return Err("ALREADY_ANSWERED");
                }
                self.race = Some(Race {
                    id: self.phase_id,
                    start: now,
                    entries: vec![(id.to_owned(), 0)],
                    locked: HashSet::from([id.to_owned()]),
                    eligible: players
                        .iter()
                        .filter(|player| !self.attempted.contains(*player))
                        .cloned()
                        .collect(),
                    closed: players.len() == 1,
                });
                self.speaker = Some(id.to_owned());
                self.verdict = None;
                self.set_phase(Phase::Answer, Some(self.settings.answer * 1000), now);
            }
            Action::Publish {} if host && self.phase == Phase::Review => {
                self.public_answer = true;
            }
            Action::Skip {}
                if host
                    && matches!(
                        self.phase,
                        Phase::Reading | Phase::Buzz | Phase::Answer | Phase::Auction | Phase::Cat
                    ) =>
            {
                self.set_phase(Phase::Review, None, now);
            }
            Action::Judge { correct } if host && self.phase == Phase::Answer => {
                let speaker = self.speaker.clone().unwrap();
                let points = self
                    .top_bid
                    .as_ref()
                    .map_or_else(|| self.value(self.selection.1), |(_, amount)| *amount);
                let delta = if correct {
                    points
                } else if self.settings.penalty {
                    -points
                } else {
                    0
                };
                self.change_score(&speaker, delta);
                self.journal.push(json!({"player":speaker,"delta":delta,"reason":if correct {"Верный ответ"} else {"Неверный ответ"},"round":self.round+1}));
                self.verdict = Some(json!({"player":speaker,"correct":correct,"delta":delta}));
                self.attempted.insert(speaker.clone());
                if correct {
                    self.chooser = Some(speaker);
                }
                if correct || self.exclusive.is_some() || self.attempted.len() == players.len() {
                    self.set_phase(Phase::Review, None, now);
                } else {
                    self.race = None;
                    self.speaker = None;
                    self.set_phase(Phase::Buzz, Some(self.settings.buzz * 1000), now);
                }
            }
            _ => return Err("COMMAND_UNAVAILABLE"),
        }
        if self.phase == Phase::Final {
            self.phase_id = self.final_round.as_ref().unwrap().id();
        }
        Ok(true)
    }

    pub fn allows_photo(&self, id: &str, host: bool, player: bool) -> bool {
        if self.phase == Phase::Final {
            return self
                .final_round
                .as_ref()
                .is_some_and(|round| round.allows_photo(id, host, player));
        }
        if !matches!(
            self.phase,
            Phase::Reading | Phase::Buzz | Phase::Answer | Phase::Review
        ) {
            return false;
        }
        let question = &self.current().question;
        (question.prompt_photo.as_deref() == Some(id)
            && (host
                || player
                || question
                    .prompt_mime
                    .as_deref()
                    .is_none_or(crate::assets::is_picture)))
            || (question.answer_photo.as_deref() == Some(id)
                && (host
                    || self.public_answer
                        && (player
                            || question
                                .answer_mime
                                .as_deref()
                                .is_none_or(crate::assets::is_picture))))
    }

    pub fn pause_if_recipient_offline(
        &mut self,
        now: Instant,
        is_online: impl FnOnce(&str) -> bool,
    ) {
        if self.phase == Phase::Reading
            && self.exclusive.as_deref().is_some_and(|id| !is_online(id))
        {
            self.pause_for_host_disconnect(now);
        }
    }

    pub fn pause_for_host_disconnect(&mut self, now: Instant) -> bool {
        if self.paused_at.is_some() || matches!(self.phase, Phase::Lobby | Phase::Finished) {
            return false;
        }
        self.paused_at = Some(now);
        true
    }

    pub fn journal(&self) -> &[Value] {
        &self.journal
    }

    pub fn topic_names(&self) -> Vec<&str> {
        self.board
            .rounds
            .iter()
            .flatten()
            .map(|row| row.name.as_str())
            .collect()
    }

    pub fn finished(&self) -> bool {
        self.phase == Phase::Finished
    }

    pub fn accepting_players(&self) -> bool {
        self.phase == Phase::Lobby
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_summary_tracks_peak_and_last_change_across_rounds() {
        let now = Instant::now();
        let mut game = Game::new(Board {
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
}
