//! The 24 parameters of OpenPreamp 1.3.0, in its order, with its identity and value space so its
//! sessions and automation keep working (read from the 1.3.0 bundles with `openplugin-port scan`):
//!
//! - ids: the string ids in AAX; in CLAP, VST3 and Audio Unit 1.3.0's hash of the string id (CLAP the
//!   full 32 bits, VST3 and Audio Unit the low 31);
//! - values: 1.3.0 showed hosts 0..1 travel for every continuous parameter, and CLAP also for choices
//!   (switches are 0..1 either way);
//! - travel: the gain trims in 0.1 dB steps, the cut and mono-maker frequencies skewed to put 1 kHz and
//!   100 Hz at mid travel.

use openplugin::prelude::*;

/// 1.3.0's hash of a parameter's string id: h = 31 h + c over the characters.
pub const fn host_hash(id: &str) -> u32 {
    let b = id.as_bytes();
    let mut h: u32 = 0;
    let mut i = 0;
    while i < b.len() {
        h = h.wrapping_mul(31).wrapping_add(b[i] as u32);
        i += 1;
    }
    h
}

/// Positions in [`PARAMS`].
pub mod idx {
    pub const TYPE: usize = 0;
    pub const PAD: usize = 1;
    pub const INPUT: usize = 2;
    pub const BYPASS: usize = 3;
    pub const CIRCUIT: usize = 4;
    pub const OUTPUT: usize = 5;
    pub const HQ: usize = 6;
    pub const METER_SOURCE: usize = 7;
    pub const INPUT_R: usize = 8;
    pub const OUTPUT_R: usize = 9;
    pub const MS: usize = 10;
    pub const HIGH_PASS: usize = 11;
    pub const LOW_PASS: usize = 12;
    pub const CUTS: usize = 13;
    pub const LINK: usize = 14;
    pub const MONO: usize = 15;
    pub const MONO_FREQ: usize = 16;
    pub const METER_MODE: usize = 17;
    pub const ENGINE: usize = 18;
    pub const OVERSAMPLING: usize = 19;
    pub const GAIN_COMPENSATION: usize = 20;
    pub const METER_TYPE: usize = 21;
    pub const METER_AES: usize = 22;
    pub const METER_WEIGHTING: usize = 23;
}

pub const COUNT: usize = 24;

/// `preampType` choices; Off sits before A-Type so older sessions keep their indices.
pub const TYPE_OFF: usize = 3;
pub const TYPE_A: usize = 4;

/// `setSkewForCentre` of 1.3.0's ranges: ln 0.5 / ln((centre - min) / (max - min)).
const CUT_SKEW: f32 = 0.229_904_55;
const MONO_SKEW: f32 = 0.386_852_8;

/// One decimal: the value travels as a normalized `f32`, which cannot hold the three decimals 1.3.0
/// printed, so that text did not read back to itself (clap-validator `param-conversions`).
fn hz_text(v: f32) -> String {
    format!("{v:.1}")
}
fn hz_parse(t: &str) -> Option<f32> {
    t.trim().trim_end_matches("Hz").trim().parse().ok()
}

const fn pinned(p: ParamInfo) -> ParamInfo {
    let hash = host_hash(p.id);
    let space = match p.unit {
        Unit::Toggle => HostSpace::PLAIN,
        Unit::Choice => HostSpace::CLAP,
        _ => HostSpace::CLAP.union(HostSpace::SHELLS),
    };
    p.with_normalized_in(space).with_clap_id(hash).with_vst3_id(hash & 0x7fff_ffff).with_au_id(hash & 0x7fff_ffff)
}

const fn toggle(id: &'static str, name: &'static str, on: bool) -> ParamInfo {
    pinned(ParamInfo::new(id, name, 0.0, 1.0, if on { 1.0 } else { 0.0 }, Unit::Toggle))
}

const fn choice(id: &'static str, name: &'static str, choices: &'static [&'static str], default: usize) -> ParamInfo {
    pinned(ParamInfo::new(id, name, 0.0, (choices.len() - 1) as f32, default as f32, Unit::Choice).with_choices(choices))
}

/// A trim in 0.1 dB steps.
const fn trim(id: &'static str, name: &'static str, min: f32, max: f32) -> ParamInfo {
    pinned(ParamInfo::new(id, name, min, max, 0.0, Unit::Db).with_steps(((max - min) * 10.0) as u32 + 1))
}

const fn freq(id: &'static str, name: &'static str, min: f32, max: f32, default: f32, skew: f32) -> ParamInfo {
    pinned(ParamInfo::new(id, name, min, max, default, Unit::Hz).with_taper(Taper::Skew(Skew::new(skew))).with_text(hz_text, hz_parse))
}

pub static PARAMS: [ParamInfo; COUNT] = [
    choice("preampType", "Preamp Type", &["Brit", "N-Type", "FSF", "Off", "A-Type"], 1),
    choice("preampPad", "Preamp Pad", &["-20 dB", "Unity", "+10 dB"], 1),
    trim("preampGain", "Preamp Gain", -12.0, 24.0),
    toggle("preampBypass", "Preamp Bypass", false),
    toggle("preampCircuit", "Modeled Preamp", true),
    trim("outputGain", "Output Gain", -24.0, 24.0),
    toggle("hqMode", "Legacy 4x Oversampling", false),
    choice("meterSource", "VU Source", &["Input", "Output"], 1),
    trim("preampGainR", "Right / Side Input Gain", -12.0, 24.0),
    trim("outputGainR", "Right / Side Output Gain", -24.0, 24.0),
    toggle("midSide", "Mid / Side", false),
    freq("highPass", "High Pass", 20.0, 20000.0, 20.0, CUT_SKEW),
    freq("lowPass", "Low Pass", 20.0, 20000.0, 20000.0, CUT_SKEW),
    toggle("cutsEnabled", "Input Cuts", true),
    toggle("channelLink", "Link L/R Gains", false),
    toggle("monoMakerEnabled", "Mono Maker", false),
    freq("monoMakerFrequency", "Mono Maker Frequency", 20.0, 500.0, 20.0, MONO_SKEW),
    choice("meterMode", "Meter Mode", &["Peak", "RMS"], 0),
    choice("circuitEngine", "Circuit Engine", &["HQ", "Circuit"], 0),
    choice("preampOversampling", "Preamp Oversampling", &["Legacy", "1x", "2x", "4x"], 2),
    toggle("gainCompensation", "Input / Output Gain Compensation", false),
    choice("meterType", "Meter Type", &["Legacy", "VU", "RMS", "K-12", "K-14", "K-20", "DIN", "Nordic", "BBC", "EBU", "Peak"], 1),
    toggle("meterAES17", "RMS +3", false),
    choice("meterWeighting", "RMS Weighting", &["None", "A", "B", "C", "D", "K"], 0),
];

pub fn index_of(id: &str) -> Option<usize> {
    PARAMS.iter().position(|p| p.id == id)
}

pub fn defaults() -> [f32; COUNT] {
    std::array::from_fn(|i| PARAMS[i].default)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The ids the 1.3.0 bundles report (CLAP full, VST3 and Audio Unit masked), spot-checked.
    #[test]
    fn ids_are_those_of_1_3_0() {
        assert_eq!(host_hash("preampType"), 2_919_275_291);
        assert_eq!(host_hash("preampType") & 0x7fff_ffff, 771_791_643);
        assert_eq!(host_hash("circuitEngine"), 4_256_732_043);
        assert_eq!(host_hash("meterWeighting"), 264_765_665);
        assert_eq!(openplugin::core::identity::check_pins(&crate::OpenPreamp::default()), []);
    }

    /// 1.3.0's normalized travel at the points the scan sampled.
    #[test]
    fn travel_matches_1_3_0() {
        let p = &PARAMS[idx::HIGH_PASS];
        assert!((p.from_normalized(0.25) - 68.068).abs() < 0.05);
        assert!((p.from_normalized(0.5) - 1000.0).abs() < 0.5);
        assert!((p.from_normalized(0.75) - 5736.866).abs() < 1.0);
        let m = &PARAMS[idx::MONO_FREQ];
        assert!((m.from_normalized(0.25) - 33.333).abs() < 0.02);
        assert!((m.from_normalized(0.75) - 248.181).abs() < 0.1);
        assert_eq!(PARAMS[idx::INPUT].to_normalized(0.0), 1.0 / 3.0);
        assert!((PARAMS[idx::INPUT].clamp(1.234) - 1.2).abs() < 1e-5, "0.1 dB steps");
        assert_eq!(PARAMS[idx::OVERSAMPLING].to_normalized(2.0), 2.0 / 3.0);
        assert_eq!(hz_text(20.0), "20.0");
        // Text reads back to the same text over the whole travel of each frequency parameter.
        for p in [&PARAMS[idx::HIGH_PASS], &PARAMS[idx::LOW_PASS], &PARAMS[idx::MONO_FREQ]] {
            for i in 0..=10_000 {
                let t = hz_text(p.from_normalized(i as f32 / 10_000.0));
                let back = p.from_normalized(p.to_normalized(hz_parse(&t).unwrap()));
                assert_eq!(hz_text(back), t, "{}", p.name);
            }
        }
    }
}
