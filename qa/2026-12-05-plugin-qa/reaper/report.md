# Plugin QA: AU: OpenPreamp QA26

| Check | Status | Detail |
|---|---|---|
| loads | PASS | AU: OpenPreamp QA26 (OpenGrid), 27 parameters |
| finite output | PASS | peak -5.9 dBFS |
| not silent | PASS | rms -15.4 dBFS |
| deterministic render | PASS | repeat differs by -240.0 dB |
| editor opens | PASS | 1000x793, 6.3% animates by itself |
| every parameter changes the sound | PASS |  |
| every parameter is shown in the GUI | PASS |  |
| state survives save and reopen | PASS |  |
| editor reopens | PASS | 5 close/open cycles |

| # | Parameter | Context | Audio | Visual |
|---|---|---|---|---|
| 0 | Preamp Type |  | ok (0.8 dB) | ok (66.054%) |
| 1 | Preamp Pad |  | ok (-3.2 dB) | ok (4.330%) |
| 2 | Preamp Gain |  | ok (3.3 dB) | ok (4.297%) |
| 3 | Preamp Bypass |  | ok (0.9 dB) | ok (8.321%) |
| 4 | Modeled Preamp |  | ok (0.4 dB) | ok (4.459%) |
| 5 | Output Gain |  | ok (-0.6 dB) | ok (4.325%) |
| 6 | Legacy 4x Oversampling | Preamp Oversampling=0 | ok (0.3 dB) | ok (4.430%) |
| 7 | VU Source |  | excused (-240.0 dB) | ok (5.180%) |
| 8 | Right / Side Input Gain |  | ok (3.3 dB) | ok (4.446%) |
| 9 | Right / Side Output Gain |  | ok (-0.6 dB) | ok (4.485%) |
| 10 | Mid / Side |  | ok (-0.7 dB) | ok (3.638%) |
| 11 | High Pass |  | ok (-5.7 dB) | ok (4.433%) |
| 12 | Low Pass |  | ok (-5.9 dB) | ok (4.415%) |
| 13 | Input Cuts |  | ok (-9.6 dB) | ok (5.095%) |
| 14 | Link L/R Gains | random state 1 | CONDITIONAL (5.1 dB) | ok (5.795%) |
| 15 | Mono Maker |  | ok (-24.1 dB) | ok (3.975%) |
| 16 | Mono Maker Frequency | random state 1 | CONDITIONAL (5.1 dB) | ok (4.422%) |
| 17 | Meter Mode | Meter Type=0 | excused (-240.0 dB) | ok (4.399%) |
| 18 | Circuit Engine |  | ok (-23.9 dB) | ok (4.316%) |
| 19 | Preamp Oversampling |  | ok (-8.7 dB) | ok (4.432%) |
| 20 | Input / Output Gain Compensation |  | excused (-240.0 dB) | ok (3.731%) |
| 21 | Meter Type |  | excused (-240.0 dB) | ok (4.438%) |
| 22 | RMS +3 | Meter Type=0.2 | excused (-240.0 dB) | ok (4.373%) |
| 23 | RMS Weighting | Meter Type=0.2 | excused (-240.0 dB) | ok (4.362%) |
| 24 | Bypass |  | ok (0.9 dB) | excused (4.425%) |
| 25 | Wet |  | ok (0.9 dB) | excused (4.420%) |
| 26 | Delta |  | ok (0.9 dB) | excused (4.407%) |
