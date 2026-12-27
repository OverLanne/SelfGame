use crate::pack::{FinalConfig, FinalMode, FinalSource, Question};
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
    #[serde(default)]
    config: FinalConfig,
    #[serde(default, with = "crate::live_store::question_bank")]
    upcoming: Vec<(String, Vec<Question>)>,
    #[serde(default)]
    step: usize,
    #[serde(default)]
    splits: HashMap<String, [i64; 3]>,
    #[serde(default)]
    missed: HashSet<String>,
    #[serde(default)]
    factors: HashMap<String, i64>,
    #[serde(default)]
    duel: Option<Duel>,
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

#[derive(Deserialize, Serialize)]
struct Duel {
    eligible: Vec<String>,
    queue: Vec<String>,
    open: bool,
    rejected: usize,
    winner: Option<String>,
    done: bool,
}

impl FinalRound {
    pub fn configure(&mut self, config: FinalConfig, upcoming: Vec<(String, Vec<Question>)>) {
        self.config = config;
        self.upcoming = upcoming;
        if self.stage == Stage::Bets {
            self.prepare_selected_card();
        }
    }

    fn prepare_selected_card(&mut self) {
        if let Some(hints) = &self.themes[0].1[0].final_hints {
            self.config.hints = hints.clone();
        }
        if self.config.source == FinalSource::Topics && self.config.mode == FinalMode::Blitz {
            // Resolve the veto first. The selected theme supplies the third question.
            let first = self.upcoming.remove(0);
            self.upcoming
                .push(std::mem::replace(&mut self.themes[0], first));
        }
    }
    pub fn timed_ms(&self) -> Option<u64> {
        if self.stage != Stage::Answers {
            return None;
        }
        match self.config.mode {
            FinalMode::Hints => Some(15_000),
            FinalMode::Blitz => Some(20_000),
            _ => None,
        }
    }
    fn hint_count(&self) -> usize {
        // Games already in progress before the third hint was added keep their schedule.
        self.config
            .hints
            .iter()
            .take_while(|h| !h.trim().is_empty())
            .count()
    }
    pub fn expire(&mut self) {
        if self.config.mode == FinalMode::Hints && self.step < self.hint_count() {
            self.step += 1;
        } else {
            for id in &self.participants {
                self.answers.entry(id.clone()).or_default();
            }
            self.change(Stage::Reveal);
        }
    }
    pub fn split(
        &mut self,
        player: Option<&str>,
        parts: [i64; 3],
        scores: &HashMap<String, i64>,
        limit: i64,
    ) -> Result<(), &'static str> {
        if self.config.mode != FinalMode::Blitz || parts.iter().any(|x| !(0..=limit).contains(x)) {
            return Err("INVALID_FINAL_BET");
        }
        let id = player.ok_or("FORBIDDEN")?;
        self.accept_bet(player, parts.iter().sum(), scores, limit)?;
        self.splits.insert(id.to_owned(), parts);
        Ok(())
    }
    fn stake(&self, id: &str) -> i64 {
        self.splits
            .get(id)
            .map_or(self.bets[id], |parts| parts[self.step])
    }
    fn prize(&self, id: &str, score: i64) -> i64 {
        let stake = self.stake(id);
        let reward = stake * self.factors.get(id).copied().unwrap_or(2) / 2;
        if self.bets[id] == 100 && !self.missed.contains(id) {
            if self.config.mode == FinalMode::Blitz {
                if self.step == 2 && score < -stake {
                    return -score;
                }
            } else if score < -100 {
                return reward.max(-score);
            }
        }
        reward
    }
    pub fn signal(&mut self, player: Option<&str>) -> Result<(), &'static str> {
        let id = player.ok_or("FORBIDDEN")?.to_owned();
        let d = self.duel.as_mut().ok_or("SIGNAL_CLOSED")?;
        if !d.open || d.done || !d.eligible.contains(&id) || d.queue.contains(&id) {
            return Err("SIGNAL_CLOSED");
        }
        d.queue.push(id);
        Ok(())
    }
    fn duelists(&self, scores: &HashMap<String, i64>) -> Vec<String> {
        if self.config.mode != FinalMode::Duel || self.participants.len() < 2 || self.duel.is_some()
        {
            return vec![];
        }
        let score = |id: &String| scores.get(id).copied().unwrap_or_default();
        let mut ids = self.participants.clone();
        ids.sort_by_key(|id| std::cmp::Reverse(score(id)));
        let cutoff = score(&ids[1]);
        if score(&ids[0]) - cutoff > 100 {
            return vec![];
        }
        ids.retain(|id| score(id) >= cutoff);
        ids
    }
    fn next_card(&mut self, card: (String, Vec<Question>)) {
        self.themes = vec![card];
        self.index = 0;
        self.shown = false;
        self.decision = None;
        self.answers.clear();
        self.reviewed.clear();
        self.change(Stage::Answers);
    }
    pub fn advance(&mut self, scores: &HashMap<String, i64>) -> Result<bool, &'static str> {
        if let Some(d) = &mut self.duel {
            if d.done {
                return Ok(true);
            }
            if !d.open {
                d.open = true;
            } else if d.queue.len() == d.rejected {
                d.done = true;
            } else {
                return Err("FINISH_CURRENT_REVIEW");
            }
            self.phase_id = Uuid::new_v4();
            return Ok(false);
        }
        if !self.next()? {
            return Ok(false);
        }
        if self.config.mode == FinalMode::Blitz && self.step < 2 {
            self.step += 1;
            let card = self.upcoming.remove(0);
            self.next_card(card);
            return Ok(false);
        }
        let eligible = self.duelists(scores);
        if !eligible.is_empty() {
            let key = crate::game::final_question_key(&self.themes[0].1[0]);
            let index = self
                .upcoming
                .iter()
                .position(|(_, cards)| crate::game::final_question_key(&cards[0]) != key)
                .ok_or("FINAL_ACTION_UNAVAILABLE")?;
            let card = self.upcoming.remove(index);
            self.next_card(card);
            self.duel = Some(Duel {
                eligible,
                queue: vec![],
                rejected: 0,
                open: false,
                winner: None,
                done: false,
            });
            return Ok(false);
        }
        Ok(true)
    }
    pub fn player_view(
        &self,
        host: bool,
        player: Option<&str>,
        scores: &HashMap<String, i64>,
    ) -> Value {
        let mut v = self.view(host);
        if let Some(id) = player {
            v["ownBet"] = json!(self.bets.get(id));
            v["ownParts"] = json!(self.splits.get(id));
            v["ownAnswer"] = json!(self.answers.get(id));
        }
        if host && self.shown && self.decision.is_none() {
            let id = &self.participants[self.index];
            v["prize"] = json!(self.prize(id, scores.get(id).copied().unwrap_or_default()));
        }
        if self.shown && self.decision.is_some() && self.index + 1 == self.participants.len() {
            v["duelists"] = json!(self.duelists(scores));
        }
        v
    }
    fn public_solution(&self) -> bool {
        self.duel.as_ref().is_some_and(|d| d.done)
            || self.stage == Stage::Reveal && self.decision.is_some()
    }
    fn solution_visible(&self, host: bool) -> bool {
        self.public_solution() || host && (self.stage == Stage::Reveal || self.duel.is_some())
    }

    pub fn restore_questions(
        &mut self,
        catalog: &HashMap<Uuid, &Question>,
    ) -> Result<(), &'static str> {
        for question in self
            .themes
            .iter_mut()
            .chain(&mut self.upcoming)
            .flat_map(|(_, cards)| cards)
        {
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

        let stage = if themes.len() > 1 {
            Stage::Themes
        } else {
            Stage::Bets
        };
        Some(Self {
            config: Default::default(),
            upcoming: vec![],
            step: 0,
            splits: HashMap::new(),
            missed: HashSet::new(),
            factors: HashMap::new(),
            duel: None,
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
        self.stage != Stage::Reveal && self.duel.is_none()
    }

    pub fn skip_pending(
        &mut self,
        players: &[String],
        online: &[String],
        allow_online: bool,
    ) -> Result<(), &'static str> {
        if self.duel.is_some() {
            return Err("FINAL_ACTION_UNAVAILABLE");
        }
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
            self.prepare_selected_card();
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
        if self.config.mode == FinalMode::Blitz {
            return Err("INVALID_FINAL_BET");
        }
        self.accept_bet(id, amount, scores, score_limit)
    }
    fn accept_bet(
        &mut self,
        id: Option<&str>,
        amount: i64,
        scores: &HashMap<String, i64>,
        score_limit: i64,
    ) -> Result<(), &'static str> {
        let id = id.ok_or("FORBIDDEN")?;
        let score = scores.get(id).copied().unwrap_or(0);
        let max_bet = (if score <= 0 { 100 } else { score }).min(score_limit - score.abs());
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
            || self.duel.is_some()
            || !self.bets.contains_key(id)
            || self.answers.contains_key(id)
            || answer
                .as_ref()
                .is_some_and(|text| text.is_empty() || text.chars().count() > 4000)
        {
            return Err("INVALID_FINAL_ANSWER");
        }
        if self.config.mode == FinalMode::Hints {
            self.factors
                .insert(id.to_owned(), 2 + (self.hint_count() - self.step) as i64);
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
        scores: &HashMap<String, i64>,
        bounded_delta: impl FnOnce(&str, i64) -> i64,
    ) -> Result<(String, i64), &'static str> {
        if let Some(d) = &mut self.duel {
            let id = d
                .queue
                .get(d.rejected)
                .filter(|_| !d.done)
                .ok_or("FINISH_CURRENT_REVIEW")?
                .clone();
            if correct {
                d.winner = Some(id.clone());
                d.done = true;
            } else {
                d.rejected += 1;
                d.done = d.rejected == d.eligible.len();
            }
            self.phase_id = Uuid::new_v4();
            let delta = bounded_delta(&id, if correct { 200 } else { 0 });
            return Ok((id, delta));
        }
        if self.stage != Stage::Reveal || !self.shown || self.decision.is_some() {
            return Err("FINISH_CURRENT_REVIEW");
        }
        let id = self.participants[self.index].clone();
        let correct = correct && self.answers[&id].is_some();
        let delta = if correct {
            self.prize(&id, scores.get(&id).copied().unwrap_or_default())
        } else {
            self.missed.insert(id.clone());
            -self.stake(&id)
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
            self.solution_visible(host)
                .then_some((card.answer_photo.as_deref()?, card.answer_mime.as_deref()))
        } else {
            matches!(self.stage, Stage::Answers | Stage::Reveal)
                .then_some((card.prompt_photo.as_deref()?, card.prompt_mime.as_deref()))
        }
    }

    pub fn opened(&self) -> Option<Uuid> {
        (self.stage == Stage::Answers && self.duel.as_ref().is_none_or(|d| !d.open))
            .then(|| self.themes[0].1[0].id)
    }
    pub fn visual(&self, answer: bool) -> bool {
        (answer || self.stage == Stage::Answers)
            && self
                .visible_asset(answer, false)
                .is_some_and(|(_, mime)| !mime.is_some_and(|m| m.starts_with("audio/")))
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
        let solution = if self.solution_visible(host) {
            card.map(|q| &q.answer)
        } else {
            None
        };
        let revealed = self.shown.then(|| {
            let id = &self.participants[self.index];
            let decision = self.decision.as_ref();
            json!({
                "player":id,"ordinal":self.index+1,"bet":self.stake(id),"factor":self.factors.get(id),"answer":self.answers[id],
                "delta":decision.map(|value| value.delta),
                "correct":decision.map(|value| value.correct)
            })
        });
        json!({
            "mode":self.config.mode,"step":self.step,
            "hintCount":(self.config.mode==FinalMode::Hints).then(|| self.hint_count()),
            "hints":(self.config.mode==FinalMode::Hints && self.stage==Stage::Answers).then(||&self.config.hints[..self.step]),
            "blitzThemes":(self.config.mode==FinalMode::Blitz && self.stage==Stage::Bets).then(||self.themes.iter().chain(&self.upcoming).map(|x|&x.0).collect::<Vec<_>>()),
            "duel":self.duel.as_ref().map(|d|json!({"eligible":d.eligible,"queue":d.queue,"open":d.open,"rejected":d.rejected,"done":d.done,"winner":d.winner})),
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
            "textStyles":card.map(|q| q.text_styles.visible(prompt.is_some(), solution.is_some(), solution.is_some() && self.decision.is_some())),
            "explanation":self.public_solution().then_some(()).and(solution).and_then(|_| card.map(|q| &q.explanation)),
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
