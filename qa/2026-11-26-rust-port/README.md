# OpenPreamp on OpenPluginSDK: port evidence, 2026-11-26

The Rust crate at the repository root (`Cargo.toml`, `src/`) against the JUCE 1.3.0 build
(`build-release/OpenPreamp_artefacts/Release`, commit 326a8e9), on an Apple Silicon Mac, 48 kHz,
blocks of 512. OpenPluginSDK 6d33f2c (`/Volumes/Developer 2/Dependencies`). DSP only: the port has no editor yet (hosts show their own
parameter view).

## Identity and session format

- `openplugin-port scan` of both CLAP builds: the same 24 parameter ids (1.3.0's 31-hash of the
  string id), names, 0..1 ranges, defaults and step counts. VST3 and Audio Unit use the low 31 bits,
  AAX the string ids. Class and format ids are pinned to 1.3.0's: VST3 `ABCDEF01 9182FAEB OPre OpPr`,
  AU `OpPr`/`OPre`, AAX `OPre`/`OpPr`, `jcbb` mono and `jccc` stereo, CLAP `com.opengrid.openpreamp`,
  LV2 `https://github.com/MistaMin/OpenPreamp`.
- `capture/` holds the CLAP and VST3 states 1.3.0 saved (default, and after setting A-Type, +6 dB
  right input, 68 Hz high pass, the Circuit engine, 4x and M/S). `src/state.rs` tests that they load
  with those values, and that older documents are migrated as 1.3.0 migrated them.
- Differences a host can see: value text prints units (`6.0 dB` for `6.0`), and a CLAP choice
  value exactly halfway between two choices rounds up (1.3.0 rounded half to even). VST3 host bypass is
  the SDK's own parameter (`BYPS`), not JUCE's (`byps`), so automation of the host bypass switch saved
  in a 1.3.0 VST3 session does not reach it.
- Oversampling choice: while nobody had picked a rate (`rateChosen="0"`), 1.3.0 re-picked it at
  every activation (2x for HQ, 1x for Circuit), so a session saved at 2x after switching to Circuit
  reopened at 1x. The port plays the stored rate. `rateChosen` and the editor's look attributes are
  kept in the state for a later editor.
- Sessions go one way: the port opens 1.3.0's sessions, but 1.3.0 cannot open a session the port
  saved. The SDK's CLAP and VST3 shells write their own header (the parameter values, then the
  plugin's chunk), so no chunk format would make it readable by 1.3.0; that needs the shells to
  write the bare chunk.

## Sound: null test against 1.3.0 (`null_matrix.sh`)

`openplugin-port null`, outputs aligned by each plugin's reported latency, tolerance 1e-4.

| Case | Result |
| --- | --- |
| Brit, N-Type, FSF, A-Type, each as Standard (ADAA), HQ netlist and Circuit, at 1x, +12 dB drive | null, -153 to -194 dB RMS (Standard N-Type: see below) |
| Off; Legacy rate; bypass | null, -185 dB or exact |
| M/S + mono maker 150 Hz + cuts 120 Hz / 8 kHz + right/side trim; L/R link + mono maker + pad | null, -157 dB and -183 dB |
| HQ Brit with M/S at 1x | null, -155 dB |
| Output gain change | differs during the 10 ms gain ramp only (1.3.0 ramps 60 samples of latency earlier relative to the aligned audio) |
| 2x and 4x | do not null: the anti-alias filters are the SDK's designs (2x minimum phase, 4x Kaiser linear phase) where 1.3.0 used JUCE's (2x polyphase IIR, 4x equiripple FIR), so the phase differs. Harmonic levels of a 1 kHz tone (H1 to H7; HQ N-Type 2x, HQ Brit and FSF 4x, Standard FSF 2x, Circuit A-Type 4x) differ by exactly 1.3.0's padding low pass below: +0.02 dB at 1 kHz to +0.95 dB at 7 kHz at 4x, +0.01 to +0.47 dB at 2x. (Measured before ADAA was turned on at 2x and 4x, below.) |

**Standard N-Type no longer nulls on hot material (2026-11-27).** Its two transistor feedback loops
are now read from a table of the loop equation's exact root, built once per process. 1.3.0 ran 5
warm-started Newton steps per loop per sample (about 60 `exp` a sample), which stops short of the
root on hot input (equation error up to 0.49 at 1x, output error up to 3 mV). Against the port before
the change (+12 dB trim, -6 dBFS sweep plus noise): residual -68 dB at 1x, -92 dB at 2x, -96 dB at 4x.
Harmonics, aliasing and the top end are unchanged (`adaa/matrix-final.txt`); CPU at 4x with ADAA
fell from 38.8 % to 2.8 % of a core (mono). Every other setting is unchanged (bit-identical, or
-276 dB for Standard FSF at 4x, where the half-band filter's zero taps are now skipped).

**1.3.0 loses top end at 2x and 4x; the port does not.** 1.3.0 pads every path to the 4x latency
with a linearly interpolated fractional delay. At 2x and 4x that fraction is not zero, and the
interpolation is a low pass. Measured with -40 dBFS noise, Standard N-Type, cuts at their defaults:

| Path | 1 kHz | 5 kHz | 10 kHz | 15 kHz | 20 kHz |
| --- | --- | --- | --- | --- | --- |
| 1.3.0 2x | -0.01 | -0.22 | -0.85 | -1.83 | -5.56 |
| 1.3.0 4x | -0.02 | -0.48 | -2.02 | -5.22 | -14.77 |
| port 1x, 2x, 4x; 1.3.0 1x | 0.00 | 0.00 | -0.01 | -0.11 | -3.02 |

(-3 dB at 20 kHz is the default 20 kHz low cut.) The 4x row is a half-sample linear interpolation
(-2.01 dB at 10 kHz). HQ runs at 2x by default, so a 1.3.0 session sounds slightly brighter in the
port. The port pads with whole samples. Reproducing 1.3.0 would mean adding that low pass on purpose.

Latency: 1.3.0 reports 60 samples, the port 71 (its 4x filter is longer); both report the same value
for every setting.

Decision (owner, 2026-11-26): keep the SDK's oversampling filters and the flat whole-sample padding.

## ADAA: on at every rate; Standard residual with the knee blend, Circuit per model

Decision (owner, 2026-11-26): ADAA stays on at 2x and 4x for the Standard and Circuit models (1.3.0 ran
it at 1x only; the HQ netlists have none, see below). The Circuit engine's ADAA tables are built at
every rate.

Which ADAA. The SDK's `ResidualAdaa1` (tanh only, f32) and `Adaa2Taylor` (one cubic clipper) do not
cover OpenPreamp's curves (transistor legs, rail limiter, transformer cores, the FSF mixture), so the
choice is between methods on our own generic stage:

- Standard, every rate: residual first order with the knee blend (`adaa::Residual`), as 1.3.0.
- Circuit at 1x: 1.3.0's method (identity unaveraged, residual averaged), so 1x nulls against 1.3.0.
- Circuit at 2x and 4x (2026-11-27, per model): plain first-order ADAA, the mean of the whole curve
  (identity included) over the line between two samples, so nothing can pass around the clipper. The
  mean alone drops a clean top end (cos(w/2) per stage: -4.0 dB at 20 kHz at 2x over both stages,
  -0.9 dB at 4x). Two one-pole filters per stage, one before and one after the clip, restore it;
  together they are (1 + p) / (1 + p z^-1), p = 0.9 at 2x and 0.8 at 4x, which also takes back the
  mean's half sample of delay. The share of the correction placed before the clip is set per model
  and stage (`PRE_SHARE` in `src/dsp/reduced.rs`) and switches with the model
  (`Kernel::configure` clears all of it):
  - Brit, N-Type, A-Type: all before the first clip, all after the second. Any boost between the two
    clips drives the second one harder and aliases more (A-Type 4x: -84.1 dB against -71.1 dB with
    an even split; Brit 2x: -57.9 against -54.3 dB).
  - FSF: two thirds before the first clip and one third after it. Its second stage stays linear
    (rail 8.0), and this split leaves a hot top end exactly where it is without ADAA (0.00 to -0.03 dB
    at the same rate); alias -46.6 / -74.9 dB at 2x / 4x.

  What was wrong with the two earlier methods (`adaa/circuit-hot-tone.txt`, tested one at a time):
  - 1.3.0's method averages the residual but not the identity, so in saturation they stop cancelling
    at high frequencies: 18 kHz at +12 dBFS into the model came out up to 5.2 dB louder at 2x and
    2.3 dB at 4x than the 4x reference without ADAA (still +8.3 dB at 1x, as 1.3.0).
  - The blended residual (0.8 dB at 2x, 0.15 dB at 4x) lost the aliasing: Circuit N-Type's clips are
    biased, so their residual is not monotonic, the bracket check rejected good means and fell back
    to the unaveraged value (N-Type 4x, worst tone: -68.0 dB; without the check -73.1; without the
    check and the knee blend -112.8). The knee blend costs the rest (FSF 4x -61.9 dB, -77.8 without
    it), and a knee of 0.15 or 0.6 only trades aliasing against the hot top end. The small-step
    fallback matters only near the floor (FSF 4x at 3 kHz: -104.5 to -125.8 dB).

Measured with `examples/adaa_matrix.rs` (plugin core, 48 kHz, tones driven to +6 dBFS; alias = folded
energy re the fundamental, worst of 3, 7 and 12 kHz; `adaa/matrix-per-model.txt`; Standard is unchanged
from `adaa/matrix-final.txt`):

| Standard, worst alias dB | 1x off / on | 2x off / on | 4x off / on |
| --- | --- | --- | --- |
| Brit | -14.5 / -31.4 | -36.9 / -51.7 | -53.6 / -75.3 |
| N-Type | -15.8 / -33.7 | -48.1 / -52.5 | -72.5 / -94.6 |
| FSF | -10.9 / -11.2 | -26.0 / -36.7 | -49.7 / -58.8 |
| A-Type | -14.4 / -11.5 | -33.1 / -39.4 | -73.5 / -64.4 |
| **Circuit** | | | |
| Brit | -15.7 / -45.1 | -49.9 / -57.9 | -72.2 / -96.9 |
| N-Type | -16.7 / -42.2 | -41.4 / -62.8 | -85.7 / -111.9 |
| FSF | -13.5 / -43.1 | -31.6 / -46.6 | -47.7 / -74.9 |
| A-Type | -19.8 / -34.7 | -40.2 / -60.6 | -63.2 / -84.1 |

| Circuit, worst alias dB | 2x off | 2x 1.3.0's | 2x blend | 2x per model | 4x off | 4x 1.3.0's | 4x blend | 4x per model |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Brit | -49.9 | -62.3 | -50.5 | -57.9 | -72.2 | -99.5 | -89.5 | -96.9 |
| N-Type | -41.4 | -65.4 | -46.1 | -62.8 | -85.7 | -113.7 | -68.0 | -111.9 |
| FSF | -31.6 | -48.4 | -40.7 | -46.6 | -47.7 | -77.9 | -61.9 | -74.9 |
| A-Type | -40.2 | -51.5 | -54.9 | -60.6 | -63.2 | -80.0 | -83.5 | -84.1 |

Circuit per model, the other targets: hot top end (7, 12, 18 kHz at +6 and +12 dBFS, against 4x without
ADAA; `adaa/circuit-hot-tone-per-model.txt`) within +0.41 / -0.83 / -0.30 / -0.38 dB at 2x (Brit /
N-Type / FSF / A-Type; N-Type and FSF are -0.37 and -0.33 dB at 2x without ADAA too) and within 0.10 dB
at 4x. Quiet top end: -0.014 dB at 20 kHz, -0.007 dB at 15 kHz against ADAA off. H2 and H3 of 1 kHz:
within 0.04 dB. Delay against ADAA off: 0.026 to 0.031 session samples (both stages, 1 to 20 kHz),
where the blend had 0.5 at 2x and 0.25 at 4x. CPU: +0.0 to +0.2 % of a core (mono), a little under
the blend. Tables and `Bank::new` are unchanged (six more numbers per model and rate).
At 3 kHz, N-Type (2x, 4x) and A-Type (4x) read 1 to 3.5 dB above ADAA off, at -130 dB, the
measurement floor. The price against 1.3.0's method is 2 to 5 dB of aliasing (the pre-emphasis
drives the first clip a little harder), which buys the correct hot top end.

Top end at -40 dBFS: unchanged by ADAA at every rate (0.00 dB at 15 and 20 kHz, Standard; Circuit at 2x
and 4x see above; the Circuit model's own response differs per rate, on and off alike). H2 and H3 of 1 kHz: unchanged. CPU of ADAA: +0.1 to +1.5 % of a core
(mono), Standard Brit at 4x the most.

Alternatives tried for Circuit (2026-11-27; worst alias at 2x / 4x, worst hot-tone error at 2x):

- No top-end filters (plain mean): Brit -60.4 / -98.1, A-Type -64.4 / -88.6, the least aliasing, but
  -4.0 dB at 20 kHz at 2x. Rejected.
- All of the correction after each clip: N-Type's 18 kHz at +12 dBFS falls 4.9 dB at 2x. Rejected.
- Two thirds before, one third after, on both stages: N-Type -2.7 dB and A-Type -1.5 dB on that
  tone, A-Type 4x alias -71.1 dB. Kept for FSF's first stage only.
- Correction before the second clip (half of it): Brit 2x -45.8 dB, A-Type 4x -60.1 dB, worse than
  ADAA off. Rejected.
- Pole 0.8 at 2x, 0.6 at 4x: the same aliasing, -0.06 dB at 20 kHz. Rejected for the quiet top end.
- Second order (ADAA2), a cubic integrated curve: not built; first order already sits within 2 to
  5 dB of 1.3.0's aliasing and the table's kinks are below -112 dB (N-Type 4x without fallbacks).

Proposal for Standard, not applied (temporary patch on A-Type, its one stage with a two-thirds
share): worst alias -53.7 dB at 2x and -102.5 dB at 4x, against -39.4 and -64.4 dB today (-33.1 and
-73.5 dB with ADAA off); hot top end within 0.02 dB; quiet 20 kHz -0.007 dB. Its curve grows again
past the knee (0.03 v|v|), which the knee blend handles badly; the bracket check plays no part
there. Brit, N-Type and FSF have several stages with filters between them and were not tried.

Alternatives tried for Standard (temporary patch, files in `adaa/`):

- Plain first-order ADAA (no residual split): each stage averages two samples, so the top end falls
  -35 dB (Brit) and -46 dB (N-Type) at 20 kHz at 1x, -1.4 to -1.9 dB at 4x. Rejected.
- Residual without the knee blend: 10-40 dB less aliasing (A-Type 4x -104 dB), but in deep overdrive
  the linear path no longer cancels at high frequencies and the input's top end passes the clipper:
  FSF at 18 kHz, +12 dBFS into the model, comes out +14.7 / +6.2 / +2.1 dB (1x / 2x / 4x) above the
  4x reference without ADAA, against +5.7 / +1.3 / +0.15 dB with the blend (`hot-tone-level.txt`).
  Rejected: it changes how a hot top end clips.
- Second order (ADAA2) was not built: it needs a second antiderivative table for every curve and adds
  a sample of delay.

Known costs of keeping it on: Standard A-Type at 4x aliases more with ADAA than without (-64 against
-74 dB, worst tone; see the proposal above); with the blend a hot top end clips up to +1.3 dB louder
at 2x than the reference on Standard (+0.15 dB at 4x).

Circuit at 2x with ADAA against a clean 8x render (2026-11-27; `adaa/8x-vs-2x-adaa.txt`, harness in
`adaa/os8_render.rs.txt` and `adaa/os8_analyse.py.txt`). The reference is the same model built for
384 kHz with ADAA off, fed at 384 kHz; the analysis keeps the bins below 24 kHz (one ideal low pass).
The 2x side is the plugin's 2x path. Worst alias of 3, 7 and 12 kHz, 8x / 2x ADAA / 2x off:

| Circuit | +6 dBFS | +12 dBFS | hot top end re 8x | 1 kHz difference tone re 8x |
| --- | --- | --- | --- | --- |
| Brit | -105.1 / -57.9 / -49.9 | -81.2 / -41.6 / -25.7 | +0.41 dB | +1.0 dB |
| N-Type | below the floor / -62.8 / -41.4 | -73.1 / -36.9 / -31.7 | -0.91 dB | -9.4 dB |
| FSF | -69.2 / -46.6 / -31.6 | -52.0 / -41.2 / -22.0 | -0.38 dB | +0.8 dB |
| A-Type | -97.9 / -60.6 / -40.2 | -63.9 / -48.5 / -32.2 | -0.38 dB | -37.1 dB |

H2 and H3 of 1 kHz match 8x within 0.1 dB. The hot top end is the worst of 7, 12 and 18 kHz at +6
and +12 dBFS. The difference tone is that of 19 + 20 kHz, each at 0 dBFS into the model (A-Type's is
-50.7 dB re one tone at 8x): the mean over a step makes the clip respond less to content near the top
of the oversampled band; 2x without ADAA has it within 0.6 dB but aliases 5 to 21 dB more. The
products at 18 and 21 kHz are within 2 dB. Quiet 20 kHz re 8x: Brit and A-Type -0.02 dB, N-Type -0.65
and FSF -0.55 dB, the same with ADAA off (-0.63, -0.53): the model's own filters at 96 kHz, as 1.3.0.

HQ has no ADAA: its curves sit inside the netlist and are solved together with the capacitors each
sample, so there is no memoryless stage to average; it relies on oversampling.

## CPU (same 20 s of noise, both builds, load included)

| Setting | 1.3.0 | port |
| --- | --- | --- |
| Default (N-Type HQ netlist, 2x) | 118 % of real time | 118 % |
| N-Type Standard, 1x | 40 % | 32 % |
| Brit Circuit, 1x | 21 % | 12 % |

The HQ netlists exceed one core on hot material in both builds; that is the circuit, not the port.
Measured before the N-Type loop tables (above), which make Standard N-Type several times cheaper.
The Circuit engine's tables (54 ms and about 2.4 MB to build) are shared by every instance at the
same session rate.

## Host threading (OpenGrid9)

1.3.0 deferred its rebuild into the audio callback (commit 82f24c6) because OpenGrid9 re-activated it
from another thread while the callback ran. The port rebuilds in `prepare`, as the formats require, so
the host was fixed instead: OpenGrid9's VST3 host (`libs/ardour/vst3_plugin.cc`) now holds the plugin's
process lock in `update_processor` (block size and offline changes) and in the latency-change
re-activation on the butler thread, as its `load_preset` already did; the audio thread skips that
cycle. Its LV2 host does not re-activate. Built (libardour), not yet run with the port.

## Not covered here

The editor (GoodLookinUI faceplates, meters, model looks, gain compensation, meter source); VST3,
AU and AAX bundles (built with the SDK's `build_plugin.sh`, `--aax-pages` for the page table);
listening tests; host sessions in a DAW.
