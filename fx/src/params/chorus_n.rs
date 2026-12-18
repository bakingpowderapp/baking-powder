use super::*;

choice!(pub ChorusNShape { Triangle = "TRIANGLE" / "triangle", Sine = "SINE" / "sine", Saw = "SAW" / "saw", Ramp = "RAMP" / "ramp", Square = "SQUARE" / "square", HalfSine = "HALF SIN" / "half-sine", FullSine = "FULL SIN" / "full-sine", SinePulse = "SIN PULS" / "sine-pulse", Parabola = "PARABOLA" / "parabola", Trapezoid = "TRAPEZ" / "trapezoid", DoubleSaw = "DBL SAW" / "double-saw", Stair = "STAIR" / "stair", TriSaw = "TRI SAW" / "tri-saw", SoftSquare = "SOFT SQR" / "soft-square", Organ = "ORGAN" / "organ", SineCubed = "SIN CUBE" / "sine-cubed", Random = "RANDOM" / "random", Walk = "WALK" / "walk", Chaos = "CHAOS" / "chaos" });

params!(ChorusN {
    switch sync = false, "sync";
    pick division: Division = Division::Quarter, "division";
    lead rate_hz = 0.5, "rateHz", RATE_MIN_HZ..=RATE_MAX_HZ;
    lead depth = 0.5, "depth", 0.0..=ChorusN::MAX_DEPTH;
    pick shape: ChorusNShape = ChorusNShape::Triangle, "shape";
    lead center_ms = 3.5, "centerMs", ChorusN::MIN_CENTER_MS..=ChorusN::MAX_CENTER_MS;
    lead spread = 1.0, "spread", 0.0..=1.0;
    custom voices: usize = 1, "voices", "whole number 1 to 8, default 1", |p, d, f| f.lead("voices", Json::Number(p.voices as f64), p.voices == d.voices), |json, d| ChorusN::voices_of(number(json, "voices", d.voices as f64));
    lead spacing = 0.0, "spacing", 0.0..=1.0;
    lead low_cut_hz = 20.0, "lowCutHz", ChorusN::MIN_LOW_CUT_HZ..=ChorusN::MAX_LOW_CUT_HZ;
    pick low_cut_slope: Slope = Slope::Twelve, "lowCutSlopeDb";
    lead high_cut_hz = 20_000.0, "highCutHz", ChorusN::MIN_HIGH_CUT_HZ..=ChorusN::MAX_HIGH_CUT_HZ;
    pick high_cut_slope: Slope = Slope::Twelve, "highCutSlopeDb";
});

impl ChorusN {
    pub const MAX_DEPTH: f64 = 1.0;
    pub const MIN_CENTER_MS: f64 = 1.0;
    pub const MAX_CENTER_MS: f64 = 40.0;
    pub const MOST_VOICES: usize = 8;
    pub const WIDEST_FAN: f64 = 2.0;
    pub const MIN_LOW_CUT_HZ: f64 = 20.0;
    pub const MAX_LOW_CUT_HZ: f64 = 1000.0;
    pub const MIN_HIGH_CUT_HZ: f64 = 1000.0;
    pub const MAX_HIGH_CUT_HZ: f64 = 20_000.0;

    pub fn voices_of(count: f64) -> usize {
        count.round().clamp(1.0, ChorusN::MOST_VOICES as f64) as usize
    }

    pub fn alone(&self) -> bool {
        self.voices <= 1
    }
}

table! {
    pub PARAMS: ChorusN {
        RATE = "CHORUS", "RATE", field!(rate_hz), RATE_HZ;
        DEPTH = "CHORUS", "DEPTH", field!(depth), linear(0.0, ChorusN::MAX_DEPTH);
        CENTER = "CHORUS", "CENTER", field!(center_ms), log(ChorusN::MIN_CENTER_MS, ChorusN::MAX_CENTER_MS);
        SPREAD = "CHORUS", "SPREAD", field!(spread), UNIT;
        VOICES = "CHORUS", "VOICES", field!(|p| p.voices as f64, |p, v| p.voices = ChorusN::voices_of(v)), linear(1.0, ChorusN::MOST_VOICES as f64);
        SPACING = "CHORUS", "SPACING", field!(spacing), UNIT;
        LOW_CUT = "CHORUS", "LOW CUT", field!(low_cut_hz), log(ChorusN::MIN_LOW_CUT_HZ, ChorusN::MAX_LOW_CUT_HZ);
        HIGH_CUT = "CHORUS", "HIGH CUT", field!(high_cut_hz), log(ChorusN::MIN_HIGH_CUT_HZ, ChorusN::MAX_HIGH_CUT_HZ);
    }
}
