# OpenPreamp version history

## Unreleased

- The plugin window is back: the 1.3.0 interface rebuilt on OpenPluginSDK, with one METER menu over the channel panels and MODEL / PAD / ENGINE buttons that step through their choices.
- Faster DSP and editor. On full-scale noise, HQ output of FSF and N-Type differs from 1.4.0 by -26 to -51 dB; at -12 dBFS or at 96 kHz the difference is -145 dB or below. Everything else is bit-identical.
- `scripts/sdk_env.sh` works when it is sourced from bash.
- Linux: checked in REAPER 7.86 as CLAP, LV2 and VST3 (load, render, save and reopen, window). Known fault: in the LV2 window the meters stand still and the rate reads "HQ 1x / 48.0 kHz". Sound, controls and saved state are not affected; CLAP and VST3 are fine.

## 1.4.0 - 2026-11-29

- Rebuild the plugin in Rust on OpenPluginSDK with the identity, parameters and state of 1.3.0; its sessions and automation load.
- No plugin window in this version: hosts show their generic parameter list. The 1.3.0 interface is not in this build.
- Keep ADAA on for the Circuit engine at 2x and 4x (a plain mean between per-model top-end filters).
- Print the cut and mono-maker frequencies with one decimal, so host text reads back to the same value.
- macOS universal installer (VST3, AU, CLAP, LV2, PACE-signed AAX); Windows x64 installer and Linux x86_64 archive (VST3, CLAP, LV2). No standalone app.

## 1.3.0

- Add audio-clocked VU, RMS and PPM detectors, AES-17 RMS calibration, K-12/14/20 scales, and optional A/B/C/D/K RMS weighting.
- VU ballistics use a second-order movement that meets IEC 268-17 (99% in 0.3 s, 1 to 1.5% overswing), ported from ArcVu. Calibration is unchanged.
- Keep unweighted sample-peak bars and clip lamps independent of the selected detector.
- Preserve old Peak/RMS automation with a Legacy meter type; append new saved meter controls.
- Add calibration, timing, weighting, state and GUI regression checks. See Docs/METERING.md for model assumptions.

## 1.1.2 - 2026-10-17

- Switch static preamp anti-aliasing to HybridEQ's Residual ADAA architecture (`dsp::adaa::Residual`).
- Eliminate high-frequency attenuation on linear/clean signals by routing the linear small-signal path through a phase-matched all-pass filter (unity gain from 20 Hz to Nyquist; less than 0.005 dB difference at 20 kHz).
- Confine ADAA processing strictly to the non-linear distortion residual with smooth compression fading under heavy overdrive.
- Implement exact closed-form and Hermite antiderivatives (`legF`, `railLimitF`, `coreSaturateF`, `asymLimitF`) across Brit, N-Type, FSF, and A-Type models.
- Maintain strong alias suppression (4.5 dB to 7.7 dB alias foldback reduction at 1x oversampling) with zero high-end energy loss.
- Release signed and notarized universal macOS package (VST3, AU, CLAP, LV2 and PACE-signed AAX) and system installer for macOS 11+. The official AAX binary is proprietary freeware.

## 1.1.1 - 2026-10-16

- Synchronize with GoodLookinUI main, incorporating 47 procedural 3D hardware knob classes with physical materials and lighting.
- Update preamp model styling: FSF now features a bright gold accent (#FFF500) on Royal plate with pale-grey FS skirt knobs; Off model switches to the rugged Rck knob class on a Graphite plate.
- Fix developer mode and inspector tools so that all 40 faceplates, 40 section plates, and GoodLookinUI knob styles can be interactively chosen and autosaved without clobbering model looks.
- Release signed and notarized universal macOS package (VST3, AU, CLAP, LV2) and standalone app with updated screenshots and manual.

## 1.1.0 - 2026-10-16

- Refresh the GUI with a navy hardware faceplate, tactile vector-drawn knobs, cream VU faces with signed scale markings and clearer gain/frequency readouts with units.
- Add direct Peak/RMS, Circuit/HQ and 1x/2x/4x selectors using existing parameter identities and host gestures. Preserve Off-first presentation and initial N-Type/HQ/2x settings.
- Show an illuminated compensation link between each active input/output pair; retain independent L/R linking and centered header controls.
- Preserve per-model knob colours, proportional resizing, mouse-wheel editing, saved-state compatibility and all audio processing.
- Keep the tube preamp engineering plan deferred; no tube model is included.

## 1.0.3 - 2026-10-16

- Preserve explicit same-value host rate selections across later engine changes.

- Release updated universal Mac plugins in a signed/notarized system-wide PKG and DMG, with fresh screenshots, illustrated manual and a new 48 kHz measurement matrix.

- Put Off first in the model menu while keeping N-Type as the initial selection and retaining saved model indices.
- Rename Circuit Preview to Circuit. Show only explicit 1x/2x/4x rates, choose initial engine rates automatically, and preserve subsequent user rate choices.
- Add GAIN COMPENSATION for inverse input/output knob edits, independent of L/R LINK, with paired host gestures and gain-limit handling.
- Enable hovered/focused mouse-wheel gain and filter-frequency adjustment. See Docs/CONTROL_UPDATES.md.

## 1.0.2 - 2026-10-16

- Ship a system-wide macOS PKG inside the DMG, with an unprivileged, consent-based prompt to move matching older/current user copies to Trash. Newer versions and unattended installs retain user copies.

- Add linear-frequency chirp spectrograms at two levels, common-scale mode/rate grids, clean and H1–H5/fold overlays, input/loopback references and complete compressed CSV maps with explicit FFT/window/sweep resolution.
- Measure only explicit 1x/2x/4x rates; add coherent folded-harmonic energy, alias spectra, residual plots and raw alias CSVs.
- Add shared hardware/plugin PCM measurement fixtures, calibrated loopback import, a 36-configuration preamp/mode/oversampling capture matrix, repeated-power analysis and CSV/PNG/SVG comparison reports. See Docs/MEASUREMENT_PIPELINE.md.
- Name the engines Standard (lighter), Circuit Preview (reduced) and HQ (full component model).
- Add Default/1x/2x/4x oversampling. Circuit defaults to 1x with prepared residual ADAA; Standard and Circuit disable ADAA at 2x/4x. HQ retains its 2x default.
- Append the new rate parameter while retaining existing IDs/order and the legacy 4x parameter; old sessions preserve their previous rates.
- Follow the HQ-to-Eco guide with a pinned, independently buildable circuit reference and read-only stage probes for all four models.
- Add stage impulse/drive/memory captures, strict reference-validity checks, measured 1,025-knot residual/antiderivative extraction and capture regression tests.
- Correct stale source voltage in offline DC capture setup; runtime solver behavior is retained.
- Keep HQ (full component model) as the factory default. Existing Reduced previews have not passed complete sound acceptance; new measured candidates are identification data only.
- See Docs/REDUCED_ENGINE_PLAN.md for the contract, evidence and remaining acceptance gates.

## 1.0.1 - development (2026-10-09)

CPU-reduction work in progress.

- Repeatable CPU baselines with warm-up, processor-only timing, multiple signals, rates and buffers, and buffer-deadline checks.
- Accelerated Circuit-off Brit and N-Type with prepared transfer-curve tables and conservative reference fallbacks; existing ADAA integration and histories retained.
- Waveform, aliasing and 226 processor/UI regression checks passed on native Apple Silicon. See Docs/CPU_OPTIMIZATION.md for measured results and remaining work.
- Preserve the released Circuit/HQ algorithms and session parameter identities.

## 1.0.0 - 2026-10-08

First public release of the preamp and metering tool extracted from HybridEQ.

- Brit, N-Type, FSF and A-Type preamps, plus a clean Off model.
- Full component-network Circuit mode at 2x; HQ at 4x with FIR resampling.
- Lighter session-rate models with ADAA when Circuit is off.
- Independent stereo or Mid/Side input/output trims, Link, PAD and bypass.
- Shared session-rate 12 dB/octave high/low cuts and Side-only 6 dB/octave mono maker.
- Independent meters with direct-click Input/Output and Peak/RMS buttons, clip lamps and peak bars.
- Model-dependent plates and knobs; proportional resizing down to 400 x 296.
- Mac universal VST3, AU, LV2 and CLAP package, full illustrated user manual and license notices.
- AAX build is private and excluded from downloads. Developer tools are excluded from release binaries.

## 0.3.1 - development

Always-visible dual-meter layout, linked gains, mono maker, Peak/RMS mode,
compact resizing, and developer tools for refining the saved design.

## 0.3.0 - development

Independent channel trims and meters, M/S encode/decode, shared input cuts,
and processing of the surrounding linear tools at session rate.

## 0.2.3 - development

Resizable interface, larger meters/output controls and saved design CSVs.

## 0.2.2 - development

2x Circuit / HQ 4x oversampling, lighter ADAA path and model-specific looks.

## 0.2.1 - development experiment

Experimental UI and antialiasing work; superseded by 0.2.2.

## 0.2.0 - development

Preamp-only extraction from HybridEQ, without its EQ or separate harmonics engine.
