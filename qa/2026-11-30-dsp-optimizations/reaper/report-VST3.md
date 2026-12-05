# Plugin QA: VST3: OpenPreamp dsp-optimizations (OpenGrid)

| Check | Status | Detail |
|---|---|---|
| loads | PASS | VST3: OpenPreamp dsp-optimizations (OpenGrid), 28 parameters |
| finite output | PASS | peak -5.9 dBFS |
| not silent | PASS | rms -15.4 dBFS |
| deterministic render | PASS | repeat differs by -240.0 dB |
| editor opens | PASS | 600x667, 0.0% animates by itself |
| every parameter changes the sound | PASS |  |
| every parameter is shown in the GUI | FAIL | Wet, Delta |
| state survives save and reopen | PASS |  |
| editor reopens | PASS | 5 close/open cycles |

| # | Parameter | Context | Audio | Visual |
|---|---|---|---|---|
| 0 | Preamp Type |  | ok (0.8 dB) | ok (0.160%) |
| 1 | Preamp Pad |  | ok (-3.2 dB) | ok (0.171%) |
| 2 | Preamp Gain |  | ok (3.3 dB) | ok (0.176%) |
| 3 | Preamp Bypass |  | ok (0.9 dB) | ok (0.131%) |
| 4 | Modeled Preamp |  | ok (0.4 dB) | ok (0.131%) |
| 5 | Output Gain |  | ok (-0.6 dB) | ok (0.180%) |
| 6 | Legacy 4x Oversampling |  | ok (-11.6 dB) | ok (0.131%) |
| 7 | VU Source |  | excused (-240.0 dB) | ok (0.172%) |
| 8 | Right / Side Input Gain |  | ok (3.3 dB) | ok (0.176%) |
| 9 | Right / Side Output Gain |  | ok (-0.6 dB) | ok (0.180%) |
| 10 | Mid / Side |  | ok (-10.8 dB) | ok (0.131%) |
| 11 | High Pass |  | ok (-5.7 dB) | ok (0.180%) |
| 12 | Low Pass |  | ok (-5.9 dB) | ok (0.180%) |
| 13 | Input Cuts |  | ok (-9.6 dB) | ok (0.131%) |
| 14 | Link L/R Gains | random state 1 | CONDITIONAL (5.1 dB) | ok (0.131%) |
| 15 | Mono Maker |  | ok (-24.1 dB) | ok (0.131%) |
| 16 | Mono Maker Frequency | random state 1 | CONDITIONAL (5.1 dB) | ok (0.174%) |
| 17 | Meter Mode |  | excused (-138.5 dB) | ok (0.150%) |
| 18 | Circuit Engine |  | ok (-23.9 dB) | ok (0.167%) |
| 19 | Preamp Oversampling |  | ok (-8.7 dB) | ok (0.164%) |
| 20 | Input / Output Gain Compensation |  | excused (-240.0 dB) | ok (0.131%) |
| 21 | Meter Type |  | excused (-240.0 dB) | ok (0.155%) |
| 22 | RMS +3 |  | excused (-240.0 dB) | ok (0.131%) |
| 23 | RMS Weighting |  | excused (-240.0 dB) | ok (0.150%) |
| 24 | Bypass |  | ok (0.9 dB) | ok (0.124%) |
| 25 | Bypass |  | ok (0.9 dB) | ok (0.603%) |
| 26 | Wet |  | ok (0.9 dB) | NOT SHOWN (0.000%) |
| 27 | Delta |  | ok (-4.4 dB) | NOT SHOWN (0.000%) |
