use super::*;
use crate::project::Ceiling;

const KNOT: usize = 16;
const ATTACK_SECONDS: f64 = 0.003;
const RELEASE_SECONDS: f64 = 0.012;
const ROUNDING_ROOM: f64 = 1e-5;
const FULL_SCALE: f64 = 32_768.0;

#[derive(PartialEq)]
pub(super) struct Lid {
    first: f64,
    last: f64,
    gains: Vec<f32>,
}

fn eased(travel: f64) -> f64 {
    0.5 - 0.5 * (std::f64::consts::PI * travel).cos()
}

impl Lid {
    fn of(wave: &Wave, gain: f32, regions: &[Region], fades: Fades, ceiling: Ceiling) -> Option<Lid> {
        let (rate, channels) = (wave.rate, wave.channels);
        let first = (ceiling.from * rate).ceil().max(0.0) as usize;
        let last = ((ceiling.to * rate).ceil().max(0.0) as usize).saturating_sub(1).min(wave.frames().saturating_sub(1));
        if last <= first {
            return None;
        }
        let (smear, most) = (Span::RAMP * rate, ceiling.gain() * (1.0 - ROUNDING_ROOM));
        let allowed = |frame: usize| {
            let at = frame * channels;
            let loudest = wave.pcm[at..at + channels].iter().map(|sample| sample.unsigned_abs()).max().unwrap_or(0);
            let level = gain * shaped(regions, smear, frame as f64) * fades.gain(frame as f64 / rate) as f32;
            let heard = f64::from(loudest) / FULL_SCALE * f64::from(level);
            if heard > most { most / heard } else { 1.0 }
        };
        let knots = (last - first).div_ceil(KNOT);
        let knot_at = |knot: usize| (first + knot * KNOT).min(last);
        let floors: Vec<f64> = (0..knots).map(|knot| (knot_at(knot)..=knot_at(knot + 1)).map(allowed).fold(1.0, f64::min)).collect();
        if floors.iter().all(|&floor| floor >= 1.0) {
            return None;
        }
        let (attack, release) = (ATTACK_SECONDS * rate, RELEASE_SECONDS * rate);
        let mut gains = vec![1.0f64; knots + 1];
        for (knot, &floor) in floors.iter().enumerate().filter(|(_, floor)| **floor < 1.0) {
            let (start, end) = (knot_at(knot), knot_at(knot + 1));
            let (ramp_in, ramp_out) = (attack.min((start - first) as f64), release.min((last - end) as f64));
            let ramped = |away: f64, over: f64| floor + (1.0 - floor) * eased(away / over);
            gains[knot] = gains[knot].min(floor);
            gains[knot + 1] = gains[knot + 1].min(floor);
            for (before, gain) in gains.iter_mut().enumerate().take(knot).rev() {
                let away = (start - knot_at(before)) as f64;
                if away >= ramp_in {
                    break;
                }
                *gain = gain.min(ramped(away, ramp_in));
            }
            for (after, gain) in gains.iter_mut().enumerate().skip(knot + 2) {
                let away = (knot_at(after) - end) as f64;
                if away >= ramp_out {
                    break;
                }
                *gain = gain.min(ramped(away, ramp_out));
            }
        }
        Some(Lid { first: first as f64, last: last as f64, gains: gains.into_iter().map(|gain| gain as f32).collect() })
    }

    fn at(&self, frame: f64) -> f32 {
        if frame < self.first || frame > self.last {
            return 1.0;
        }
        let knot = (((frame - self.first) / KNOT as f64) as usize).min(self.gains.len() - 2);
        let from = self.first + (knot * KNOT) as f64;
        let to = (from + KNOT as f64).min(self.last);
        let (a, b) = (self.gains[knot], self.gains[knot + 1]);
        a + (b - a) * ((frame - from) / (to - from)) as f32
    }
}

pub(super) fn lidded(lids: &[Arc<Lid>], frame: f64) -> f32 {
    lids.iter().map(|lid| lid.at(frame)).fold(1.0, f32::min)
}

pub(super) fn same_lids(mine: &[Arc<Lid>], theirs: &[Arc<Lid>]) -> bool {
    mine.len() == theirs.len() && mine.iter().zip(theirs).all(|(a, b)| Arc::ptr_eq(a, b) || a == b)
}

struct Lidding {
    wave: Arc<Wave>,
    gain: f32,
    regions: Vec<Region>,
    fades: Fades,
    ceiling: Ceiling,
    lid: Option<Arc<Lid>>,
    used: bool,
}

#[derive(Default)]
pub(super) struct Lids(Vec<Lidding>);

impl Lids {
    pub(super) fn of(&mut self, wave: &Arc<Wave>, gain: f32, regions: &[Region], fades: Fades, ceilings: &[Ceiling]) -> Vec<Arc<Lid>> {
        ceilings.iter().filter_map(|&ceiling| self.one(wave, gain, regions, fades, ceiling)).collect()
    }

    fn one(&mut self, wave: &Arc<Wave>, gain: f32, regions: &[Region], fades: Fades, ceiling: Ceiling) -> Option<Arc<Lid>> {
        if let Some(known) = self.0.iter_mut().find(|known| Arc::ptr_eq(&known.wave, wave) && known.gain == gain && known.regions == regions && known.fades == fades && known.ceiling == ceiling) {
            known.used = true;
            return known.lid.clone();
        }
        let lid = Lid::of(wave, gain, regions, fades, ceiling).map(Arc::new);
        self.0.push(Lidding { wave: Arc::clone(wave), gain, regions: regions.to_vec(), fades, ceiling, lid: lid.clone(), used: true });
        lid
    }

    pub(super) fn sweep(&mut self) {
        self.0.retain(|known| known.used);
        for known in &mut self.0 {
            known.used = false;
        }
    }
}
