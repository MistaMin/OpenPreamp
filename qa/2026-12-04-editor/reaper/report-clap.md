# Plugin QA: CLAP: OpenPreamp editor (OpenGrid)

| Check | Status | Detail |
|---|---|---|
| loads | PASS | CLAP: OpenPreamp editor (OpenGrid), 27 parameters |
| finite output | PASS | peak -5.9 dBFS |
| not silent | PASS | rms -15.4 dBFS |
| deterministic render | PASS | repeat differs by -240.0 dB |
| editor opens | PASS | 0x0, 6.4% animates by itself |
| every parameter changes the sound | PASS |  |
| every parameter is shown in the GUI | PASS |  |
| state survives save and reopen | PASS |  |
| editor reopens | PASS | 5 close/open cycles |

| # | Parameter | Context | Audio | Visual |
|---|---|---|---|---|
| 0 | Preamp Type |  | ok (0.8 dB) | ok (64.507%) |
| 1 | Preamp Pad |  | ok (-3.2 dB) | ok (0.279%) |
| 2 | Preamp Gain |  | ok (3.3 dB) | ok (0.413%) |
| 3 | Preamp Bypass |  | ok (0.9 dB) | ok (4.912%) |
| 4 | Modeled Preamp |  | ok (0.4 dB) | ok (0.259%) |
| 5 | Output Gain |  | ok (-0.6 dB) | ok (0.427%) |
| 6 | Legacy 4x Oversampling | Preamp Oversampling=0 | ok (0.3 dB) | ok (0.604%) |
| 7 | VU Source |  | excused (-240.0 dB) | ok (0.251%) |
| 8 | Right / Side Input Gain |  | ok (3.3 dB) | ok (0.415%) |
| 9 | Right / Side Output Gain |  | ok (-0.6 dB) | ok (0.295%) |
| 10 | Mid / Side |  | ok (-0.7 dB) | ok (1.042%) |
| 11 | High Pass |  | ok (-5.7 dB) | ok (0.347%) |
| 12 | Low Pass |  | ok (-5.9 dB) | ok (0.276%) |
| 13 | Input Cuts |  | ok (-9.6 dB) | ok (0.259%) |
| 14 | Link L/R Gains | random state 1 | CONDITIONAL (5.1 dB) | ok (2.056%) |
| 15 | Mono Maker |  | ok (-24.1 dB) | ok (0.700%) |
| 16 | Mono Maker Frequency | random state 1 | CONDITIONAL (5.1 dB) | ok (0.299%) |
| 17 | Meter Mode | Meter Type=0 | excused (-240.0 dB) | ok (0.431%) |
| 18 | Circuit Engine |  | ok (-23.9 dB) | ok (0.369%) |
| 19 | Preamp Oversampling |  | ok (-8.7 dB) | ok (0.600%) |
| 20 | Input / Output Gain Compensation |  | excused (-240.0 dB) | ok (0.911%) |
| 21 | Meter Type |  | excused (-240.0 dB) | ok (0.460%) |
| 22 | RMS +3 | Meter Type=0.2 | excused (-240.0 dB) | ok (0.494%) |
| 23 | RMS Weighting | Meter Type=0.2 | excused (-240.0 dB) | ok (0.456%) |
| 24 | Bypass |  | ok (0.9 dB) | ok (0.533%) |
| 25 | Wet |  | ok (0.9 dB) | ok (0.256%) |
| 26 | Delta |  | ok (-4.4 dB) | ok (0.276%) |
