# OpenPreamp: QA of branch `editor` (DSP optimisations and the editor)

Bundles: `bundles/`, built from `test-source/`, which is the branch's source with its own test ids
("OpenPreamp QA26": CLAP `com.opengrid.openpreamp.qa26`, AU `QA26`, AAX product `QA26`, own VST3
class ids and LV2 URI). `test-source/src/lib.rs` differs from `src/lib.rs` in those ids only.

Run on 2026-12-05 (repo checks, validators that need no host) and on 2026-12-20 (`host-qa.sh`,
outside the sandbox: the AAX validator needs a local socket, which the sandbox refused on 12-05).

| Check | Result | Evidence |
| --- | --- | --- |
| Quick conformance, clippy `-D warnings`, `cargo test --release` (2026-12-20, branch head) | all pass | |
| Unit tests, quick and full tiers, soak and fuzz (2026-12-05) | pass | `sdk-*.txt`, `sdk-soak-and-fuzz.txt` |
| clap-validator | 34 pass, 0 fail, 10 skipped | `validators/clap.txt` |
| LV2 validation | 0 errors | `validators/lv2.txt` |
| auval | AU VALIDATION SUCCEEDED (second run: the first, right after install, ran before the AU was registered) | `validators/auval.txt` |
| pluginval, strictness 10, VST3 and AU | SUCCESS, SUCCESS | `validators/pluginval-vst3.txt`, `pluginval-component.txt` |
| AAX validator (DigiShell 24.9) | 6 of 6 PASS; warning: gaps in the algorithm context | `validators/aax-escalated.txt` |
| REAPER suite, VST3, CLAP, AU | 9 of 9 PASS in each; `lsof` shows the QA26 bundle loaded | `reaper/report-*.md`, `reaper/loaded-*.txt` |

The test bundles were removed from `~/Library/Audio/Plug-Ins` after the run.

Not run: Pro Tools, LV2 in a host, OpenGrid9 suite, Windows and Linux builds, listening.
Still open from `qa/2026-11-30-dsp-optimizations/ledger.md`: F1 (HQ output of FSF and N-Type on
full-scale noise differs from `main` by -26 to -51 dB, from the 1e-5 V Newton tolerance).
