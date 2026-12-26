# OpenPreamp

**Circuit colour. Independent meters. Stereo and Mid/Side control.**

![OpenPreamp 1.1.2 GUI](Docs/OpenPreamp-1.1.2-preview.png)

OpenPreamp is a preamp and metering tool from **OpenGrid / Marcos Quirino Deida**,
extracted from HybridEQ. Four preamp models, two independent processing streams,
and a compact resizable interface - without a parametric EQ or separate
harmonics engine.

## Version 1.4.0

- Rebuilt in Rust on OpenPluginSDK. Sessions and automation made with 1.3.0 load.
- **No plugin window in this version:** a host shows its generic parameter list. The pictures on this page show the 1.3.0 interface, which is not in 1.4.0. Keep [1.3.0](https://github.com/MistaMin/OpenPreamp/releases/tag/v1.3.0) if you need it.
- The Circuit engine keeps its anti-aliasing at 2x and 4x.
- macOS, Windows and Linux builds from one source.

**On `main`, not released yet:** the plugin window is back, and the DSP is faster. See [Unreleased](CHANGELOG.md#unreleased), including a known fault of the LV2 meters on Linux.

## Download

| Platform | File | Formats |
|---|---|---|
| macOS 11 or later, Apple silicon and Intel | [OpenPreamp-1.4.0-macos.pkg](https://github.com/MistaMin/OpenPreamp/releases/download/v1.4.0/OpenPreamp-1.4.0-macos.pkg) | VST3, Audio Unit, CLAP, LV2, AAX |
| Windows 10 or later, x64 | [OpenPreamp-1.4.0-windows-x64-setup.exe](https://github.com/MistaMin/OpenPreamp/releases/download/v1.4.0/OpenPreamp-1.4.0-windows-x64-setup.exe) | VST3, CLAP, LV2 |
| Linux x86_64, glibc 2.35 or later | [OpenPreamp-1.4.0-linux-x86_64.tar.gz](https://github.com/MistaMin/OpenPreamp/releases/download/v1.4.0/OpenPreamp-1.4.0-linux-x86_64.tar.gz) | VST3, CLAP, LV2 |

The macOS installer is signed with a Developer ID and notarized by Apple, and its AAX plug-in is PACE-signed for Pro Tools. The Windows installer is not code-signed. There is no standalone app, no Windows ARM64 build and no Linux aarch64 build of 1.4.0. The Linux archive unpacks to `usr/lib/vst3`, `usr/lib/clap` and `usr/lib/lv2`.

[Release notes](RELEASE_NOTES.md) · [Online manual](Docs/UserManual.md) · [Version history](CHANGELOG.md)

## Shape the drive, choose the model

- **Off first in the model menu**, then Brit, N-Type, FSF and A-Type. New
  instances select N-Type. Model colours remain distinct on the refreshed navy
  hardware faceplate, with tactile vector knobs and cream VU meters.
- **Standard:** lighter preamp models. **Circuit:** reduced circuit models.
  **HQ:** full component networks; the factory default engine.
- Explicit **1x / 2x / 4x** oversampling for every engine. Initial rates are 1x
  for Standard/Circuit and 2x for HQ; a manual rate choice is then retained. 2x uses IIR; 4x uses FIR resampling.
- **ADAA** runs at 1x for Standard and Circuit; from 1.4.0 Circuit keeps it at 2x and 4x.
  HQ does not use ADAA. 1.1.2 upgrades to HybridEQ's Residual ADAA architecture for transparent high-end response (<0.005 dB change at 20 kHz). Legacy sessions retain their previous rate settings.
- Independent **input and output trims**, shared **PAD**, and **L/R LINK**.
- **GAIN COMPENSATION** moves input/output inversely, independently of L/R Link.
  Wheel-edit hovered or clicked gain/frequency knobs. The top controls are centered.
- **MS MODE** encodes before the preamp and decodes after downsampling. Link
  greys out while Mid and Side remain independently adjustable.
- Shared **12 dB/octave high/low cuts** and a **6 dB/octave Side-only mono maker**.
  All cuts, gain trims and M/S matrices run at session rate outside oversampling.
- Unreleased metering update: **VU, RMS, K-12/14/20, DIN, Nordic, BBC and EBU**, AES-17 normalization and A/B/C/D/K weighting; see [metering details](Docs/METERING.md).
- Two independent meters with **Input/Output** source keys and legacy **Peak/RMS**
  choices selected directly on click, peak bars, peak hold and resettable clip lamps.
- Proportional resizing from **400 x 296** to **1500 x 1110**; default 1000 x 740.

![Mid/Side controls with Link inactive](Docs/OpenPreamp-1.1.2-ms.png)

The 1.1.2 update brings HybridEQ's Residual ADAA architecture, 47 procedural 3D hardware knob styles via GoodLookinUI, refined model aesthetics,
direct Circuit/HQ and 1x/2x/4x selectors, readouts with units, and compensation-link indicators. Audio processing and parameter identities remain fully compatible.
The [tube preamp plan](Docs/TUBE_PREAMP_ENGINEERING_PLAN.md) is retained and deferred.

## Model appearances

![Brit](Docs/OpenPreamp-1.1.2-brit.png)
![FSF](Docs/OpenPreamp-1.1.2-fsf.png)
![A-Type](Docs/OpenPreamp-1.1.2-atype.png)

## Install

- **macOS:** quit your DAW, open the `.pkg` and follow Installer (administrator authorization is required). It installs to `/Library/Audio/Plug-Ins/` (VST3, Components, CLAP, LV2) and `/Library/Application Support/Avid/Audio/Plug-Ins/` (AAX), over an installed 1.3.0.
- **Windows:** run the setup program and choose the formats. It installs to `Common Files\VST3`, `Common Files\CLAP` and `Common Files\LV2`.
- **Linux:** unpack the archive and copy the three folders under `usr/lib` to `/usr/lib` or to `~/.vst3`, `~/.clap` and `~/.lv2`.

Restart your DAW and rescan.

## How the modeling works

The full circuit path builds component networks, finds their operating points
and repeatedly solves node voltages and branch currents. Capacitors, inductors,
transistors and saturating cores carry state and shape the response. The INPUT
knob drives a fixed-unity internal gain network externally.

![Signal flow and sample-rate boundaries](Docs/OpenPreamp-SignalFlow.png)

HQ selects the full component model. Oversampling is a separate control;
linear phase describes 4x FIR resampling, not the entire plugin. Circuit
uses reduced approximations and has not passed all HQ sound-equivalence gates. Models use estimated parameters
and simplified devices; they are not measured clones of specific hardware.

See the [user manual](Docs/UserManual.md) and
[circuit explanation](CIRCUIT_EXPLAINED.md) for diagrams, model topologies,
calibration, latency, antialiasing and practical limits.

## Build from source

Project source is **MIT licensed**. The plugin is a Rust crate on
[OpenPluginSDK](https://github.com/MistaMin/OpenPluginSDK), which is found next to this
repository, in a `Dependencies` folder, or through `OPENPLUGIN_SDK=<path>`:

```sh
. scripts/sdk_env.sh
cargo test --release
"$SDK_DIR/scripts/build_plugin.sh" --manifest-path Cargo.toml --name OpenPreamp \
  --bundle-id com.OpenGrid.OpenPreamp --manufacturer OpenGrid --ttl-bin lv2_ttl \
  --editor --tail --formats clap,lv2 --out target/dist
```

On Linux use `build_plugin_linux.sh`. Without `--editor` the plugin has no window. The SDK's
`docs/BUILD.md` lists what the other formats need. The plug-ins need the glibc of the system they
are built on or newer, so release files are built on Ubuntu 22.04 by `native-builds.yml`.
The SDK commit to use, and how to move to a newer one, is in the
[release process](Docs/RELEASE_PROCESS.md#openpluginsdk-version).

### The 1.3.0 C++ source

The JUCE source of 1.3.0 is still in the tree. Clone with submodules:

```sh
git clone --recurse-submodules https://github.com/MistaMin/OpenPreamp.git
cd OpenPreamp
cmake -S . -B build -DCMAKE_BUILD_TYPE=Release -DOPENPREAMP_DEVELOPER_MODE=OFF
cmake --build build --config Release --target OpenPreamp_VST3 OpenPreampSmoke OpenPreampADAA -j8
./build/OpenPreampSmoke_artefacts/Release/OpenPreampSmoke
./build/OpenPreampADAA_artefacts/Release/OpenPreampADAA
```

On macOS, also build `OpenPreamp_AU`, `OpenPreamp_LV2` and `OpenPreamp_CLAP`.
On Linux, VST3/LV2/CLAP targets are available; the workflow builds downloadable
CI artifacts. Mac universal packages are added to the release after signing. `OpenPreamp_AAX`
is built when the local Avid SDK is present, then PACE-signed and included in the macOS freeware package. Legacy HybridEQ targets remain in the source tree; its
installer and release scripts do not package OpenPreamp.

Developer builds use `-DOPENPREAMP_DEVELOPER_MODE=ON`. **DEV** opens separate
**Knobs / layout** and **Model looks** tabs. Changes apply immediately and
autosave to `Designs/OpenPreampKnobs.csv` and `Designs/OpenPreampLooks.csv`.
Production builds bake those files into the binary and have no DEV tools or
filesystem autosave. See [release process](Docs/RELEASE_PROCESS.md).

## Measurement development

Development measurement tools compare all four preamps across Standard/Circuit/HQ
and 1x/2x/4x, with calibrated hardware import, repeated captures, aliasing tests,
linear sweep harmonic maps, CSV data and PNG/SVG plots.

[Read the 1.0.3 measurement report](Docs/Measurements-1.0.3/REPORT.md) ·
[Download all charts and raw CSV maps](https://github.com/MistaMin/OpenPreamp/releases/download/v1.0.3/OpenPreamp-1.0.3-Audio-Measurements.zip) ·
[Reproduce the measurements](Docs/MEASUREMENT_PIPELINE.md).

The report contains 92 chart pairs from 72 actual offline captures at 48 kHz/PCM24.
No physical hardware or synthetic hardware overlays are presented. Short fixtures
are development diagnostics; Circuit retains its documented fidelity limits.

## Licensing


[MIT project license](LICENSE) ·
[Official binary-use terms](Licenses/OpenPreamp-BINARY_LICENSE.txt) ·
[Third-party notices](Licenses/OpenPreamp-THIRD_PARTY_NOTICES.txt)

GoodLookinUI is independently MIT licensed. JUCE and format SDKs retain their
own licenses; the MIT source license does not relicense those dependencies.
Complete third-party texts and trademark notices accompany the downloads and
each plugin. Independent builders must comply with the licenses applicable to
their build. The Avid AAX SDK is not in this repository. The macOS package includes the signed AAX binary.
