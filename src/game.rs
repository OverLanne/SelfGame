use crate::pack::{Difficulty, Draft, Question, TopicMode, field_quota};
use serde::Deserialize;
use serde_json::{Value, json};
use std::{
    collections::{HashMap, HashSet},
    time::{Duration, Instant},
};
use uuid::Uuid;

struct Cell {
    question: Question,
    used: bool,
}
struct Row {
    name: String,
    cells: Vec<Cell>,
}

pub struct Board {
    rounds: Vec<Vec<Row>>,
}

impl Board {
    pub fn from_pack(pack: Draft) -> Self {
        let round_count = pack.rounds.len();
        let mut topics = pack.topics;
        topics.sort_by_cached_key(|_| Uuid::new_v4());
        let mut rounds = Vec::with_capacity(round_count);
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
                        });
                    }
                }
                rows.push(Row {
                    name: topic.name,
                    cells,
                });
            }
            rounds.push(rows);
        }
        Self { rounds }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Phase {
    Lobby,
    Round,
    Themes,
    Field,
    Reading,
    Buzz,
    Answer,
    Review,
    Finished,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", tag = "type", content = "payload")]
enum Action {
    #[serde(rename = "room.start")]
    Start {},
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
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Command {
    pub id: String,
    pub phase_id: Uuid,
    #[serde(flatten)]
    action: Action,
}

struct Race {
    id: Uuid,
    start: Instant,
    entries: Vec<(String, u128)>,
    locked: HashSet<String>,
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
    attempted: HashSet<String>,
    race: Option<Race>,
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
            attempted: HashSet::new(),
            race: None,
        }
    }

    fn set_phase(&mut self, phase: Phase, duration_ms: Option<u64>, now: Instant) {
        self.phase = phase;
        self.phase_id = Uuid::new_v4();
        self.deadline = duration_ms.map(|ms| now + Duration::from_millis(ms));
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
            Phase::Field => "field",
            Phase::Reading => "reading",
            Phase::Buzz => "buzz",
            Phase::Answer => "answer",
            Phase::Review => "review",
            Phase::Finished => "finished",
        };
        let visible = matches!(
            self.phase,
            Phase::Reading | Phase::Buzz | Phase::Answer | Phase::Review
        );
        let rows = (matches!(self.phase, Phase::Themes | Phase::Field)).then(|| {
            self.board.rounds[self.round].iter().map(|row| json!({
                "name": row.name,
                "cells": row.cells.iter().enumerate().map(|(index,cell)|
                    json!({"used":cell.used,"points":self.value(index)})).collect::<Vec<_>>()
            })).collect::<Vec<_>>()
        });
        let question = visible.then(|| json!({
            "prompt": self.current().question.prompt,
            "answer": (host || self.phase == Phase::Review).then(|| &self.current().question.answer),
            "points": self.value(self.selection.1),
        }));
        let race = self.race.as_ref();
        let signal_order = if host {
            race.map(|race| &race.entries)
        } else {
            None
        };
        json!({
            "phase":phase,"phaseId":self.phase_id,"remainingMs":self.deadline.map(|end| end.saturating_duration_since(now).as_millis()),
            "round":self.round+1,"rounds":self.board.rounds.len(),"rows":rows,"question":question,
            "chooser":self.chooser,"speaker":self.speaker,"scores":self.scores,
            "canChoose":self.phase == Phase::Field && (host || player.is_some_and(|id| Some(id) == self.chooser.as_deref())),
            "canBuzz":self.phase == Phase::Buzz && player.is_some_and(|id| !self.attempted.contains(id)),
            "signalOrder":signal_order,"signalWindow":race.map(|race| race.id)
        })
    }

    pub fn tick(&mut self, now: Instant) -> bool {
        if self.deadline.is_none_or(|end| end > now) {
            return false;
        }
        self.advance(now)
    }

    fn advance(&mut self, now: Instant) -> bool {
        match self.phase {
            Phase::Round => self.set_phase(Phase::Themes, Some(3000), now),
            Phase::Themes => self.set_phase(Phase::Field, None, now),
            Phase::Reading => self.set_phase(Phase::Buzz, Some(10000), now),
            Phase::Buzz | Phase::Answer => self.set_phase(Phase::Review, None, now),
            Phase::Review => {
                self.race = None;
                if self.board.rounds[self.round]
                    .iter()
                    .all(|row| row.cells.iter().all(|cell| cell.used))
                {
                    if self.round + 1 == self.board.rounds.len() {
                        self.set_phase(Phase::Finished, None, now);
                    } else {
                        self.round += 1;
                        self.set_phase(Phase::Round, Some(2000), now);
                    }
                } else {
                    self.set_phase(Phase::Field, None, now);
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
        now: Instant,
    ) -> Result<bool, &'static str> {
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
                return Ok(false);
            }
            if now.saturating_duration_since(race.start) <= Duration::from_millis(500)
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
            Action::Start {} if host && self.phase == Phase::Lobby && !players.is_empty() => {
                self.chooser = players.iter().min().cloned();
                self.set_phase(Phase::Round, Some(2000), now);
            }
            Action::Advance {}
                if host
                    && matches!(
                        self.phase,
                        Phase::Round | Phase::Themes | Phase::Reading | Phase::Review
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
                self.selection = (row, column);
                self.speaker = None;
                self.attempted.clear();
                self.set_phase(Phase::Reading, Some(8000), now);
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
                    locked: HashSet::new(),
                });
                self.speaker = Some(id.to_owned());
                self.set_phase(Phase::Answer, Some(10000), now);
            }
            Action::Judge { correct } if host && self.phase == Phase::Answer => {
                let speaker = self.speaker.clone().unwrap();
                let points = self.value(self.selection.1);
                *self.scores.entry(speaker.clone()).or_default() +=
                    if correct { points } else { -points };
                self.attempted.insert(speaker.clone());
                if correct {
                    self.chooser = Some(speaker);
                }
                if correct || self.attempted.len() == players.len() {
                    self.set_phase(Phase::Review, None, now);
                } else {
                    self.race = None;
                    self.speaker = None;
                    self.set_phase(Phase::Buzz, Some(10000), now);
                }
            }
            _ => return Err("COMMAND_UNAVAILABLE"),
        }
        Ok(true)
    }
}
