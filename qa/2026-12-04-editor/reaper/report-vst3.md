# Plugin QA: VST3: OpenPreamp editor (OpenGrid)

| Check | Status | Detail |
|---|---|---|
| loads | PASS | VST3: OpenPreamp editor (OpenGrid), 28 parameters |
| finite output | PASS | peak -5.9 dBFS |
| not silent | PASS | rms -15.4 dBFS |
| deterministic render | PASS | repeat differs by -240.0 dB |
| editor opens | PASS | 0x0, 0.4% animates by itself |
| every parameter changes the sound | PASS |  |
| every parameter is shown in the GUI | PASS |  |
| state survives save and reopen | PASS |  |
| editor reopens | PASS | 5 close/open cycles |

| # | Parameter | Context | Audio | Visual |
|---|---|---|---|---|
| 0 | Preamp Type |  | ok (0.8 dB) | ok (69.501%) |
| 1 | Preamp Pad |  | ok (-3.2 dB) | ok (0.588%) |
| 2 | Preamp Gain |  | ok (3.3 dB) | ok (0.737%) |
| 3 | Preamp Bypass |  | ok (0.9 dB) | ok (5.179%) |
| 4 | Modeled Preamp |  | ok (0.4 dB) | ok (0.490%) |
| 5 | Output Gain |  | ok (-0.6 dB) | ok (0.694%) |
| 6 | Legacy 4x Oversampling | Preamp Oversampling=0 | ok (-8.7 dB) | ok (0.764%) |
| 7 | VU Source |  | excused (-240.0 dB) | ok (1.112%) |
| 8 | Right / Side Input Gain |  | ok (3.3 dB) | ok (0.708%) |
| 9 | Right / Side Output Gain |  | ok (-0.6 dB) | ok (0.594%) |
| 10 | Mid / Side |  | ok (-10.8 dB) | ok (1.274%) |
| 11 | High Pass |  | ok (-5.7 dB) | ok (0.530%) |
| 12 | Low Pass |  | ok (-5.9 dB) | ok (0.216%) |
| 13 | Input Cuts |  | ok (-9.6 dB) | ok (0.888%) |
| 14 | Link L/R Gains | random state 1 | CONDITIONAL (5.1 dB) | ok (2.170%) |
| 15 | Mono Maker |  | ok (-24.1 dB) | ok (0.566%) |
| 16 | Mono Maker Frequency | random state 1 | CONDITIONAL (5.1 dB) | ok (0.499%) |
| 17 | Meter Mode | Meter Type=0 | excused (-240.0 dB) | ok (0.668%) |
| 18 | Circuit Engine |  | ok (-23.9 dB) | ok (0.512%) |
| 19 | Preamp Oversampling |  | ok (-8.7 dB) | ok (0.732%) |
| 20 | Input / Output Gain Compensation |  | excused (-240.0 dB) | ok (1.064%) |
| 21 | Meter Type |  | excused (-240.0 dB) | ok (0.690%) |
| 22 | RMS +3 | Meter Type=0.2 | excused (-240.0 dB) | ok (0.750%) |
| 23 | RMS Weighting | Meter Type=0.2 | excused (-240.0 dB) | ok (0.703%) |
| 24 | Bypass |  | ok (0.9 dB) | ok (0.127%) |
| 25 | Bypass |  | ok (0.9 dB) | ok (0.656%) |
| 26 | Wet |  | ok (0.9 dB) | ok (0.351%) |
| 27 | Delta |  | ok (-4.4 dB) | ok (0.436%) |
