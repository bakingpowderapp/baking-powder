use super::*;

params!(Filter {
    lead low_cut_hz = 20.0, "lowCutHz", Filter::MIN_HZ..=Filter::MAX_HZ;
    pick low_cut_slope: Slope = Slope::Twelve, "lowCutSlopeDb";
    lead high_cut_hz = 20_000.0, "highCutHz", Filter::MIN_HZ..=Filter::MAX_HZ;
    pick high_cut_slope: Slope = Slope::Twelve, "highCutSlopeDb";
});

impl Filter {
    pub const MIN_HZ: f64 = 20.0;
    pub const MAX_HZ: f64 = 20_000.0;
}

table! {
    pub PARAMS: Filter {
        LOW_CUT = "FILTER", "LOW CUT", field!(low_cut_hz), log(Filter::MIN_HZ, Filter::MAX_HZ);
        HIGH_CUT = "FILTER", "HIGH CUT", field!(high_cut_hz), log(Filter::MIN_HZ, Filter::MAX_HZ);
    }
}
