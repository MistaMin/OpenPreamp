# Plugin QA: AU: OpenPreamp-editor (OpenGrid)

| Check | Status | Detail |
|---|---|---|
| loads | PASS | AU: OpenPreamp-editor (OpenGrid), 27 parameters |
| finite output | PASS | peak -5.9 dBFS |
| not silent | PASS | rms -15.4 dBFS |
| deterministic render | PASS | repeat differs by -240.0 dB |
| editor opens | PASS | 0x0, 6.5% animates by itself |
| every parameter changes the sound | PASS |  |
| every parameter is shown in the GUI | FAIL | Delta |
| state survives save and reopen | PASS |  |
| editor reopens | PASS | 5 close/open cycles |

| # | Parameter | Context | Audio | Visual |
|---|---|---|---|---|
| 0 | Preamp Type |  | ok (0.8 dB) | ok (64.491%) |
| 1 | Preamp Pad |  | ok (-3.2 dB) | ok (0.275%) |
| 2 | Preamp Gain |  | ok (3.3 dB) | ok (0.404%) |
| 3 | Preamp Bypass |  | ok (0.9 dB) | ok (4.873%) |
| 4 | Modeled Preamp |  | ok (0.4 dB) | ok (0.336%) |
| 5 | Output Gain |  | ok (-0.6 dB) | ok (0.390%) |
| 6 | Legacy 4x Oversampling | Preamp Oversampling=0 | ok (-8.7 dB) | ok (0.539%) |
| 7 | VU Source |  | excused (-240.0 dB) | ok (0.980%) |
| 8 | Right / Side Input Gain |  | ok (3.3 dB) | ok (0.393%) |
| 9 | Right / Side Output Gain |  | ok (-0.6 dB) | ok (0.397%) |
| 10 | Mid / Side |  | ok (-10.8 dB) | ok (0.981%) |
| 11 | High Pass |  | ok (-5.7 dB) | ok (0.292%) |
| 12 | Low Pass |  | ok (-5.9 dB) | ok (0.312%) |
| 13 | Input Cuts |  | ok (-9.6 dB) | ok (0.946%) |
| 14 | Link L/R Gains | random state 1 | CONDITIONAL (5.1 dB) | ok (2.016%) |
| 15 | Mono Maker |  | ok (-24.1 dB) | ok (0.440%) |
| 16 | Mono Maker Frequency | random state 1 | CONDITIONAL (5.1 dB) | ok (0.246%) |
| 17 | Meter Mode | Meter Type=0 | excused (-240.0 dB) | ok (0.423%) |
| 18 | Circuit Engine |  | ok (-23.9 dB) | ok (0.310%) |
| 19 | Preamp Oversampling |  | ok (-8.7 dB) | ok (0.539%) |
| 20 | Input / Output Gain Compensation |  | excused (-240.0 dB) | ok (0.904%) |
| 21 | Meter Type |  | excused (-240.0 dB) | ok (0.454%) |
| 22 | RMS +3 | Meter Type=0.2 | excused (-240.0 dB) | ok (0.493%) |
| 23 | RMS Weighting | Meter Type=0.2 | excused (-240.0 dB) | ok (0.435%) |
| 24 | Bypass |  | ok (0.9 dB) | ok (0.202%) |
| 25 | Wet |  | ok (0.9 dB) | ok (0.214%) |
| 26 | Delta |  | ok (-4.4 dB) | NOT SHOWN (0.000%) |
