# OpenPreamp 1.4.0: release ledger, 2026-11-29

1.3.0 (C++) to 1.4.0 (Rust, OpenPluginSDK main 247999b). Source commit 5869fa6 for every platform
(`build-env.txt`). The owner chose the version and a full release (GitHub and the Plugin Manager)
knowing that 1.4.0 has no plugin window. Nothing is published until the owner approves these files.

## Files

| File | Size | SHA-256 |
| --- | --- | --- |
| `OpenPreamp-1.4.0-macos.pkg` | 7,772,160 | `1d849190a587d183cdda8bb0896ddc931b7a95ab695f4bd397f87e7d00e538f9` |
| `OpenPreamp-1.4.0-windows-x64-setup.exe` | 2,867,428 | `db6e2336611692e84a9efbee4181b647bd77ffa3325ec6eba6f9a9fbce2db5f9` |
| `OpenPreamp-1.4.0-linux-x86_64.tar.gz` | 6,815,547 | `9002ba6bccd60fb97b8df396d380c654f16f83d69603816be61726e7c02054e3` |

`opengrid-manifest.json` (schema 2) lists the three, all `modern`.

## Scope

| # | Item | Evidence | Status |
| --- | --- | --- | --- |
| R1 | Parameters, ids, ranges, state and sound of 1.3.0 | `../2026-11-26-rust-port/README.md` | verified (harness) |
| R2 | Tests on SDK 247999b: lint, clippy, release tests, strict fuzz, soak of 24 seeds, bench | `../2026-11-28-rust-port-formats/ledger.md` (run at 1e2d9c7 and d2b6fc3; since then only the version string and documents changed). Quick tier at 5869fa6: PASS | verified |
| R3 | macOS bundles: VST3, AU, CLAP, LV2, AAX; universal (x86_64 arm64), minimum 11.0, version 1.4.0, AU version 66560 | build script checks, `lipo`, `otool`, Info.plist | verified |
| R4 | Developer ID signatures, hardened runtime, timestamp, notarized and stapled; no build path in a binary | build script: `codesign ok` on five bundles; `codesign --verify --deep --strict` after the validators and on the package payload | verified |
| R5 | AAX PACE signature (Signing Only), wrap configuration 9B14E120-CF31-11F1-BD18-005056928F3B | `aax-sign.log` | verified |
| R6 | Validators on the final signed bundles | clap-validator 0.4.1: 34 pass, 0 fail, 10 skipped. pluginval VST3 strictness 10: SUCCESS on arm64 and on the x86_64 slice under Rosetta (GUI tests skipped). VST3 SDK validator: 47 of 47. lv2_validate: 0 errors. AAX Validator 2024.6: 6 of 6, one warning (gaps between registered fields). `validators/`, `aax/` | verified |
| R7 | macOS installer | Developer ID Installer signature, notarized, stapled, `spctl` accepted (`pkg-build.log`); payload: five bundles, licences of this build, the manual PDF; preinstall removes the old LV2 folder; no AppleDouble files | verified (not installed) |
| R8 | Windows x64: VST3, CLAP, LV2, installer | GitHub run 46243785187: release tests PASS, pluginval strictness 10 SUCCESS, clap-validator 33 pass, 0 fail, 11 skipped | verified on the runner; not installed, not used in a host |
| R9 | Linux x86_64: VST3, CLAP, LV2, archive (glibc 2.35) | same run: release tests PASS, lv2_validate 0 errors, pluginval SUCCESS, clap-validator 34 pass, 0 fail | verified on the runner; not used in a host |
| R10 | Audio Unit validation (auval, pluginval AU) | not run: needs the component installed over 1.3.0 | unverified |
| R11 | Hosts: REAPER suite, OpenGrid9 suite, Pro Tools | not run: same reason | unverified |
| R12 | Editor, meters on screen, input and output section | none: 1.4.0 has no plugin window (owner's decision to release without it) | not in this release |
| R13 | Listening | not run | unverified: owner |
| R14 | Documents: release notes, changelog, README, manual note, third-party notices | commit 5869fa6 | done; the manual PDF was not rebuilt and shows the 1.3.0 interface |

## Deviations from the release rules, for the owner

- No plugin window and no standalone app.
- Windows and Linux are built on GitHub's runners (the owner asked for that), and the Windows installer is not code-signed.
- The soak ran on the commit before the version change, not on 5869fa6.
- The x86_64 slice was run only under Rosetta, not on an Intel Mac.

## Exceptions

None added.
