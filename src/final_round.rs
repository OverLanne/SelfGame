use crate::pack::Question;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
enum Stage {
    Themes,
    Bets,
    Answers,
    Reveal,
}

#[derive(Deserialize, Serialize)]
struct Decision {
    delta: i64,
    correct: bool,
}

#[derive(Deserialize, Serialize)]
pub struct FinalRound {
    stage: Stage,
    phase_id: Uuid,
    #[serde(with = "crate::live_store::question_bank")]
    themes: Vec<(String, Vec<Question>)>,
    participants: Vec<String>,
    excluded: Vec<(String, String)>,
    reviewed: HashMap<String, i64>,
    index: usize,
    bets: HashMap<String, i64>,
    answers: HashMap<String, Option<String>>,
    shown: bool,
    decision: Option<Decision>,
}

impl FinalRound {
    pub fn restore_questions(
        &mut self,
        catalog: &HashMap<Uuid, &Question>,
    ) -> Result<(), &'static str> {
        for question in self.themes.iter_mut().flat_map(|(_, cards)| cards) {
            crate::live_store::restore_question(question, catalog)?;
        }
        Ok(())
    }

    pub fn new(
        mut themes: Vec<(String, Vec<Question>)>,
        played: &HashSet<String>,
        mut participants: Vec<String>,
        scores: &HashMap<String, i64>,
    ) -> Option<Self> {
        themes.sort_by_cached_key(|(name, _)| {
            (played.contains(&name.trim().to_lowercase()), Uuid::new_v4())
        });
        let mut seen = HashSet::new();
        themes.retain(|(name, cards)| !cards.is_empty() && seen.insert(name.trim().to_lowercase()));
        themes.truncate((participants.len() + 1).min(5));
        // Do not reveal the priority group by its position in the list.
        themes.sort_by_cached_key(|_| Uuid::new_v4());
        if themes.is_empty() || participants.is_empty() {
            return None;
        }
        participants.sort_by_key(|id| scores.get(id).copied().unwrap_or(0));
        for (_, cards) in &mut themes {
            cards.sort_by_cached_key(|_| Uuid::new_v4());
        }
        let stage = if themes.len() > 1 {
            Stage::Themes
        } else {
            Stage::Bets
        };
        Some(Self {
            stage,
            phase_id: Uuid::new_v4(),
            themes,
            participants,
            excluded: Vec::new(),
            reviewed: HashMap::new(),
            index: 0,
            bets: HashMap::new(),
            answers: HashMap::new(),
            shown: false,
            decision: None,
        })
    }

    pub fn id(&self) -> Uuid {
        self.phase_id
    }

    pub fn awaiting_players(&self) -> bool {
        self.stage != Stage::Reveal
    }

    pub fn skip_pending(
        &mut self,
        players: &[String],
        online: &[String],
        allow_online: bool,
    ) -> Result<(), &'static str> {
        let pending = match self.stage {
            Stage::Themes => self
                .participants
                .get(self.index)
                .map(std::slice::from_ref)
                .ok_or("FINAL_ACTION_UNAVAILABLE")?,
            Stage::Bets | Stage::Answers => &self.participants,
            Stage::Reveal => return Err("FINAL_ACTION_UNAVAILABLE"),
        };
        if players.is_empty()
            || players.len() > pending.len()
            || players.iter().any(|id| {
                !pending.contains(id)
                    || (!allow_online && online.contains(id))
                    || (self.stage == Stage::Bets && self.bets.contains_key(id))
                    || (self.stage == Stage::Answers && self.answers.contains_key(id))
            })
        {
            return Err("FINAL_ACTION_UNAVAILABLE");
        }
        match self.stage {
            Stage::Themes => self.exclude(Some(&players[0]), self.themes.len() - 1)?,
            Stage::Bets => {
                self.bets.extend(players.iter().cloned().map(|id| (id, 0)));
                if self.bets.len() == self.participants.len() {
                    self.change(Stage::Answers);
                }
            }
            Stage::Answers => {
                self.answers
                    .extend(players.iter().cloned().map(|id| (id, None)));
                if self.answers.len() == self.participants.len() {
                    self.change(Stage::Reveal);
                }
            }
            Stage::Reveal => return Err("FINAL_ACTION_UNAVAILABLE"),
        }
        Ok(())
    }

    fn change(&mut self, stage: Stage) {
        self.stage = stage;
        self.phase_id = Uuid::new_v4();
    }

    pub fn exclude(&mut self, player: Option<&str>, index: usize) -> Result<(), &'static str> {
        if self.stage != Stage::Themes
            || self.participants.get(self.index).map(String::as_str) != player
            || index >= self.themes.len()
        {
            return Err("CANNOT_EXCLUDE");
        }
        let (theme, _) = self.themes.remove(index);
        self.excluded
            .push((self.participants[self.index].clone(), theme));
        self.index += 1;
        if self.themes.len() == 1 {
            self.index = 0;
            self.change(Stage::Bets);
        } else {
            self.change(Stage::Themes);
        }
        Ok(())
    }

    pub fn bet(
        &mut self,
        id: Option<&str>,
        amount: i64,
        scores: &HashMap<String, i64>,
        score_limit: i64,
    ) -> Result<(), &'static str> {
        let id = id.ok_or("FORBIDDEN")?;
        let score = scores.get(id).copied().unwrap_or(0);
        let max_bet = score.max(0).min(score_limit - score.abs());
        if self.stage != Stage::Bets
            || !self.participants.iter().any(|player| player == id)
            || !(0..=max_bet).contains(&amount)
            || self.bets.contains_key(id)
        {
            return Err("INVALID_FINAL_BET");
        }
        self.bets.insert(id.to_owned(), amount);
        if self.bets.len() == self.participants.len() {
            self.change(Stage::Answers);
        }
        Ok(())
    }

    pub fn answer(&mut self, id: Option<&str>, answer: Option<String>) -> Result<(), &'static str> {
        let id = id.ok_or("FORBIDDEN")?;
        let answer = answer.map(|text| text.trim().to_owned());
        if self.stage != Stage::Answers
            || !self.bets.contains_key(id)
            || self.answers.contains_key(id)
            || answer
                .as_ref()
                .is_some_and(|text| text.is_empty() || text.chars().count() > 4000)
        {
            return Err("INVALID_FINAL_ANSWER");
        }
        self.answers.insert(id.to_owned(), answer);
        if self.answers.len() == self.participants.len() {
            self.change(Stage::Reveal);
        }
        Ok(())
    }

    pub fn next(&mut self) -> Result<bool, &'static str> {
        if self.stage != Stage::Reveal || (self.shown && self.decision.is_none()) {
            return Err("FINISH_CURRENT_REVIEW");
        }
        let next = self.index + usize::from(self.shown);
        if next == self.participants.len() {
            return Ok(true);
        }
        self.index = next;
        self.shown = true;
        self.decision = None;
        self.change(Stage::Reveal);
        Ok(false)
    }

    pub fn judge(
        &mut self,
        correct: bool,
        bounded_delta: impl FnOnce(&str, i64) -> i64,
    ) -> Result<(String, i64), &'static str> {
        if self.stage != Stage::Reveal || !self.shown || self.decision.is_some() {
            return Err("FINISH_CURRENT_REVIEW");
        }
        let id = self.participants[self.index].clone();
        let correct = correct && self.answers[&id].is_some();
        let delta = if correct {
            self.bets[&id]
        } else {
            -self.bets[&id]
        };
        let delta = bounded_delta(&id, delta);
        self.reviewed.insert(id.clone(), delta);
        self.decision = Some(Decision { delta, correct });
        self.change(Stage::Reveal);
        Ok((id, delta))
    }

    fn visible_asset(&self, answer: bool, host: bool) -> Option<(&str, Option<&str>)> {
        let card = self.themes.first()?.1.first()?;
        if answer {
            (self.stage == Stage::Reveal && (host || self.decision.is_some()))
                .then_some((card.answer_photo.as_deref()?, card.answer_mime.as_deref()))
        } else {
            matches!(self.stage, Stage::Answers | Stage::Reveal)
                .then_some((card.prompt_photo.as_deref()?, card.prompt_mime.as_deref()))
        }
    }

    pub fn playable_asset(&self, answer: bool) -> Option<&str> {
        let (id, mime) = self.visible_asset(answer, false)?;
        mime.filter(|mime| !crate::assets::is_picture(mime))
            .map(|_| id)
    }

    pub fn allows_photo(&self, id: &str, host: bool) -> bool {
        [false, true].into_iter().any(|answer| {
            self.visible_asset(answer, host)
                .is_some_and(|(asset, _)| asset == id)
        })
    }

    pub fn view(&self, host: bool) -> Value {
        let stage = match self.stage {
            Stage::Themes => "themes",
            Stage::Bets => "bets",
            Stage::Answers => "answers",
            Stage::Reveal => "reveal",
        };
        let card = self
            .themes
            .first()
            .and_then(|(_, questions)| questions.first());
        let prompt = if matches!(self.stage, Stage::Answers | Stage::Reveal) {
            card.map(|q| &q.prompt)
        } else {
            None
        };
        let solution = if self.stage == Stage::Reveal && (host || self.decision.is_some()) {
            card.map(|q| &q.answer)
        } else {
            None
        };
        let revealed = self.shown.then(|| {
            let id = &self.participants[self.index];
            let decision = self.decision.as_ref();
            json!({
                "player":id,"ordinal":self.index+1,"bet":self.bets[id],"answer":self.answers[id],
                "delta":decision.map(|value| value.delta),
                "correct":decision.map(|value| value.correct)
            })
        });
        json!({
            "stage":stage, "themes":self.themes.iter().map(|(name,_)| name).collect::<Vec<_>>(),
            "turn":self.participants.get(self.index), "participants":self.participants,
            "excluded":self.excluded.iter().map(|(player,theme)| json!({"player":player,"theme":theme})).collect::<Vec<_>>(),
            "reviewed":(self.stage == Stage::Reveal).then_some(&self.reviewed),
            "betReady":self.bets.keys().collect::<Vec<_>>(), "answerReady":self.answers.keys().collect::<Vec<_>>(),
            "bets":(host && self.stage == Stage::Bets).then_some(&self.bets),
            "answers":(host && self.stage == Stage::Answers).then_some(&self.answers),
            "options":prompt.and_then(|_| card?.quiz.as_ref().map(|quiz| &quiz.options)),
            "promptExplanation":prompt.and_then(|_| card.map(|q| &q.prompt_explanation)),
            "prompt":prompt,"solution":solution,"revealed":revealed,
            "explanation":self.decision.as_ref().and(solution).and_then(|_| card.map(|q| &q.explanation)),
            "promptPhoto":prompt.and_then(|_| card.and_then(|q| q.prompt_photo.as_deref())),
            "cutoffMs":prompt.and_then(|_| card.and_then(|q| q.clip(false).end_ms)),
            "promptStartMs":prompt.and_then(|_| card.map(|q| q.clip(false).start_ms)),
            "answerClip":solution.and_then(|_| card.map(|q| q.clip(true))),
            "promptMime":prompt.and_then(|_| card.and_then(|q| q.prompt_mime.as_deref())),"answerMime":solution.and_then(|_| card.and_then(|q| q.answer_mime.as_deref())),
            "answerPhoto":solution.and_then(|_| card.and_then(|q| q.answer_photo.as_deref())),
            "canFinish":self.shown && self.decision.is_some() && self.index+1 == self.participants.len()
        })
    }
}
