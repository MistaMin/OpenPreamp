# OpenPreamp release process

## OpenPluginSDK version

OpenPreamp is built and checked against OpenPluginSDK `247999b` (1.0.0-beta). The version is held in
four places, and they move together in one change:

1. the SDK checkout on the build Mac, which every OpenPreamp worktree there shares;
2. `OPENPLUGIN_SDK_REF` in `.github/workflows/native-builds.yml` (Windows and Linux);
3. the SDK copy that the bit-identity gate builds with (`opt100x-evidence/vendor/sdk`, local);
4. `Cargo.lock`, which records the SDK's version number, not its commit.

`Cargo.lock` alone changes nothing: cargo rewrites it to match whichever SDK it finds, and
`--locked` fails when the two disagree. The gate with its old SDK copy says nothing about a new
SDK: build once with each, and compare the audio and the screenshots.

## Release builds

Pass `--editor` to the SDK's build script on every system; without it the plugin has no window.

## Steps for the 1.3.0 C++ build

The steps below were written for the JUCE build. Signing, notarization and publishing still apply.

1. **Freeze the source.** Set VERSION, update CHANGELOG.md and RELEASE_NOTES.md,
   finish the saved design CSVs, and commit the source, screenshots and manual.
   Keep private reference documents, SDKs and AAX binaries out of Git history.
2. **Build production formats.** Use build-release, developer mode OFF, Release,
   arm64 and x86_64, and macOS deployment target 11.0. Build OpenPreamp_VST3,
   OpenPreamp_AU, OpenPreamp_LV2, OpenPreamp_CLAP and OpenPreamp_AAX. Sign AAX
   with PACE wraptool before staging. Do not commit the AAX SDK.
3. **Validate.** Run OpenPreampSmoke and OpenPreampADAA natively and via Rosetta;
   inspect screenshots at minimum/default/maximum sizes. Validate AU and format
   metadata/loading. Test in DAWs, including mono/stereo/M/S, automation, reopen,
   bypass and latency. Automated checks do not replace a listening session.
4. **Build the manual.** Run tools/build_user_manual.py using the bundled Python
   runtime; it uses the smoke test screenshots. Render the PDF and review every
   page. Ship the PDF plus the release notes and every license text.
5. **Stage only public formats.** Run tools/package_openpreamp.py stage. It
   rejects developer builds, non-universal binaries and missing manual/licenses.
   It stages VST3, AU, CLAP, LV2 and the PACE-signed AAX bundle. Inspect the staged directory before upload.
6. **Sign and notarize.** Sign the VST3/AU/CLAP bundles and LV2 executable with
   Developer ID Application, hardened runtime and timestamp. Verify signatures,
   build the system installer with tools/build_openpreamp_installer.py, sign the
   PKG with Developer ID Installer, notarize/staple it, then create/sign the DMG,
   submit it with notarytool, staple
   the accepted ticket and verify Gatekeeper assessment. Keychain identities and
   notary credentials are local; do not commit or export them.
7. **Publish the reviewed files.** Push the MIT source to MistaMin/OpenPreamp;
   tag v1.1.2 and publish the signed/notarized Mac DMG, manual PDF and archive
   checksums. README screenshots and manual links must resolve. Inspect release
   assets again: the signed AAX binary may be included; the AAX SDK, Reference folder and signing credentials must not.

Signing reference: https://developer.apple.com/developer-id/
Notarization reference: https://developer.apple.com/documentation/security/notarizing-macos-software-before-distribution
JUCE licensing reference: https://juce.com/legal/juce-9-licence/

The project source is MIT. Official binary terms and third-party permissions are
separate; the project MIT license does not cover JUCE or the optional AAX SDK.
Public publishing does not establish that an independent builder has permission
to redistribute dependencies under different terms.

Source publication need not wait for binary packaging. Publish the full source
release with the manual and measurement archive, then add validated, signed and
notarized Mac packages to that same release when ready. Do not describe pending
packages as already available. The measurement snapshot records the renderer used
at capture time, independently of later release-binary hashes.

The DMG now contains a product PKG, manual and licenses. See MAC_INSTALLER.md
for exact destinations, duplicate-copy consent, unprivileged cleanup, unattended
behavior, package inspection and signing. Disable bundle relocation so Installer
cannot redirect the system payload into an existing user-folder copy. Never run
a live install or cleanup on the development machine merely to test packaging.
