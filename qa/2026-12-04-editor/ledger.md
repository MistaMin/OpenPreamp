# OpenPreamp: the editor on OpenPluginSDK, 2026-12-04

Request (owner, 2026-12-04): "make the gui based on the old GUI, but using the new knobs and make
it look prettier". Old GUI: 1.3.0's `Source/OpenPreampPlugin/PluginEditor.cpp` and `Source/UI/`.
New knobs: GoodLookin DRI 0.2's lit tier. Branch `editor`, on top of `dsp-optimizations` (`ddf77d5`),
uncommitted changes. SDK: OpenPluginSDK main `247999b`.

Change asked by the owner on 2026-12-04, after seeing the first pictures: "the meter weight and
Legacy with RMS+3 should be submenu that covers the preamp left and right controls when we edit
them and than go away when we are done. Preamps and PAD should be buttons that switch through the
options". Done as: one METER menu (type, weighting, RMS +3, Legacy Peak/RMS) that opens over the two
channel panels from the key in either meter panel; MODEL and PAD as single buttons that step to the
next choice on a click. Read "the meter" as the meter type keys too, since they sat in the same
strip: the owner to say if the type keys should stay on the main window.

Second change the same day: "Modeled and Engine should be also, button ... so make it 4 in one
button". Done as one ENGINE button that steps Off, Standard, Circuit, HQ (the four names the status
line already used) in place of the MODELED key and the HQ/Circuit keys. Off is the model's Off, and
leaving it brings back the model that ran last; Standard is Modeled off; Circuit and HQ are Modeled
on with that engine. The owner saw the result and answered "good".

Summary: 19 items, 16 verified, 1 implemented but not seen on screen (tooltips), 2 out of scope
(development tools, never in release builds).
Not verified on screen by a person: the window was looked at in rendered pictures and in REAPER
screenshots (VST3, CLAP, AU), not operated by hand. Not run: Pro Tools (no AAX build of this branch),
LV2 in a host, OpenGrid9, Windows and Linux builds.

## Scope

| ID | Item | Source | Code | Test | Evidence | Status |
| --- | --- | --- | --- | --- | --- | --- |
| S1 | Window 1000 x 740, resizable with a fixed shape, 800 x 592 to 1500 x 1110 | `setSize`, `setResizeLimits` | `editor/mod.rs` `size_range`, `resize` | `a_damaged_frame_equals_a_full_frame` (both sizes), `text_is_whole_apart_and_readable` | `screenshots/smallest.jpg` | verified. 1.3.0 went down to 400 x 296; the smallest size is now the one that keeps text at 8 points |
| S2 | Per-model look: window plate, panel plate, knob style and accent from `Designs/OpenPreampLooks.csv` | `applyModelLook` | `mod.rs` `skins`, `paint.rs` `plates` | `knob_cells_hold_the_lit_knobs` (every look) | `screenshots/{N-Type,Brit,FSF,Off,A-Type}.jpg` | verified |
| S3 | Lit knobs for Input, Output, Right Input, Right Output, High Pass, Low Pass, Side HP, each with name, scale, range ends and value window | request; `OpenPreampKnobs.csv` | `mod.rs` `KNOBS`, `paint.rs` | `every_parameter_has_a_control`, REAPER visual sweep | screenshots; `reaper/report-*.md` | verified |
| S4 | Header keys: MS Mode, L/R Link, Gain Compensation | `PluginEditor.cpp` | `TOGGLES` | `a_key_sets_its_choice_and_a_toggle_flips`, REAPER visual sweep | as above | verified |
| S5 | Two meter panels: calibrated needle face for VU, RMS, K-12/14/20, DIN, Nordic, BBC, EBU, Peak; numeric readout; clip lamp (click resets); IN and OUT peak bars | `MeterPanel.h` | `paint.rs` `dial`, `dial_housing`, `ladder`; `mod.rs` `MeterView` | `meter_scales_are_1_3_0s`, `peak_bars_fall_hold_and_latch` | `screenshots/dials-a.jpg`, `dials-b.jpg` | verified |
| S6 | Meter controls: Source keys in each meter panel; Meter Type, RMS Weighting, RMS +3 and Legacy Peak/RMS in the METER menu, which opens over the channel panels from the key that shows the meter type and closes with DONE, Escape, the same key or a click elsewhere; 1.3.0's enabled rules | owner 2026-12-04; `timerCallback` | `MENU`, `OPENERS`, `BANKS`, `set_menu`, `Ui::enabled` | `the_meter_menu_opens_over_the_channel_knobs_and_goes_away`, `controls_that_do_not_apply_ignore_the_mouse` | `screenshots/menu-N-Type.jpg`, `menu-Brit.jpg` | verified |
| S7 | Input Cuts panel: High Pass, Low Pass, Cuts key | `PluginEditor.cpp` | `KNOBS`, `TOGGLES` | coverage test, REAPER | screenshots | verified |
| S8 | Mono Maker panel: Side HP, On key | `PluginEditor.cpp` | same | same | screenshots | verified |
| S9 | Preamp panel: MODEL, PAD and ENGINE buttons that step through their choices (Shift-click steps back); ENGINE is Off, Standard, Circuit, HQ in one button; Oversampling keys, Bypass, status line (engine, factor, ADAA, rate) | owner 2026-12-04, twice; `PluginEditor.cpp` | `BANKS` (`Show::Cycle`), `ENGINE_BUTTON`, `set_engine`, `Ui::engine`, `Ui::adaa` | `model_and_pad_step_through_their_choices`, `one_button_steps_the_engine`, `the_window_follows_what_1_3_0_showed` | `screenshots/N-Type.jpg`, `Off.jpg` | verified |
| S10 | Enabled and dimmed states: right controls off when linked or mono, Link off in M/S, Mono Maker and M/S off in mono, engine key only when modeled, cuts dimmed when off or bypassed | `timerCallback` | `Ui::enabled`, `Ui::lively` | `controls_that_do_not_apply_ignore_the_mouse`, `the_window_follows_what_1_3_0_showed` | `screenshots/meter-K-14.jpg` (ghost Side HP knob) | verified |
| S11 | Gain compensation: Input and Output move inversely, both as host gestures | `pair` lambda | `mod.rs` `paired_host` | `gain_compensation_moves_the_partner_the_other_way` | test | verified |
| S12 | Headings follow M/S (Mid/Side) and the meter source | `timerCallback` | `paint.rs` `live` | text audit runs with M/S on | `screenshots/dials-a.jpg` | verified |
| S13 | Gestures: drag, Shift fine, wheel, double-click resets, typed values, host context menu, keyboard (Tab, arrows), screen reader | 1.3.0 behaviour; SDK `ControlSet` | `mod.rs` `impl Editor` | `a_key_sets_its_choice_and_a_toggle_flips` (keyboard, screen reader nodes); pluginval "Editor Automation" | `validators/pluginval-vst3.txt` | verified in tests; not operated by hand |
| S14 | Tooltips | `PluginEditor.cpp` | `tooltip_for`, `Bank::tip` | none | none | implemented, rewritten for this build's behaviour; not seen on screen |
| S15 | Every one of the 24 parameters has a control | plugin-qa rule 2 | tables in `mod.rs` | `every_parameter_has_a_control`; REAPER "every parameter is shown in the GUI" | `reaper/report-*.md` | verified. `hqMode` has no control, as in 1.3.0; it is tested in REAPER with Oversampling at Legacy, where it changes the lit key |
| S16 | Engine shares peaks, detector levels, factor and rate with the editor through atomics only | SDK `editor_state` | `lib.rs` `peaks`, `mod.rs` `Shared` | realtime lint, quick conformance, `peak_bars_fall_hold_and_latch` | `run_tests.py --tier quick`: PASSED | verified |
| S17 | Frame cost measured at 2x; no text under 8 points, none overlapping | plugin-gui-performance | `tests.rs` `frame_cost`, `text_is_whole_apart_and_readable` | table below | below | verified, on a busy machine |
| S18 | Developer tools (DEV, LOOK, KNOBS studio) | 1.3.0, development builds only | none | none | none | out of scope: never in release builds |
| S19 | Alternative meter faces (arc, fan, retro) | 1.3.0, reachable only through the developer tools | none | none | none | out of scope: same |

## Parameters

Every parameter is in the host's list (unchanged by this work), has a control, and is seen to change
the window in REAPER's visual sweep.

| Parameter | Control |
| --- | --- |
| Preamp Type | MODEL button: each click steps Off, Brit, N-Type, FSF, A-Type (1.3.0's order) and round again. The ENGINE button's Off is the same Off |
| Preamp Pad | PAD button: each click steps -20 dB, Unity, +10 dB |
| Preamp Gain, Right / Side Input Gain | INPUT knobs |
| Output Gain, Right / Side Output Gain | OUTPUT knobs |
| Preamp Bypass | BYPASS key |
| Modeled Preamp | ENGINE button: Standard is Modeled off; Circuit and HQ turn it on |
| Legacy 4x Oversampling | none, as in 1.3.0. With Oversampling at Legacy it changes the lit OS key and the status line |
| VU Source | IN / OUT keys in both meter panels |
| Mid / Side, Link L/R Gains, Input / Output Gain Compensation | header keys |
| High Pass, Low Pass, Input Cuts | INPUT CUTS panel |
| Mono Maker, Mono Maker Frequency | MONO MAKER panel |
| Meter Type | the key in each meter panel shows it (arrow keys and the wheel change it there); TYPE keys (11) in the METER menu |
| Meter Mode | LEGACY keys in the METER menu: Peak, RMS |
| RMS Weighting, RMS +3 | WEIGHT keys and RMS +3 key in the METER menu; with the menu closed they show in the meter's name ("RMS A +3") while the type is RMS |
| Circuit Engine | ENGINE button: Circuit, HQ |
| Preamp Oversampling | OS keys: 1x, 2x, 4x. Legacy has no key, as in 1.3.0: the key of the factor it gives is lit |

## Checks

Run on 2026-12-04. "Final build" is the working tree as it is now; "previous build" is the same
without the last repaint trim (smaller repaint cells for the keys and dials), which changes no
pixel: `a_damaged_frame_equals_a_full_frame` compares every frame with a full repaint.

| Check | Build | Result | Evidence |
| --- | --- | --- | --- |
| Editor unit tests (`cargo test --release --lib editor`) | final | 14 pass | |
| `cargo clippy --all-targets -- -D warnings` | final | clean | |
| `cargo test --release`: 39 unit tests, full conformance, host behaviour | previous | all pass (soak and two others are ignored tests, not run) | |
| Realtime lint and quick conformance (`run_tests.py --tier quick`) | previous | PASSED (T-LINT, T-CONF-QUICK) | |
| pluginval, strictness 10, VST3 test copy | final | SUCCESS, with Editor, Open editor whilst processing, Editor Automation | `validators/pluginval-vst3-final.txt` |
| clap-validator 0.4.1, test copy | previous | 34 pass, 0 fail, 10 skipped | `validators/clap-validator.txt` |
| pluginval, strictness 10, VST3 and AU test copy | previous | SUCCESS, SUCCESS | `validators/pluginval-vst3.txt`, `pluginval-au.txt` |
| auval, test copy | previous | AU VALIDATION SUCCEEDED | `validators/auval.txt` |
| REAPER 7.80 suite, VST3 test copy | previous | 9 of 9 PASS | `reaper/report-vst3.md`, `reaper/editor-vst3.jpg` |
| REAPER 7.80 suite, CLAP test copy | previous | 9 of 9 PASS | `reaper/report-clap.md`, `reaper/editor-clap.jpg` |
| REAPER 7.80 suite, AU test copy | previous | 8 of 9: "every parameter is shown in the GUI" FAIL on `Delta`, which is REAPER's own control and not one of the plugin's 24 parameters (it read as shown in the VST3 and CLAP runs) | `reaper/report-au.md`, `reaper/editor-au.jpg` |

In every REAPER run the plugin loads, renders the same audio twice, the editor opens and reopens five
times, every one of the plugin's 24 parameters changes the window, and the state survives save and
reopen. RMS Weighting, RMS +3 and Meter Mode are tested with the meter type that makes them apply
(`qa/exceptions.txt`), because their keys are in the METER menu, which is closed when the editor opens.

Exceptions added to `qa/exceptions.txt` by this work (NEW):
- context lines for Legacy 4x Oversampling, RMS Weighting, RMS +3 and Meter Mode: tested in the state where they act, not excused;
- `visual:` Bypass, Wet and Delta: REAPER's own controls, not plugin parameters.

Not run: Pro Tools (no AAX build of this branch), LV2 in a host, OpenGrid9, Windows and Linux builds,
the soak, and nothing was operated by hand.

## Frame cost (2x, 2000 x 1480 pixels, `frame_cost`)

Measured on 2026-12-04, final build, N-Type look, load average 9 to 11 (other sessions were building,
so these are upper bounds). The other looks are within 15 %.

| State | ms per frame | Worst frame | Window repainted |
| --- | --- | --- | --- |
| First frame (plates rasterised once per look and size) | 700 to 850 | | 100 % |
| Idle | 0.00 | 0.00 | 0 % |
| Meters moving | 5.4 | 6.4 | 17.6 % |
| A knob dragged to new positions | 15.9 | 20.7 | 5.8 % |
| The same drag again (knob pictures cached) | 1.7 | 1.8 | 5.8 % |
| Input knob dragged while the meters move | 21.3 | 27.0 | 14.0 % |
| Meter type changed on every frame (whole live layer) | 21 to 28 | | 100 % |

A frame has 33 ms at 30 frames a second. Steps that got it here: one merged damage rectangle for the
two meters (the canvas replays the whole moving scene once per rectangle), the unlit readout and peak
bars in the cached layer, a bounded halo for lit keys (the toolkit's own reaches 30 points and pulled
the key rows into every meter frame), and repaint cells that keep the keys above the dials out of
meter frames (9.1 ms before that last step). The drag cost is the lit knob: GoodLookin DRI shades each
new knob position per pixel (about 14 ms here for a knob of 50 points radius at 2x), then caches it.

Known limits: the first frame of a look or size takes most of a second, so each model change stalls
the window once (stepping MODEL through several models stalls on each) and resizing by dragging is
slow. Not measured on screen in a host (GPU, host CPU, WindowServer): SKIPPED, needs an unhidden host
and the owner's go-ahead.

## Deviations from 1.3.0 (owner to confirm)

- 1.3.0's pop-up menus and keys: MODEL, PAD and ENGINE step through their choices on a click (ENGINE replaces the MODELED key and the engine keys); the meter settings are one menu over the channel panels; oversampling and meter source are rows of keys.
- The ENGINE button remembers the last model only while the window is open: after reopening on Off, leaving Off gives N-Type, the default.
- The meters are taller, with upright IN and OUT peak bars and a printed scale beside them.
- The meter readout shows whole decibels (the owner's standing rule for fast readouts); 1.3.0 showed a tenth.
- The smallest window is 800 x 592 (1.3.0: 400 x 296), so no text falls under 8 points.
- The needle faces are the house moving-coil look for every meter type; 1.3.0's other faces were developer options.
- Tooltips describe this build (ADAA at every rate for Standard and Circuit, equal latency at every oversampling setting).

## Open questions

- Autogain and Delta mode: not asked yet for this plugin (plugin-scope-ledger rule).
- Trims show tenths of a decibel, as the parameters are defined in 1.3.0; the standing display rule asks for whole decibels.
- Version and documents: README, release notes, changelog and manual say 1.4.0 has no plugin window. They need new text and pictures when this ships; the version number is the owner's choice.
- Release builds need `build_plugin.sh --editor` from now on (1.4.0 was built without it).

## The test copy

"OpenPreamp-editor": the working tree with its own identifiers (CLAP `com.opengrid.openpreamp.editor`,
AU `OpEd`, its own VST3 class ids and LV2 URI), built with `build_plugin.sh --formats clap,lv2,vst3,au
--editor --tail`, arm64, ad-hoc signed, installed in the user plug-in folders only. It does not
replace the installed 1.4.0. Remove it when testing is over.
