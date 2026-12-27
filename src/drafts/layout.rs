// Only the editor projects the same topics into two views. Game draws stay random.
use super::{Draft, Topic, TopicMode, Uuid};

pub(super) fn empty(t: &Topic) -> bool {
    t.name.trim().is_empty()
        && t.questions.is_empty()
        && !t.hidden
        && !t.favorite
        && !t.exclude_from_rounds
        && !t.single_answer
        && !t.double_points
        && t.quiz_count == 0
}

fn visible(d: &Draft, t: &Topic) -> bool {
    !t.round_id.is_some_and(|id| d.hidden_rounds.contains(&id))
}

// Match orderedSlots in Builder.vue, including sparse legacy archives.
fn ordered(d: &Draft, round: Option<Uuid>) -> Vec<usize> {
    let mut slots = [None; 200];
    let mut pending = Vec::new();
    for (i, t) in d.topics.iter().enumerate() {
        let slot = if round.is_some() {
            if t.round_id != round {
                continue;
            }
            t.round_slot
        } else {
            if !visible(d, t) {
                continue;
            }
            t.pool_slot
        };
        match slot.and_then(|s| slots.get_mut(s)) {
            Some(cell) if cell.is_none() => *cell = Some(i),
            _ => pending.push(i),
        }
    }
    for (slot, i) in slots.iter_mut().filter(|s| s.is_none()).zip(pending) {
        *slot = Some(i);
    }
    slots.into_iter().flatten().collect()
}

fn by_round(d: &Draft) -> Vec<usize> {
    d.rounds
        .iter()
        .flat_map(|id| ordered(d, Some(*id)))
        .collect()
}

pub(super) fn sync_pool(d: &mut Draft) {
    for (slot, i) in by_round(d).into_iter().enumerate() {
        d.topics[i].pool_slot = Some(slot);
    }
}

pub(super) fn signature(d: &Draft) -> Vec<(Uuid, bool)> {
    ordered(d, None)
        .into_iter()
        .map(|i| &d.topics[i])
        .filter(|t| !empty(t))
        .map(|t| (t.id, t.hidden))
        .collect()
}

pub(super) fn forget_groups(d: &mut Draft) {
    for i in ordered(d, None) {
        d.topics[i].round_id = None;
        d.topics[i].round_slot = None;
    }
}

fn assign(d: &mut Draft, ids: &[usize], round: Uuid) {
    for (slot, &i) in ids.iter().enumerate() {
        d.topics[i].round_id = Some(round);
        d.topics[i].round_slot = Some(slot);
    }
}

pub(super) fn normalize(d: &mut Draft) {
    if d.topic_mode == TopicMode::SharedPool {
        return;
    }
    // Older per-round drafts could contain invisible topics created in the pool.
    let pending: Vec<_> = ordered(d, None)
        .into_iter()
        .filter(|&i| d.topics[i].round_id.is_none())
        .collect();
    if !pending.is_empty() && by_round(d).is_empty() {
        // Pool-only legacy packs could be saved after toggling the old mode flag.
        d.topic_mode = TopicMode::SharedPool;
        switch(d, TopicMode::PerRound);
    } else if !pending.is_empty() {
        let mut groups: Vec<_> = d.rounds.iter().map(|id| ordered(d, Some(*id))).collect();
        for i in pending {
            if let Some(group) = groups.iter_mut().min_by_key(|g| {
                g.iter()
                    .filter(|&&j| !d.topics[j].hidden && !empty(&d.topics[j]))
                    .count()
            }) {
                group.push(i);
            }
        }
        for (r, group) in groups.iter().enumerate() {
            assign(d, group, d.rounds[r]);
        }
    }
    sync_pool(d);
}

pub(super) fn move_topic(d: &mut Draft, id: Uuid, from: Uuid, to: Uuid) -> bool {
    if d.topic_mode != TopicMode::PerRound || !d.rounds.contains(&from) || !d.rounds.contains(&to) {
        return false;
    }
    if !d
        .topics
        .iter()
        .any(|t| t.id == id && t.round_id == Some(from) && !empty(t))
    {
        return false;
    }
    if from == to {
        return true;
    }
    d.topics
        .retain(|t| !(t.round_id == Some(from) || t.round_id == Some(to)) || !empty(t));
    let mut source = ordered(d, Some(from));
    let mut dest = ordered(d, Some(to));
    let pos = source.iter().position(|&i| d.topics[i].id == id).unwrap();
    dest.push(source.remove(pos));
    assign(d, &source, from);
    assign(d, &dest, to);
    true
}

fn sizes(n: usize, rounds: usize) -> Vec<usize> {
    (0..rounds)
        .map(|r| n / rounds + usize::from(r < n % rounds))
        .collect()
}

pub(super) fn preview(d: &Draft) -> (Vec<usize>, bool) {
    let pool = ordered(d, None);
    let real = |i: &usize| !empty(&d.topics[*i]);
    if !pool
        .iter()
        .copied()
        .filter(real)
        .eq(by_round(d).into_iter().filter(real))
    {
        return (
            sizes(
                pool.into_iter()
                    .filter(real)
                    .filter(|&i| !d.topics[i].hidden)
                    .count(),
                d.rounds.len(),
            ),
            true,
        );
    }
    (
        d.rounds
            .iter()
            .map(|id| {
                d.topics
                    .iter()
                    .filter(|t| t.round_id == Some(*id) && !t.hidden && !empty(t))
                    .count()
            })
            .collect(),
        false,
    )
}

pub(super) fn switch(d: &mut Draft, mode: TopicMode) {
    if d.topic_mode == mode {
        return;
    }
    d.topics
        .retain(|t| t.round_id.is_some_and(|id| d.hidden_rounds.contains(&id)) || !empty(t));
    if mode == TopicMode::SharedPool {
        sync_pool(d);
    } else {
        let (counts, automatic) = preview(d);
        if automatic {
            let mut remaining = counts;
            let mut r = 0;
            let mut slot = 0;
            // Hidden rows follow the next playable topic, or the last occupied group.
            for i in ordered(d, None) {
                if remaining[r] == 0 && remaining.get(r + 1).is_some_and(|n| *n > 0) {
                    r += 1;
                    slot = 0;
                }
                let t = &mut d.topics[i];
                t.round_id = Some(d.rounds[r]);
                t.round_slot = Some(slot);
                slot += 1;
                if !t.hidden {
                    remaining[r] -= 1
                }
            }
        } else {
            for r in 0..d.rounds.len() {
                let id = d.rounds[r];
                assign(d, &ordered(d, Some(id)), id);
            }
        }
    }
    d.topic_mode = mode;
}

pub(super) fn compact(d: &mut Draft, round: Option<Uuid>) {
    for (slot, i) in ordered(d, round).into_iter().enumerate() {
        if round.is_some() {
            d.topics[i].round_slot = Some(slot)
        } else {
            d.topics[i].pool_slot = Some(slot)
        }
    }
}

pub(super) fn append_restored(d: &mut Draft, count: usize) {
    let mut ids = ordered(d, None);
    for &id in &d.hidden_rounds[..count] {
        ids.extend(ordered(d, Some(id)));
    }
    for (slot, i) in ids.into_iter().enumerate() {
        d.topics[i].pool_slot = Some(slot);
    }
}

#[test]
fn balanced_sizes() {
    for n in 0..=200 {
        for rounds in 1..=20 {
            let groups = sizes(n, rounds);
            assert_eq!(groups.iter().sum::<usize>(), n);
            assert!(groups.windows(2).all(|pair| pair[0] >= pair[1]));
            assert!(groups[0] - groups[rounds - 1] <= 1);
        }
    }
}
