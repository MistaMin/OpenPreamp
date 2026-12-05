# OpenPreamp: QA of the DSP optimizations, 2026-11-30

Build: branch `dsp-optimizations`, commit ddf77d5 (ten commits on top of `main` 59ca2e0, the 1.4.0 release),
release, macOS arm64, minimum 11.0, OpenPluginSDK main 247999b. Bundles from
`build_plugin.sh --formats clap,lv2,vst3,au,aax --tail --aax-pages`, ad-hoc signed, **not installed**:
the signed 1.4.0 release sits in `/Library/Audio/Plug-Ins` with the same ids, so every bundle check
ran on the build folder.

## Scope

The request: make the DSP faster without changing what it does; changes that move the output are
measured (level, response, distortion, aliasing) before they are kept.

| # | Item | Evidence | Status |
| --- | --- | --- | --- |
| 1 | Faster in every engine setting | `measurements/vs-main-minus12dB.txt`: 1.3 to 8.1 times, 48 kHz stereo | verified (harness) |
| 2 | Sound unchanged at normal levels | same file: 21 of 36 settings bit-identical, the rest -145 dB or lower, peak -138 dBFS; `vs-main-96k.txt`, `vs-main-mono.txt` | verified (harness) |
| 3 | Level, response, distortion and aliasing unchanged | `measurements/sound-reference-550f7f4.txt` against `sound-tip-ddf77d5.txt`: nothing moved by more than 0.01 dB except components below -200 dB, and Brit HQ's third harmonic (below -178 dB) by up to 0.8 dB | verified (harness); the reference is 550f7f4, which differs from `main` by -176 dB or less |
| 4 | Sound on overdriven material | `measurements/vs-main-hot.txt` | **changed**: see finding F1 |
| 5 | Meter readings unchanged | hash of the meter readings in every comparison run (bit-identical through the VU change); `measurements/vu-ballistics.txt` | verified (harness) |
| 6 | Realtime rules, state, parameters, layouts | lint, clippy, quick tier, release suite, soak of 24 seeds and strict fuzz | verified |
| 7 | Each format passes its validator | table below | verified |
| 8 | Loads, renders and keeps state in a host | `reaper/report-AU.md`, `report-VST3.md`, `report-CLAP.md` (the renamed test copy, see below) | verified in REAPER for AU, VST3 and CLAP (harness host run, generic parameter view); OpenGrid9, LV2 in a host and Pro Tools not run |
| 9 | Listening | not run | unverified: owner |
| 10 | Editor, GUI coverage, value display | none: this build has no editor | out of scope (as 1.4.0) |

## Checks

| Check | Result | File |
| --- | --- | --- |
| Realtime lint, clippy, quick tier | PASS | |
| Release suite: 25 unit tests, conformance, host behaviour | PASS (conformance 167 s; 480 s on `main`) | |
| Soak, 24 seeds, with strict fuzz | PASS, 2 tests, 4142 s on a loaded machine (11154 s before) | |
| Bench against the stored baseline | PASS: no regression, default setting at about 0.47 of the baseline | |
| clap-validator 0.4.1 | 34 pass, 0 fail, 10 skipped | `validators/clap-validator.txt` |
| pluginval, VST3, strictness 10 | SUCCESS (GUI tests skipped: no editor) | `validators/pluginval-vst3.txt` |
| VST3 SDK validator | 47 passed, 0 failed | `validators/vst3-validator.txt` |
| VST3 class ids | 32 hex digits, unchanged: `ABCDEF019182FAEB4F5072654F705072`, `ABCDEF011234ABCD4F5072654F705072` | same |
| lv2_validate | 0 errors | `validators/lv2_validate.txt` |
| AAX Validator 2024.6, six native tests | 6 PASS, the known warning (gaps between registered fields) | `aax/aaxval_summary.txt` |
| VU ballistics (IEC 60268-17) | rise to 99 % 294.8 to 295.0 ms (300 ms +-10 %), overshoot 1.11 % (1 to 1.5 %), fall 294.8 to 295.1 ms, calibration within 0.05 dB, at 44.1 to 192 kHz and 100 Hz to 10 kHz | `measurements/vu-ballistics.txt` |
| auval, on the test copy (`aufx OpDo OPre`) | PASS: AU VALIDATION SUCCEEDED | `validators/auval-test-copy.txt` |
| pluginval, AU, strictness 10, on the test copy | SUCCESS (GUI tests skipped: no editor) | `validators/pluginval-au-test-copy.txt` |
| REAPER suite on the test copy, AU, VST3 and CLAP | loads, finite and not silent, repeatable render (-240 dB), every parameter changes the sound, state survives save and reopen, 5 editor reopen cycles: PASS in all three. `lsof` showed REAPER had the test copy from `~/Library/Audio/Plug-Ins` loaded | `reaper/` |
| REAPER suite, "every parameter is shown in the GUI" | FAIL as printed: Wet and Delta (AU, VST3), every parameter (CLAP). Not a plugin defect: Wet and Delta are parameters REAPER adds to every plugin, and the view is REAPER's generic one because this build has no editor (for CLAP it did not redraw) | `reaper/` |
| OpenGrid9 headless suite | SKIPPED: not run in this pass | |
| Pro Tools | SKIPPED: bundle not PACE-signed, not installed | |
| Windows and Linux builds | SKIPPED: not built from this branch (GitHub runs only on request) | |
| PPM, RMS and peak ballistics | SKIPPED: their code did not change on this branch | |
| GUI coverage, screenshots, GUI performance, value display rules | SKIPPED: no editor | |

## The test copy

A host tells plugins apart by their ids, and the branch build has the ids of the installed 1.4.0. For
the host run the branch (ddf77d5) was copied outside the repository, given the name
"OpenPreamp dsp-optimizations" and test ids (CLAP `com.opengrid.openpreamp.dspopt`, VST3 class ids
ending `446F`, Audio Unit subtype `OpDo`, LV2 URI with `/dsp-optimizations`), built ad-hoc signed for
arm64 and installed in `~/Library/Audio/Plug-Ins` (VST3, Components, CLAP, LV2). Nothing but the name
and the ids differs from the branch; the repository's ids are unchanged and the 1.4.0 release in
`/Library` was not touched.

## Findings

**F1, open, owner's call. On full-scale noise the HQ output of FSF and N-Type differs from `main` by
-26 to -51 dB** (peak difference up to +1.7 dBFS; FSF 1x, 2x and 4x and N-Type 1x in stereo at 48 kHz).
At -12 dBFS and at 96 kHz the same settings differ by -145 dB or less. Cause: the Newton tolerance of
1e-5 V (commit 7a456be). When Newton fails on such material the solver's source-stepping recovery lands
on a different answer than a converged Newton does, so any change of the convergence path moves the
result there; `main` behaves the same way against any other change of the path. Reverting 7a456be
removes the difference and costs 6 to 23 % of the HQ speed-up.

**F2, note. The generated kernels (commit ddf77d5) apply only where the frozen pivot plan matches the
one they were generated from:** at 48 kHz Brit 2x and 4x, N-Type 1x and 2x, FSF 1x, A-Type 2x and 4x;
at 44.1 kHz only Brit. Elsewhere the general solve runs. Output is bit-identical either way.

**F3, note. `bench/baseline.json` is now about twice too slow** to catch a regression; it should be
refreshed on a quiet machine.

## Exceptions

None added. `qa/exceptions.txt` is unchanged.

## How the numbers were made

`harness/compare.rs` renders every engine setting through the plugin on one noise-and-tone signal,
times it and hashes the audio and the meter readings; `harness/diff.py` gives the residual between two
builds. `harness/measure.rs` measures level, response, harmonics and aliasing with coherent tones;
`harness/vu.rs` the VU ballistics. They are built outside the repository against a checkout of it.
