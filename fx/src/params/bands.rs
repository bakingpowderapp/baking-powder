use super::*;
use std::fmt::Debug;

pub trait Stage: Copy + PartialEq + Debug + 'static {
    const DEFAULT: Self;
    const KEY: &'static str;
    fn fields(&self, default: &Self, fields: &mut Fields);
    fn from_json(json: Option<&Json>, default: Self) -> Self;
    fn manual(default: &Self, prefix: &str, describe: &dyn Fn(&str) -> String, fields: &mut Fields);
    fn reacts(&self) -> bool;
    fn describe(key: &str) -> Option<&'static str>;

    fn parted(self) -> Self {
        self
    }
}

macro_rules! stage {
    ($stage:ident, $key:literal, $reacts:expr, $describe:expr) => {
        impl $crate::params::bands::Stage for $stage {
            const DEFAULT: $stage = $stage::DEFAULT;
            const KEY: &'static str = $key;

            fn fields(&self, default: &$stage, fields: &mut Fields) {
                $stage::fields(self, default, fields)
            }

            fn from_json(json: Option<&Json>, default: $stage) -> $stage {
                $stage::from_json(json, default)
            }

            fn manual(default: &$stage, prefix: &str, describe: &dyn Fn(&str) -> String, fields: &mut Fields) {
                $stage::manual(default, prefix, describe, fields)
            }

            fn reacts(&self) -> bool {
                let reacts: fn(&$stage) -> bool = $reacts;
                reacts(self)
            }

            fn describe(key: &str) -> Option<&'static str> {
                let describe: fn(&str) -> Option<&'static str> = $describe;
                describe(key)
            }
        }
    };
}

pub(crate) use stage;

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Band<S> {
    pub on: bool,
    pub solo: bool,
    pub mute: bool,
    pub input_db: f64,
    pub output_db: f64,
    pub wet: f64,
    pub stage: S,
}

impl<S: Stage> Band<S> {
    pub const DEFAULT: Band<S> = Band { on: true, solo: false, mute: false, input_db: 0.0, output_db: 0.0, wet: 1.0, stage: S::DEFAULT };
    const INPUT_DB: std::ops::RangeInclusive<f64> = -24.0..=24.0;
    const OUTPUT_DB: std::ops::RangeInclusive<f64> = -24.0..=12.0;

    fn fields(&self, default: &Band<S>, fields: &mut Fields) {
        fields.flag("on", self.on, default.on);
        fields.flag("solo", self.solo, default.solo);
        fields.flag("mute", self.mute, default.mute);
        fields.number("inputDb", self.input_db, default.input_db);
        fields.number("outputDb", self.output_db, default.output_db);
        fields.number("wet", self.wet, default.wet);
        if S::KEY.is_empty() {
            self.stage.fields(&default.stage, fields);
        } else {
            fields.nested(S::KEY, |inner| self.stage.fields(&default.stage, inner));
        }
    }

    fn from_json(json: Option<&Json>, default: Band<S>) -> Band<S> {
        Band {
            on: flag(json, "on", default.on),
            solo: flag(json, "solo", default.solo),
            mute: flag(json, "mute", default.mute),
            input_db: number(json, "inputDb", default.input_db).clamp(*Self::INPUT_DB.start(), *Self::INPUT_DB.end()),
            output_db: number(json, "outputDb", default.output_db).clamp(*Self::OUTPUT_DB.start(), *Self::OUTPUT_DB.end()),
            wet: number(json, "wet", default.wet).clamp(0.0, 1.0),
            stage: S::from_json(if S::KEY.is_empty() { json } else { json.and_then(|json| json.get(S::KEY)) }, default.stage),
        }
    }

    fn manual(default: &Band<S>, describe: &dyn Fn(&str) -> String, fields: &mut Fields) {
        fields.manual("on", either(default.on), &describe("on"));
        fields.manual("solo", either(default.solo), &describe("solo"));
        fields.manual("mute", either(default.mute), &describe("mute"));
        fields.manual("inputDb", bounded(default.input_db, Self::INPUT_DB, false), &describe("inputDb"));
        fields.manual("outputDb", bounded(default.output_db, Self::OUTPUT_DB, false), &describe("outputDb"));
        fields.manual("wet", bounded(default.wet, 0.0..=1.0, false), &describe("wet"));
        if S::KEY.is_empty() {
            S::manual(&default.stage, "", describe, fields);
        } else {
            fields.whole(S::KEY, |inner| S::manual(&default.stage, &format!("{}.", S::KEY), describe, inner));
        }
    }

    pub fn reacts(&self) -> bool {
        self.on && self.stage.reacts()
    }

    pub fn engaged(&self) -> bool {
        self.mute || self.solo || self.on
    }
}

fn lfo_description(key: &str) -> Option<&'static str> {
    Some(match key {
        "sync" => "use the tempo division instead of rateHz",
        "division" => "synced LFO division",
        "rateHz" => "LFO rate",
        "spread" => "left/right LFO phase offset",
        "startPhase" => "LFO phase at beat 0",
        "width" => "wet width",
        "dry" => "dry kept as wet rises; 0 crossfades, 1 keeps full dry",
        _ => return None,
    })
}

fn band_description<S: Stage>(key: &str) -> String {
    let (stage, inner) = key.split_once('.').unwrap_or(("", key));
    String::from(match (stage, inner) {
        ("", "on") => "off passes the band's range through",
        ("", "solo") => "hear this band alone",
        ("", "mute") => "silence the band's range",
        ("", "inputDb") => "band input gain",
        ("", "outputDb") => "band output gain after the stage",
        ("", "wet") => "the band's share of the row's wet",
        ("", _) => S::describe(inner).unwrap_or(""),
        _ => lfo_description(inner).or_else(|| S::describe(inner)).unwrap_or(""),
    })
}

fn bands_manual<S: Stage>() -> Json {
    let mut fields = Fields::new();
    Band::<S>::manual(&Band::DEFAULT, &band_description::<S>, &mut fields);
    Json::Array(vec![Json::from(format!("{SPLIT_BANDS} bands, low to high; bandCount selects active bands")), fields.into_json()])
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Bands<S> {
    pub band_count: usize,
    pub crossovers_hz: [f64; SPLIT_BANDS - 1],
    pub slope: FreakSlope,
    pub bands: [Band<S>; SPLIT_BANDS],
}

impl<S: Stage> Bands<S> {
    pub const MIN_CROSSOVER_HZ: f64 = 30.0;
    pub const MAX_CROSSOVER_HZ: f64 = 20_000.0;
    pub const CROSSOVER_RATIO: f64 = 1.2;
    pub const DEFAULT: Bands<S> = Bands { band_count: 1, crossovers_hz: [120.0, 800.0, 5000.0], slope: FreakSlope::Linkwitz, bands: [Band::DEFAULT; SPLIT_BANDS] };
    pub const LEVELS: [BandLevels<Bands<S>>; SPLIT_BANDS] = [levels::<S, 0>("BAND 1"), levels::<S, 1>("BAND 2"), levels::<S, 2>("BAND 3"), levels::<S, 3>("BAND 4")];
    pub const CROSSOVERS: [Param<Bands<S>>; SPLIT_BANDS - 1] = [crossover::<S, 0>("BAND 2"), crossover::<S, 1>("BAND 3"), crossover::<S, 2>("BAND 4")];

    pub fn fields(&self, default: &Bands<S>, fields: &mut Fields) {
        fields.number("bandCount", self.band_count as f64, default.band_count as f64);
        if self.crossovers_hz != default.crossovers_hz {
            fields.push("crossoversHz", Json::Array(self.crossovers_hz.iter().map(|hz| Json::Number(*hz)).collect()));
        }
        fields.name("crossoverSlope", self.slope.name(), default.slope.name());
        if self.bands != default.bands {
            fields.push("bands", Json::Array(self.bands.iter().zip(&default.bands).map(|(band, default)| nested(|fields| band.fields(default, fields))).collect()));
        }
    }

    pub fn from_json(json: Option<&Json>, default: Bands<S>) -> Bands<S> {
        let mut bands = default.bands;
        for (slot, item) in bands.iter_mut().zip(items(json, "bands")) {
            *slot = Band::from_json(Some(item), Band::DEFAULT);
        }
        Bands {
            band_count: number(json, "bandCount", default.band_count as f64).clamp(1.0, SPLIT_BANDS as f64) as usize,
            crossovers_hz: crossovers(json, default.crossovers_hz, Self::MIN_CROSSOVER_HZ, Self::MAX_CROSSOVER_HZ),
            slope: name(json, "crossoverSlope").and_then(FreakSlope::from_name).unwrap_or(default.slope),
            bands,
        }
    }

    pub fn manual(default: &Bands<S>, prefix: &str, describe: &dyn Fn(&str) -> String, fields: &mut Fields) {
        let about = |key: &str| describe(&format!("{prefix}{key}"));
        fields.manual("bandCount", Json::from(format!("whole number 1 to {SPLIT_BANDS}, default {}: bands in use, from the lowest; takes no lane", default.band_count)), &about("bandCount"));
        fields.manual("crossoversHz", Json::from("3 numbers in Hz, 30 to 20000, each at least 1.2 times the one below; default 120, 800, 5000"), &about("crossoversHz"));
        fields.manual("crossoverSlope", one_of(FreakSlope::KEYS, default.slope.name()), &about("crossoverSlope"));
        fields.manual("bands", bands_manual::<S>(), &about("bands"));
    }

    pub fn count(&self) -> usize {
        self.band_count.clamp(1, SPLIT_BANDS)
    }

    pub fn engaged(&self) -> bool {
        self.bands[..self.count()].iter().any(Band::engaged)
    }

    pub fn reacts(&self) -> bool {
        self.bands[..self.count()].iter().any(Band::reacts)
    }

    pub fn latency(&self, sample_rate: f64) -> usize {
        if self.slope == FreakSlope::Linear && self.count() > 1 { sdk::dsp::crossover::half(sample_rate) } else { 0 }
    }
}

bank!(pub BandLevels<P> { input, output, wet });

const fn levels<S: Stage, const N: usize>(band: &'static str) -> BandLevels<Bands<S>> {
    BandLevels {
        input: Param::new(band, "INPUT", field!(bands[N].input_db), linear(-24.0, 24.0)),
        output: Param::new(band, "OUTPUT", field!(bands[N].output_db), linear(-24.0, 12.0)),
        wet: Param::new(band, "WET", field!(bands[N].wet), UNIT),
    }
}

const fn crossover<S: Stage, const N: usize>(band: &'static str) -> Param<Bands<S>> {
    Param::new(band, "CROSSOVER", field!(crossovers_hz[N]), log(Bands::<S>::MIN_CROSSOVER_HZ, Bands::<S>::MAX_CROSSOVER_HZ))
}
