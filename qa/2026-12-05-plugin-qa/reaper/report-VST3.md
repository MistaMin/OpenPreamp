# Plugin QA: VST3: OpenPreamp QA26

| Check | Status | Detail |
|---|---|---|
| loads | PASS | VST3: OpenPreamp QA26 (OpenGrid), 28 parameters |
| finite output | PASS | peak -5.9 dBFS |
| not silent | PASS | rms -15.4 dBFS |
| deterministic render | PASS | repeat differs by -240.0 dB |
| editor opens | PASS | 1000x793, 6.4% animates by itself |
| every parameter changes the sound | PASS |  |
| every parameter is shown in the GUI | PASS |  |
| state survives save and reopen | PASS |  |
| editor reopens | PASS | 5 close/open cycles |

| # | Parameter | Context | Audio | Visual |
|---|---|---|---|---|
| 0 | Preamp Type |  | ok (0.8 dB) | ok (64.547%) |
| 1 | Preamp Pad |  | ok (-3.2 dB) | ok (0.251%) |
| 2 | Preamp Gain |  | ok (3.3 dB) | ok (0.381%) |
| 3 | Preamp Bypass |  | ok (0.9 dB) | ok (4.849%) |
| 4 | Modeled Preamp |  | ok (0.4 dB) | ok (0.139%) |
| 5 | Output Gain |  | ok (-0.6 dB) | ok (0.377%) |
| 6 | Legacy 4x Oversampling | Preamp Oversampling=0 | ok (0.3 dB) | ok (0.547%) |
| 7 | VU Source |  | excused (-240.0 dB) | ok (0.966%) |
| 8 | Right / Side Input Gain |  | ok (3.3 dB) | ok (0.376%) |
| 9 | Right / Side Output Gain |  | ok (-0.6 dB) | ok (0.380%) |
| 10 | Mid / Side |  | ok (-0.7 dB) | ok (0.963%) |
| 11 | High Pass |  | ok (-5.7 dB) | ok (0.271%) |
| 12 | Low Pass |  | ok (-5.9 dB) | ok (0.298%) |
| 13 | Input Cuts |  | ok (-9.6 dB) | ok (0.947%) |
| 14 | Link L/R Gains | random state 1 | CONDITIONAL (5.1 dB) | ok (2.015%) |
| 15 | Mono Maker |  | ok (-24.1 dB) | ok (0.639%) |
| 16 | Mono Maker Frequency | random state 1 | CONDITIONAL (5.1 dB) | ok (0.257%) |
| 17 | Meter Mode | Meter Type=0 | excused (-240.0 dB) | ok (0.413%) |
| 18 | Circuit Engine |  | ok (-23.9 dB) | ok (0.295%) |
| 19 | Preamp Oversampling |  | ok (-8.7 dB) | ok (0.539%) |
| 20 | Input / Output Gain Compensation |  | excused (-240.0 dB) | ok (0.861%) |
| 21 | Meter Type |  | excused (-240.0 dB) | ok (0.427%) |
| 22 | RMS +3 | Meter Type=0.2 | excused (-240.0 dB) | ok (0.461%) |
| 23 | RMS Weighting | Meter Type=0.2 | excused (-240.0 dB) | ok (0.433%) |
| 24 | Bypass |  | ok (0.9 dB) | excused (0.184%) |
| 25 | Bypass |  | ok (0.9 dB) | excused (0.489%) |
| 26 | Wet |  | ok (0.9 dB) | excused (0.000%) |
| 27 | Delta |  | ok (-4.4 dB) | excused (0.208%) |
