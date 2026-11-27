//! Plugin state: this version's own chunk, and the state 1.3.0 (and every JUCE version before it)
//! saved.
//!
//! Own chunk: `OPRS`, a version byte, then `id=value` lines (plain units) and `@name=value` lines for
//! the document attributes 1.3.0 kept beside the parameters (`legacyRateDefaults`, `rateChosen` and
//! the editor's look settings), so a session opened from 1.3.0 keeps them when saved again.
//!
//! 1.3.0: `VC2!`, a 32-bit size and the XML document `<Parameters ...><PARAM id=".." value=".."/>...`,
//! with plain values. Older documents are migrated as 1.3.0 migrated them: parameters added later
//! open with the value that keeps the old sound, not the new default.

use crate::params::{defaults, idx, index_of, COUNT, PARAMS};
use openplugin::core::foreign_state::xml;

const MAGIC: &[u8; 4] = b"OPRS";
const VERSION: u8 = 1;
const LEGACY_RATE: &str = "legacyRateDefaults";

#[derive(Debug, Clone, PartialEq)]
pub struct State {
    pub values: [f32; COUNT],
    /// The session predates the explicit rate choice: Legacy picks 2x for Circuit, as it did.
    pub legacy_rate_defaults: bool,
    /// Every other document attribute, as saved.
    pub attrs: Vec<(String, String)>,
}

impl Default for State {
    fn default() -> Self {
        Self { values: defaults(), legacy_rate_defaults: false, attrs: Vec::new() }
    }
}

pub fn encode(s: &State) -> Vec<u8> {
    let mut out = MAGIC.to_vec();
    out.push(VERSION);
    for (p, v) in PARAMS.iter().zip(&s.values) {
        out.extend_from_slice(format!("{}={}\n", p.id, v).as_bytes());
    }
    out.extend_from_slice(format!("@{LEGACY_RATE}={}\n", u8::from(s.legacy_rate_defaults)).as_bytes());
    // A value with a line break cannot be written as a line; 1.3.0 never stored one.
    for (k, v) in s.attrs.iter().filter(|(k, v)| !k.contains(['\n', '=']) && !v.contains('\n')) {
        out.extend_from_slice(format!("@{k}={v}\n").as_bytes());
    }
    out
}

/// The state in either format, or `None` when the bytes are neither (nothing is applied then).
pub fn decode(data: &[u8]) -> Option<State> {
    match data.strip_prefix(MAGIC) {
        Some(body) => decode_own(body),
        None => decode_juce(data),
    }
}

fn decode_own(body: &[u8]) -> Option<State> {
    let (&version, text) = body.split_first()?;
    if version != VERSION {
        return None;
    }
    let mut s = State::default();
    for line in std::str::from_utf8(text).ok()?.lines() {
        let (id, v) = line.split_once('=')?;
        if let Some(name) = id.strip_prefix('@') {
            if name == LEGACY_RATE {
                s.legacy_rate_defaults = v == "1";
            } else {
                s.attrs.push((name.to_owned(), v.to_owned()));
            }
        } else if let Some(i) = index_of(id) {
            s.values[i] = PARAMS[i].clamp(v.parse().ok()?);
        }
    }
    Some(s)
}

/// `VC2!`, size, XML. The XML is taken from the first `<` near the front to the last `>`.
fn decode_juce(data: &[u8]) -> Option<State> {
    let body = data.strip_prefix(b"VC2!")?;
    let start = body.iter().position(|b| *b == b'<')?;
    let end = body.iter().rposition(|b| *b == b'>')?;
    if start > 16 || end <= start {
        return None;
    }
    let root = xml::parse(&body[start..=end]).ok()?;
    if root.name != "Parameters" {
        return None;
    }
    let mut stored: [Option<f32>; COUNT] = [None; COUNT];
    for param in root.children_named("PARAM") {
        let (Some(id), Some(v)) = (param.attr("id"), param.attr("value").and_then(|v| v.trim().parse::<f32>().ok())) else {
            return None;
        };
        if let Some(i) = index_of(id) {
            stored[i] = Some(PARAMS[i].clamp(v));
        }
    }
    // 1.3.0's migrations, in its order.
    // Old stereo gain settings applied to both channels.
    for (right, left) in [(idx::INPUT_R, idx::INPUT), (idx::OUTPUT_R, idx::OUTPUT)] {
        stored[right] = stored[right].or(stored[left]);
    }
    // Added later, absent in older sessions: off (and 20 Hz), the Legacy meters, the HQ engine.
    for i in [idx::CUTS, idx::LINK, idx::MONO, idx::METER_MODE, idx::GAIN_COMPENSATION, idx::METER_TYPE, idx::METER_AES, idx::METER_WEIGHTING, idx::ENGINE] {
        stored[i] = stored[i].or(Some(0.0));
    }
    stored[idx::MONO_FREQ] = stored[idx::MONO_FREQ].or(Some(20.0));
    // Sessions from before the rate choice keep their Legacy rate rule.
    let missing_rate = stored[idx::OVERSAMPLING].is_none();
    stored[idx::OVERSAMPLING] = stored[idx::OVERSAMPLING].or(Some(0.0));
    let mut s = State::default();
    for (v, x) in s.values.iter_mut().zip(stored) {
        if let Some(x) = x {
            *v = x;
        }
    }
    for (k, v) in &root.attrs {
        if k == LEGACY_RATE {
            s.legacy_rate_defaults = matches!(v.trim(), "1" | "true");
        } else {
            s.attrs.push((k.clone(), v.clone()));
        }
    }
    s.legacy_rate_defaults |= missing_rate;
    Some(s)
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAPTURE: &str = concat!(env!("CARGO_MANIFEST_DIR"), "/qa/2026-11-26-rust-port/capture");

    fn capture(path: &str) -> Vec<u8> {
        std::fs::read(format!("{CAPTURE}/{path}")).expect("captured 1.3.0 state")
    }

    #[test]
    fn own_state_round_trips() {
        let mut s = State::default();
        s.values[idx::HIGH_PASS] = 123.5;
        s.values[idx::TYPE] = 4.0;
        s.legacy_rate_defaults = true;
        s.attrs = vec![("rateChosen".into(), "1".into()), ("knobStyle".into(), "N7".into())];
        let bytes = encode(&s);
        assert_eq!(decode(&bytes), Some(s));
        assert_eq!(encode(&decode(&bytes).unwrap()), bytes, "a resave is byte for byte");
        assert_eq!(decode(b"junk"), None);
        assert_eq!(decode(b"OPRS\x09"), None, "an unknown version is refused");
        assert_eq!(decode(b"OPRS\x01preampGain=x\n"), None, "a damaged value refuses the whole state");
    }

    /// The states 1.3.0 saved in the capture (CLAP and VST3) load with their values.
    #[test]
    fn states_of_1_3_0_load() {
        let set = decode(&capture("openpreamp.clap.blobs/001-set.clap-state.bin")).expect("1.3.0 state is read");
        assert_eq!(set.values[idx::TYPE], 4.0, "A-Type");
        assert_eq!(set.values[idx::INPUT_R], 6.0);
        assert!((set.values[idx::HIGH_PASS] - 68.068).abs() < 1e-3);
        assert_eq!(set.values[idx::ENGINE], 1.0);
        assert_eq!(set.values[idx::OVERSAMPLING], 3.0);
        assert_eq!(set.values[idx::MS], 1.0);
        assert_eq!(set.values[idx::METER_TYPE], 1.0, "VU, stored");
        assert!(!set.legacy_rate_defaults);
        assert_eq!(set.attrs, [("rateChosen".to_owned(), "1".to_owned())]);
        let vst3 = decode(&capture("openpreamp.vst3.blobs/001-set.vst3-component.bin")).unwrap();
        assert_eq!(vst3, set, "the same document in the VST3 component state");
        assert_eq!(decode(&capture("openpreamp.clap.blobs/000-default.clap-state.bin")).unwrap().values, defaults());
        let bytes = capture("openpreamp.clap.blobs/001-set.clap-state.bin");
        assert_eq!(decode(&bytes[..bytes.len() / 2]), None, "a damaged document changes nothing");
    }

    #[test]
    fn older_sessions_are_migrated_as_1_3_0_did() {
        let old = b"VC2!\0\0\0\0<Parameters><PARAM id=\"preampGain\" value=\"6\"/><PARAM id=\"outputGain\" value=\"-3\"/></Parameters>";
        let s = decode(old).unwrap();
        assert_eq!((s.values[idx::INPUT_R], s.values[idx::OUTPUT_R]), (6.0, -3.0), "right gains copied from the old shared ones");
        assert_eq!(s.values[idx::CUTS], 0.0, "cuts did not exist: off");
        assert_eq!(s.values[idx::METER_TYPE], 0.0, "Legacy meters");
        assert_eq!(s.values[idx::OVERSAMPLING], 0.0, "Legacy rate");
        assert!(s.legacy_rate_defaults);
        assert_eq!(s.values[idx::TYPE], 1.0, "absent before the migrations existed: the default");
    }
}
