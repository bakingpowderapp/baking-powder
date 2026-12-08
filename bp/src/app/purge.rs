use super::*;
use crate::project::TRACKS;

pub(super) const PURGE_DESC: &str = "Removes every track with no clips and nothing feeding it notes, then every group left without members";

fn every(count: usize) -> u64 {
    if count >= TRACKS { u64::MAX } else { (1u64 << count) - 1 }
}

fn signals(rack: &[Row], count: usize) -> u64 {
    rack.iter().fold(0, |taken, row| match row {
        Row::Effect(slot) => slot.source().filter(|&(source, _)| source < count.min(TRACKS)).map_or(taken, |(source, _)| taken | (1 << source)),
        Row::Midi(_) | Row::Core(_) | Row::Bus(_) => taken,
    })
}

fn staying(project: &Project) -> u64 {
    let tracks = &project.tracks;
    let count = tracks.len().min(TRACKS);
    let holding = (0..count).filter(|&track| !tracks[track].group && !tracks[track].clips.is_empty()).fold(0u64, |held, track| held | (1 << track));
    let fed = (0..count).filter(|&track| tracks[track].generates() && project.fed_by(track) & holding != 0).fold(0u64, |fed, track| fed | (1 << track));
    let heard = project.returns().fold(0u64, |heard, ret| heard | signals(&ret.rack, count));
    let mut staying = (holding | fed | heard) & every(count);
    if staying == 0 && count > 0 {
        staying = 1 << (0..count).find(|&track| !tracks[track].group).unwrap_or(0);
    }
    loop {
        let mut grown = staying;
        for track in (0..count).filter(|&track| staying & (1 << track) != 0) {
            grown |= signals(&tracks[track].rack, count);
        }
        for group in (0..count).filter(|&track| tracks[track].group) {
            if project.members_of(group).into_iter().any(|member| staying & (1 << member) != 0) {
                grown |= 1 << group;
            }
        }
        grown &= every(count);
        if grown == staying {
            return staying;
        }
        staying = grown;
    }
}

pub(super) fn purged(project: &Project) -> Vec<usize> {
    let staying = staying(project);
    (0..project.tracks.len().min(TRACKS)).filter(|&track| staying & (1 << track) == 0).collect()
}

impl App {
    pub(super) fn purge_offered(&self) -> bool {
        !purged(&self.project).is_empty()
    }

    pub(super) fn purge_empty(&mut self) -> Vec<(usize, String, &'static str)> {
        let doomed: Vec<(usize, String, &'static str)> = purged(&self.project).into_iter().map(|track| (track, self.project.tracks[track].name.clone(), self.project.tracks[track].kind())).collect();
        for &(track, ..) in doomed.iter().rev() {
            self.remove_track(track);
        }
        doomed
    }
}
