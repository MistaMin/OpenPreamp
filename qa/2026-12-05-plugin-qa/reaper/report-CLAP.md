# Plugin QA: CLAP: OpenPreamp QA26

| Check | Status | Detail |
|---|---|---|
| loads | PASS | CLAP: OpenPreamp QA26 (OpenGrid), 27 parameters |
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
| 0 | Preamp Type |  | ok (0.8 dB) | ok (65.842%) |
| 1 | Preamp Pad |  | ok (-3.2 dB) | ok (4.242%) |
| 2 | Preamp Gain |  | ok (3.3 dB) | ok (4.209%) |
| 3 | Preamp Bypass |  | ok (0.9 dB) | ok (8.230%) |
| 4 | Modeled Preamp |  | ok (0.4 dB) | ok (4.340%) |
| 5 | Output Gain |  | ok (-0.6 dB) | ok (4.123%) |
| 6 | Legacy 4x Oversampling | Preamp Oversampling=0 | ok (0.3 dB) | ok (4.339%) |
| 7 | VU Source |  | excused (-240.0 dB) | ok (4.331%) |
| 8 | Right / Side Input Gain |  | ok (3.3 dB) | ok (4.355%) |
| 9 | Right / Side Output Gain |  | ok (-0.6 dB) | ok (4.398%) |
| 10 | Mid / Side |  | ok (-0.7 dB) | ok (3.546%) |
| 11 | High Pass |  | ok (-5.7 dB) | ok (4.333%) |
| 12 | Low Pass |  | ok (-5.9 dB) | ok (4.340%) |
| 13 | Input Cuts |  | ok (-9.6 dB) | ok (4.331%) |
| 14 | Link L/R Gains | random state 1 | CONDITIONAL (5.1 dB) | ok (5.680%) |
| 15 | Mono Maker |  | ok (-24.1 dB) | ok (3.894%) |
| 16 | Mono Maker Frequency | random state 1 | CONDITIONAL (5.1 dB) | ok (4.343%) |
| 17 | Meter Mode | Meter Type=0 | excused (-240.0 dB) | ok (4.311%) |
| 18 | Circuit Engine |  | ok (-23.9 dB) | ok (4.226%) |
| 19 | Preamp Oversampling |  | ok (-8.7 dB) | ok (4.333%) |
| 20 | Input / Output Gain Compensation |  | excused (-240.0 dB) | ok (3.650%) |
| 21 | Meter Type |  | excused (-240.0 dB) | ok (4.347%) |
| 22 | RMS +3 | Meter Type=0.2 | excused (-240.0 dB) | ok (4.282%) |
| 23 | RMS Weighting | Meter Type=0.2 | excused (-240.0 dB) | ok (4.271%) |
| 24 | Bypass |  | ok (0.9 dB) | excused (4.499%) |
| 25 | Wet |  | ok (0.9 dB) | excused (4.338%) |
| 26 | Delta |  | ok (0.9 dB) | excused (4.316%) |
