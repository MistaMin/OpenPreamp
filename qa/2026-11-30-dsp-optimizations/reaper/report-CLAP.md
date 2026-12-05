# Plugin QA: CLAP: OpenPreamp dsp-optimizations (OpenGrid)

| Check | Status | Detail |
|---|---|---|
| loads | PASS | CLAP: OpenPreamp dsp-optimizations (OpenGrid), 27 parameters |
| finite output | PASS | peak -5.9 dBFS |
| not silent | PASS | rms -15.4 dBFS |
| deterministic render | PASS | repeat differs by -240.0 dB |
| editor opens | PASS | 600x667, 0.0% animates by itself |
| every parameter changes the sound | PASS |  |
| every parameter is shown in the GUI | FAIL | Preamp Type, Preamp Pad, Preamp Gain, Preamp Bypass, Modeled Preamp, Output Gain, Legacy 4x Oversampling, VU Source, Right / Side Input Gain, Right / Side Output Gain, Mid / Side, High Pass, Low Pass, Input Cuts, Link L/R Gains, Mono Maker, Mono Maker Frequency, Meter Mode, Circuit Engine, Preamp Oversampling, Input / Output Gain Compensation, Meter Type, RMS +3, RMS Weighting, Bypass, Wet, Delta |
| state survives save and reopen | PASS |  |
| editor reopens | PASS | 5 close/open cycles |

| # | Parameter | Context | Audio | Visual |
|---|---|---|---|---|
| 0 | Preamp Type |  | ok (0.8 dB) | NOT SHOWN (0.000%) |
| 1 | Preamp Pad |  | ok (-3.2 dB) | NOT SHOWN (0.000%) |
| 2 | Preamp Gain |  | ok (3.3 dB) | NOT SHOWN (0.000%) |
| 3 | Preamp Bypass |  | ok (0.9 dB) | NOT SHOWN (0.000%) |
| 4 | Modeled Preamp |  | ok (0.4 dB) | NOT SHOWN (0.000%) |
| 5 | Output Gain |  | ok (-0.6 dB) | NOT SHOWN (0.000%) |
| 6 | Legacy 4x Oversampling |  | ok (-11.6 dB) | NOT SHOWN (0.000%) |
| 7 | VU Source |  | excused (-240.0 dB) | NOT SHOWN (0.000%) |
| 8 | Right / Side Input Gain |  | ok (3.3 dB) | NOT SHOWN (0.000%) |
| 9 | Right / Side Output Gain |  | ok (-0.6 dB) | NOT SHOWN (0.000%) |
| 10 | Mid / Side |  | ok (-10.8 dB) | NOT SHOWN (0.000%) |
| 11 | High Pass |  | ok (-5.7 dB) | NOT SHOWN (0.000%) |
| 12 | Low Pass |  | ok (-5.9 dB) | NOT SHOWN (0.000%) |
| 13 | Input Cuts |  | ok (-9.6 dB) | NOT SHOWN (0.000%) |
| 14 | Link L/R Gains | random state 1 | CONDITIONAL (5.1 dB) | NOT SHOWN (0.000%) |
| 15 | Mono Maker |  | ok (-24.1 dB) | NOT SHOWN (0.000%) |
| 16 | Mono Maker Frequency | random state 1 | CONDITIONAL (5.1 dB) | NOT SHOWN (0.000%) |
| 17 | Meter Mode |  | excused (-138.5 dB) | NOT SHOWN (0.000%) |
| 18 | Circuit Engine |  | ok (-23.9 dB) | NOT SHOWN (0.000%) |
| 19 | Preamp Oversampling |  | ok (-8.7 dB) | NOT SHOWN (0.000%) |
| 20 | Input / Output Gain Compensation |  | excused (-240.0 dB) | NOT SHOWN (0.000%) |
| 21 | Meter Type |  | excused (-240.0 dB) | NOT SHOWN (0.000%) |
| 22 | RMS +3 |  | excused (-240.0 dB) | NOT SHOWN (0.000%) |
| 23 | RMS Weighting |  | excused (-240.0 dB) | NOT SHOWN (0.000%) |
| 24 | Bypass |  | ok (0.9 dB) | NOT SHOWN (0.000%) |
| 25 | Wet |  | ok (0.9 dB) | NOT SHOWN (0.000%) |
| 26 | Delta |  | ok (0.9 dB) | NOT SHOWN (0.000%) |
