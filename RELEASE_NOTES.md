# OpenPreamp 1.4.0

OpenPreamp is rebuilt in Rust on OpenPluginSDK. The four preamp models, the 24 parameters with their ids and ranges, and the saved state are those of 1.3.0, so sessions and automation made with 1.3.0 open in 1.4.0.

- **No plugin window in this version.** 1.4.0 has no editor of its own: a host shows its generic parameter list, and the VU, RMS and PPM detectors run but have nothing to draw on. The faceplates, knobs and meters of 1.3.0 are not in this build. Keep [1.3.0](https://github.com/MistaMin/OpenPreamp/releases/tag/v1.3.0) if you need the interface.
- **Same sound at 1x.** Every model in Standard, Circuit and HQ nulls against 1.3.0 at 1x (-153 dB RMS or lower), except Standard N-Type on hot material, whose feedback loops are now solved exactly. At 2x and 4x the anti-alias filters are OpenPluginSDK's, so the phase differs from 1.3.0 while the harmonic levels agree.
- **Circuit keeps its anti-aliasing at 2x and 4x.** 1.3.0 turned ADAA off above 1x. Circuit at 2x now measures 8 to 21 dB less aliasing on a +6 dBFS tone, and at 4x it is about as clean as a plain 8x render.
- **Frequencies show one decimal** (High Pass, Low Pass, Mono Maker), so the text a host shows reads back to the same value.
- **Formats:** macOS 11 or later, universal (Apple silicon and Intel): VST3, Audio Unit, CLAP, LV2 and a PACE-signed AAX, in one signed and notarized installer. Windows 10 or later, x64: VST3, CLAP and LV2 in one installer. Linux x86_64 (glibc 2.35 or later): VST3, CLAP and LV2 in a tar archive. No standalone app.

## Known limits

- No plugin window (see above).
- The Windows installer is not code-signed; Windows shows its unknown-publisher prompt.
- The Windows and Linux builds passed their tests and validators on build machines and have not been used in a host by a person.
- The illustrated manual still describes the 1.3.0 interface; the parameter descriptions apply to 1.4.0.

See [user manual](Docs/UserManual.md), [metering reference](Docs/METERING.md) and [version history](CHANGELOG.md).
