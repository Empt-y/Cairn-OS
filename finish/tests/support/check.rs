#[path = "history.rs"]
mod history;
#[path = "pair.rs"]
mod pair;
use history::{Client, Event, History, Message, Reply};
use pair::Pair;
use std::collections::{HashMap, HashSet};

fn check_step(before: History, event: Event, after: History) {
    use Event::*;
    use Message::*;
    assert!(after.seen <= after.sent);
    assert!(after.sent - after.seen <= 1);
    assert!(after.revision >= before.revision);
    if matches!(event, Confirm | Recover(true)) {
        assert_eq!(after.revision, before.revision + 1);
    }
    if let Some(i) = before.owner {
        if let Some(n) = after.notices[i] {
            if let history::Told::Saved(rev) = n.row {
                assert!(before.published);
                assert_eq!(rev, before.revision);
                assert_eq!(n.stamp, before.stamp(i));
            }
            if let history::Told::Refused = n.row {
                assert!(!before.published && !before.may_have_written);
            }
        }
    }
    if after.revision != before.revision {
        assert!(matches!(event, Confirm | Recover(true)));
        assert_eq!(before.base[before.owner.unwrap()], before.revision);
    }
    if before.owner.is_some() && after.owner.is_none() {
        assert!(matches!(event, Answer | LostToEdit | Recover(_)));
    }
    if let Event::Take(i) = event {
        assert_eq!(before.clients[i], Client::Sending(2));
        assert_eq!(after.owner, Some(i));
        assert_eq!(after.drafts[i], before.drafts[i]);
        assert_eq!(after.message, AtDesk);
    }
    if event == Event::Forward {
        assert_eq!(before.message, AtDesk);
        assert_eq!(before.sent, before.seen);
    }
    if event == Event::Publish {
        assert_eq!(before.message, Compared);
        assert_eq!(before.base[before.owner.unwrap()], before.revision);
    }
    if let Some(i) = after.owner {
        assert!(!matches!(after.clients[i], Client::Sending(_)));
        assert_ne!(after.drafts[i], 0);
        if before.owner.is_some() {
            assert_eq!(before.owner, Some(i));
            assert_eq!(before.drafts[i], after.drafts[i]);
            assert_eq!(before.base[i], after.base[i]);
        }
    }
    if matches!(after.message, Doubt | Restart) {
        assert!(!after.clients.iter().any(|c| matches!(c, Client::Sending(_))));
    }
    if before.message == Doubt {
        assert_eq!(after.message, Doubt);
    }
    if matches!(after.message, ToDesk(Reply::Changed | Reply::Refused)) {
        assert!(!matches!(before.message, Writing | Doubt | Restart));
    }
}

#[test]
fn every_small_history() {
    let mut seen = HashSet::new();
    // Intern message tuples by full equality, so the search stores each
    // distinct tuple just once without merging different delayed messages.
    let mut messages = HashMap::new();
    let mut stack = vec![(History::new(), Pair::new())];
    let mut replays = [0; 2];
    let mut edges = 0;
    let mut endings = [0u16; 3];
    let mut lost = [0usize; 8];
    while let Some((before, pair)) = stack.pop() {
        let id = messages.len();
        let id = *messages.entry(pair.transit()).or_insert(id);
        if !seen.insert((before, id)) {
            continue;
        }
        let counts = pair.challenge(&before);
        for i in 0..2 {
            replays[i] += counts[i];
        }
        for event in before.events(true) {
            let stage = match before.message {
                Message::NoneYet => 1,
                Message::AtDesk => 2,
                Message::ToStore => 4,
                Message::Missing => 8,
                Message::Compared => 16,
                Message::Writing => 32,
                Message::ToDesk(_) => 64,
                Message::Unanswered(_) => 128,
                Message::Restart => 256,
                Message::Barrier => 512,
                Message::IssuedBeforeDoubt(_) | Message::Doubt => 0,
            };
            match event {
                Event::StorageEnds => endings[0] |= stage,
                Event::DeskEnds => endings[1] |= stage,
                Event::DriverEnds => endings[2] |= stage,
                Event::LostBegin(_) => lost[0] += 1,
                Event::LostPiece(_) => lost[1] += 1,
                Event::LostFinish(_) => lost[2] += 1,
                Event::LoseOrder => lost[3] += 1,
                Event::LoseAnswer => match before.message {
                    Message::IssuedBeforeDoubt(_) | Message::ToDesk(Reply::Confirmed) => lost[4] += 1,
                    Message::ToDesk(Reply::Refused | Reply::Changed) => lost[5] += 1,
                    Message::ToDesk(Reply::NeverBegan) => lost[6] += 1,
                    _ => unreachable!(),
                },
                Event::LostToEdit => lost[7] += 1,
                _ => {}
            }
            let mut after = before;
            after.apply(event);
            check_step(before, event, after);
            let mut next = pair.clone();
            next.step(&before, event, &after);
            stack.push((after, next));
            edges += 1;
        }
    }
    eprintln!("{} histories, {edges} transitions, losses {lost:?}", seen.len());
    assert_eq!(endings, [1023; 3]);
    eprintln!("same and prior stream replays {replays:?}");
    assert!(replays.iter().all(|&n| n > 50_000));
    assert!(lost.iter().all(|&count| count > 0));
    // Dropping in-transit messages from the key merges histories with
    // different answers available to replay.
    assert!(seen.len() >= 250_000 && edges >= 800_000);
}

// Weight progress heavily enough that complete saves, conflicts, losses and
// recoveries are all frequent. Still allow endings at every stage.
fn choose(h: &History, seed: &mut u64) -> Event {
    let events = h.events(false);
    let mut pick = |n: usize| {
        *seed ^= *seed << 13;
        *seed ^= *seed >> 7;
        *seed ^= *seed << 17;
        (*seed % n as u64) as usize
    };
    let weight = |event: Event| match event {
        Event::Exit(_)
        | Event::WriteFailed
        | Event::DriverEnds
        | Event::DeskEnds
        | Event::ExternalDoubt
        | Event::FlushFailed => 1,
        Event::StorageEnds | Event::LostBegin(_) | Event::LostPiece(_) | Event::LostFinish(_) => 2,
        Event::Begin(i) if matches!(h.clients[i], Client::Sending(_)) => 3,
        Event::LoseAnswer | Event::LostToEdit | Event::LoseOrder | Event::Refuse | Event::Abandon(_) => 6,
        _ => 60,
    };
    let mut ticket = pick(events.iter().copied().map(weight).sum());
    for event in events {
        if ticket < weight(event) {
            return event;
        }
        ticket -= weight(event);
    }
    unreachable!()
}

#[test]
fn many_saves_on_one_stream_and_across_restarts() {
    let mut counts = [0usize; 8];
    let mut longest = 0;
    for mut seed in [1, 0x8eaf_9d0b_3e13_835a, 0x96cd_312a_9311_bc29, 0x12df_239e_e211_77f9] {
        let mut state = History::new();
        let mut pair = Pair::new();
        let mut run = 0;
        for _ in 0..25_000 {
            if state.message == Message::Doubt
                || (state.clients == [Client::Gone; 2] && state.owner.is_none())
            {
                state = History::new();
                pair = Pair::new();
                run = 0;
            }
            let event = choose(&state, &mut seed);
            let before = state;
            state.apply(event);
            check_step(before, event, state);
            pair.step(&before, event, &state);
            pair.challenge(&state);
            run += 1;
            longest = longest.max(run);
            match event {
                Event::Begin(i) if matches!(before.clients[i], Client::Sending(_)) => counts[0] += 1,
                Event::Confirm => counts[1] += 1,
                Event::Compare if state.message == Message::ToDesk(Reply::Changed) => counts[2] += 1,
                Event::LoseAnswer => counts[3] += 1,
                Event::LostToEdit => counts[4] += 1,
                Event::Recover(_) => counts[5] += 1,
                Event::Exit(i) if before.owner == Some(i) => counts[6] += 1,
                _ if state.message == Message::Doubt => counts[7] += 1,
                _ => {}
            }
        }
    }
    eprintln!("longest run {longest}, counts {counts:?}");
    assert!(longest > 200);
    assert!(counts.iter().all(|&n| n >= 50));
}
