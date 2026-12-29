//! More speakers than the diarizer can tell apart.
//!
//! Nemotron-3-Diarization has eight outputs, so a ninth person is spread over
//! the others. A crowded meeting is therefore diarized again in windows, each
//! with its own eight, and the speakers of all windows are joined by voice.
//!
//! The thresholds were checked on real meetings of the user's: one of 13
//! people gave the same result anywhere between 0.60 and 0.65.

use std::collections::{BTreeSet, HashMap};

use crate::managers::meeting_transcript::SpeakerSegment;
use crate::managers::voices::{normalized, similarity, VoicePrint};

/// The diarizer's number of outputs.
const DIARIZER_SPEAKERS: usize = 8;

/// Long enough to hear each voice, short enough that few people speak.
const WINDOW_SECS: f64 = 480.0;
/// A shorter rest is added to the last window.
const MIN_WINDOW_SECS: f64 = 120.0;

/// At least this similar to be one person in two windows.
const SAME_SCORE: f32 = 0.60;
/// Within a window the diarizer already told them apart: ask for more.
const SAME_WINDOW_SCORE: f32 = 0.70;
/// Less speech than this doesn't start a person of its own...
const MIN_VOICE_SECS: f32 = 8.0;
/// ...but joins the most similar one, if at least this similar.
const BRIEF_SCORE: f32 = 0.50;

/// One diarizer speaker of one window.
pub struct WindowSpeaker {
    pub window: usize,
    /// Start and end of each turn, in seconds of the whole recording.
    pub turns: Vec<(f64, f64)>,
    /// `None` when they barely speak.
    pub print: Option<VoicePrint>,
}

impl WindowSpeaker {
    /// Enough speech to know the voice.
    fn is_clear(&self) -> bool {
        self.print
            .as_ref()
            .is_some_and(|p| p.seconds >= MIN_VOICE_SECS)
    }
}

/// Whether the diarizer used all its outputs, so people may be missing.
pub fn is_crowded(segments: &[SpeakerSegment]) -> bool {
    let speakers: BTreeSet<i32> = segments
        .iter()
        .map(|s| s.speaker)
        .filter(|s| *s > 0)
        .collect();
    speakers.len() >= DIARIZER_SPEAKERS
}

/// Start and end, in seconds, of the windows of a recording.
pub fn windows(duration: f64) -> Vec<(f64, f64)> {
    let mut out = Vec::new();
    let mut start = 0.0;
    while duration - start >= WINDOW_SECS + MIN_WINDOW_SECS {
        out.push((start, start + WINDOW_SECS));
        start += WINDOW_SECS;
    }
    if duration > start {
        out.push((start, duration));
    }
    out
}

/// A person: the window speakers joined so far and their average voice.
struct Person {
    members: Vec<usize>,
    voice: Vec<f32>,
}

/// Average voice of some speakers, weighted by how much was heard of each.
fn average_voice(speakers: &[WindowSpeaker], members: &[usize]) -> Vec<f32> {
    let mut sum: Vec<f32> = Vec::new();
    for print in members.iter().filter_map(|m| speakers[*m].print.as_ref()) {
        sum.resize(print.embedding.len(), 0.0);
        for (s, v) in sum.iter_mut().zip(&print.embedding) {
            *s += v * print.seconds;
        }
    }
    normalized(sum).unwrap_or_default()
}

/// Join the speakers of all windows into people, numbered from 1 by first
/// appearance, and return their turns in order.
pub fn merge(speakers: &[WindowSpeaker]) -> Vec<SpeakerSegment> {
    let mut people: Vec<Person> = (0..speakers.len())
        .filter(|i| speakers[*i].is_clear())
        .map(|i| Person {
            members: vec![i],
            voice: average_voice(speakers, &[i]),
        })
        .collect();

    // Join the two most similar people until none are similar enough.
    loop {
        let mut best: Option<(f32, usize, usize)> = None;
        for a in 0..people.len() {
            for b in a + 1..people.len() {
                let score = similarity(&people[a].voice, &people[b].voice);
                if score < SAME_SCORE || best.is_some_and(|(top, _, _)| score <= top) {
                    continue;
                }
                let share_window = people[a].members.iter().any(|x| {
                    people[b]
                        .members
                        .iter()
                        .any(|y| speakers[*x].window == speakers[*y].window)
                });
                if !share_window || score >= SAME_WINDOW_SCORE {
                    best = Some((score, a, b));
                }
            }
        }
        let Some((_, a, b)) = best else { break };
        let joined = people.swap_remove(b);
        people[a].members.extend(joined.members);
        people[a].voice = average_voice(speakers, &people[a].members);
    }

    // Brief voices don't change the average of the person they join.
    let mut alone = Vec::new();
    for (i, speaker) in speakers.iter().enumerate() {
        if speaker.is_clear() {
            continue;
        }
        let mut nearest: Option<(f32, usize)> = None;
        if let Some(print) = &speaker.print {
            for (p, person) in people.iter().enumerate() {
                let score = similarity(&print.embedding, &person.voice);
                if score >= BRIEF_SCORE && nearest.is_none_or(|(top, _)| score > top) {
                    nearest = Some((score, p));
                }
            }
        }
        match nearest {
            Some((_, p)) => people[p].members.push(i),
            None => alone.push(vec![i]),
        }
    }

    let mut turns: Vec<(f64, f64, usize)> = Vec::new();
    let groups = people.into_iter().map(|p| p.members).chain(alone);
    for (person, members) in groups.enumerate() {
        for member in members {
            for (start, end) in &speakers[member].turns {
                turns.push((*start, *end, person));
            }
        }
    }
    turns.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.total_cmp(&b.1)));

    let mut ids: HashMap<usize, i32> = HashMap::new();
    turns
        .into_iter()
        .map(|(start, end, person)| {
            let next = ids.len() as i32 + 1;
            SpeakerSegment {
                start,
                end,
                speaker: *ids.entry(person).or_insert(next),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A voice along one axis, leaning `lean` towards another.
    fn voice(axis: usize, other: usize, lean: f32) -> Vec<f32> {
        let mut v = vec![0.0; 16];
        v[axis] = (1.0 - lean * lean).sqrt();
        v[other] += lean;
        normalized(v).unwrap()
    }

    fn speaker(window: usize, start: f64, embedding: Vec<f32>, seconds: f32) -> WindowSpeaker {
        WindowSpeaker {
            window,
            turns: vec![(start, start + seconds as f64)],
            print: Some(VoicePrint {
                embedding,
                seconds,
                cohesion: 0.9,
            }),
        }
    }

    fn ids(speakers: &[WindowSpeaker]) -> Vec<i32> {
        merge(speakers).iter().map(|s| s.speaker).collect()
    }

    #[test]
    fn a_short_rest_joins_the_last_window() {
        assert_eq!(windows(300.0), vec![(0.0, 300.0)]);
        assert_eq!(windows(590.0), vec![(0.0, 590.0)]);
        assert_eq!(windows(600.0), vec![(0.0, 480.0), (480.0, 600.0)]);
        assert_eq!(windows(1070.0), vec![(0.0, 480.0), (480.0, 1070.0)]);
        assert!(windows(0.0).is_empty());
    }

    #[test]
    fn crowded_means_every_output_was_used() {
        let segments = |n: i32| -> Vec<SpeakerSegment> {
            (0..=n)
                .map(|speaker| SpeakerSegment {
                    start: speaker as f64,
                    end: speaker as f64 + 1.0,
                    speaker,
                })
                .collect()
        };
        assert!(!is_crowded(&segments(7)));
        assert!(is_crowded(&segments(8)));
    }

    #[test]
    fn finds_more_than_eight_people() {
        // Twelve people, eight per window, four of them in both.
        let speakers: Vec<WindowSpeaker> = (0..8)
            .map(|p| speaker(0, p as f64 * 50.0, voice(p, p, 0.0), 40.0))
            .chain((4..12).map(|p| speaker(1, 480.0 + p as f64 * 50.0, voice(p, 15, 0.3), 40.0)))
            .collect();
        assert_eq!(
            ids(&speakers),
            vec![1, 2, 3, 4, 5, 6, 7, 8, 5, 6, 7, 8, 9, 10, 11, 12]
        );
    }

    #[test]
    fn one_window_needs_more_similarity() {
        // 0.65 alike: one person in two windows, two people in one.
        let first = voice(0, 0, 0.0);
        let alike = voice(1, 0, 0.65);
        assert_eq!(
            ids(&[
                speaker(0, 0.0, first.clone(), 40.0),
                speaker(1, 500.0, alike.clone(), 40.0)
            ]),
            vec![1, 1]
        );
        assert_eq!(
            ids(&[
                speaker(0, 0.0, first.clone(), 40.0),
                speaker(0, 100.0, alike, 40.0)
            ]),
            vec![1, 2]
        );
        // One person the diarizer had split.
        assert_eq!(
            ids(&[
                speaker(0, 0.0, first.clone(), 40.0),
                speaker(0, 100.0, first, 40.0)
            ]),
            vec![1, 1]
        );
    }

    #[test]
    fn brief_voices_join_or_stay_apart() {
        let silent = WindowSpeaker {
            window: 1,
            turns: vec![(700.0, 700.5)],
            print: None,
        };
        let speakers = [
            speaker(0, 0.0, voice(0, 0, 0.0), 40.0),
            speaker(0, 100.0, voice(1, 1, 0.0), 40.0),
            speaker(1, 500.0, voice(2, 1, 0.55), 3.0),
            speaker(1, 600.0, voice(3, 1, 0.30), 3.0),
            silent,
        ];
        assert_eq!(ids(&speakers), vec![1, 2, 2, 3, 4]);
        assert!(merge(&[]).is_empty());
    }

    #[test]
    fn ids_and_turns_follow_the_recording() {
        let mut late = speaker(0, 200.0, voice(0, 0, 0.0), 40.0);
        late.turns.push((90.0, 95.0));
        let early = speaker(0, 10.0, voice(1, 1, 0.0), 40.0);
        let merged = merge(&[late, early]);
        let starts: Vec<f64> = merged.iter().map(|s| s.start).collect();
        assert_eq!(starts, vec![10.0, 90.0, 200.0]);
        let ids: Vec<i32> = merged.iter().map(|s| s.speaker).collect();
        assert_eq!(ids, vec![1, 2, 2]);
    }
}
