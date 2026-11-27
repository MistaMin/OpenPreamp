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

## ADAA: on at every rate, residual first order with the knee blend

Decision (owner, 2026-11-26): ADAA stays on at 2x and 4x for the Standard and Circuit models (1.3.0 ran
it at 1x only; the HQ netlists have none, see below). The Circuit engine's ADAA tables are built at
every rate.

Which ADAA. The SDK's `ResidualAdaa1` (tanh only, f32) and `Adaa2Taylor` (one cubic clipper) do not
cover OpenPreamp's curves (transistor legs, rail limiter, transformer cores, the FSF mixture), so the
choice is between methods on our own generic stage:

- Standard, every rate: residual first order with the knee blend (`adaa::Residual`), as 1.3.0.
- Circuit at 1x: 1.3.0's method (identity unaveraged, residual averaged), so 1x nulls against 1.3.0.
- Circuit at 2x and 4x (2026-11-27): the Standard engine's blended residual. 1.3.0's method lets a hot
  top end slip past the clipper: an 18 kHz tone at +12 dBFS into the model came out up to 5.2 dB
  louder at 2x and 2.3 dB at 4x than the 4x reference without ADAA. With the blend: within
  0.8 dB at 2x and 0.15 dB at 4x (`adaa/circuit-hot-tone.txt`). At 1x 1.3.0's method still gives up
  to +8.3 dB there, as 1.3.0 does.

Measured with `examples/adaa_matrix.rs` (plugin core, 48 kHz, tones driven to +6 dBFS; alias = folded
energy re the fundamental, worst of 3, 7 and 12 kHz; `adaa/matrix-final.txt`):

| Standard, worst alias dB | 1x off / on | 2x off / on | 4x off / on |
| --- | --- | --- | --- |
| Brit | -14.5 / -31.4 | -36.9 / -51.7 | -53.6 / -75.3 |
| N-Type | -15.8 / -33.7 | -48.1 / -52.5 | -72.5 / -94.6 |
| FSF | -10.9 / -11.2 | -26.0 / -36.7 | -49.7 / -58.8 |
| A-Type | -14.4 / -11.5 | -33.1 / -39.4 | -73.5 / -64.4 |
| **Circuit** | | | |
| Brit | -15.7 / -45.1 | -49.9 / -50.5 | -72.2 / -89.5 |
| N-Type | -16.7 / -42.2 | -41.4 / -46.1 | -85.7 / -68.0 |
| FSF | -13.5 / -43.1 | -31.6 / -40.7 | -47.7 / -61.9 |
| A-Type | -19.8 / -34.7 | -40.2 / -54.9 | -63.2 / -83.5 |

Top end at -40 dBFS: unchanged by ADAA at every rate (0.00 dB at 15 and 20 kHz, Standard; the Circuit
model's own response differs per rate, on and off alike). H2 and H3 of 1 kHz: unchanged. CPU of ADAA: +0.1 to +1.5 % of a core
(mono), Standard Brit at 4x the most.

The blend costs aliasing on Circuit: at 2x and 4x it removes less than 1.3.0's method did (`adaa/
matrix-residual-knee.txt`, e.g. Circuit FSF 4x -61.9 dB against -77.9 dB), and Circuit N-Type at 4x
aliases more with it than without (-68 dB against -86 dB). The blended residual also delays the signal
by about half a sample of the oversampled rate per stage (Circuit: two stages), which the reported
latency does not include.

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

Known costs of keeping it on: Standard A-Type at 4x and Circuit N-Type at 4x alias more with ADAA than
without (-64 against -74 dB, -68 against -86 dB, worst tone); with the blend a hot top end clips up to
+1.3 dB louder at 2x than the reference (+0.15 dB at 4x).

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
