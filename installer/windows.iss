; Windows installer for OpenPreamp: VST3, CLAP and LV2, one choice per format.
; Built by .github/workflows/native-builds.yml:
;   iscc /DVersion=1.4.0 /DDist=<plug-ins> /DRoot=<repository> /DOut=<output folder> installer\windows.iss
#ifndef Version
  #define Version "0.0.0"
#endif
#ifndef Dist
  #define Dist "..\out"
#endif
#ifndef Root
  #define Root ".."
#endif
#ifndef Out
  #define Out "..\dist"
#endif

; No AppId and the folder of the 1.3.0 installer, so this installs over it as an upgrade.
[Setup]
AppName=OpenPreamp
AppVersion={#Version}
AppPublisher=OpenGrid
AppPublisherURL=https://opengrid.studio
DefaultDirName={commonpf64}\OpenPreamp
DisableDirPage=yes
DisableProgramGroupPage=yes
ArchitecturesAllowed=x64compatible
ArchitecturesInstallIn64BitMode=x64compatible
MinVersion=10.0
PrivilegesRequired=admin
LicenseFile={#Root}\BINARY_LICENSE.txt
OutputBaseFilename=OpenPreamp-{#Version}-windows-x64-setup
OutputDir={#Out}
Compression=lzma2
SolidCompression=yes
UninstallDisplayName=OpenPreamp {#Version}

[Types]
Name: "full"; Description: "VST3, CLAP and LV2"
Name: "custom"; Description: "Choose formats"; Flags: iscustom

[Components]
Name: "vst3"; Description: "VST3 plug-in"; Types: full
Name: "clap"; Description: "CLAP plug-in"; Types: full
Name: "lv2"; Description: "LV2 plug-in"; Types: full

[Files]
Source: "{#Dist}\OpenPreamp.vst3\*"; DestDir: "{commoncf64}\VST3\OpenPreamp.vst3"; Components: vst3; Flags: recursesubdirs ignoreversion
Source: "{#Dist}\OpenPreamp.clap"; DestDir: "{commoncf64}\CLAP"; Components: clap; Flags: ignoreversion
Source: "{#Dist}\OpenPreamp.lv2\*"; DestDir: "{commoncf64}\LV2\OpenPreamp.lv2"; Components: lv2; Flags: recursesubdirs ignoreversion
Source: "{#Root}\LICENSE"; DestDir: "{app}"; DestName: "LICENSE (MIT, source code).txt"
Source: "{#Root}\BINARY_LICENSE.txt"; DestDir: "{app}"; DestName: "ReadMe - License (Freeware).txt"
Source: "{#Root}\RELEASE_NOTES.md"; DestDir: "{app}"
; the licences of what is in these binaries (no Audio Unit, no AAX, nothing of the 1.3.0 C++ source)
Source: "{#Root}\Licenses\third-party\OpenPluginSDK-LICENSE-MIT.txt"; DestDir: "{app}\Licenses\third-party"
Source: "{#Root}\Licenses\third-party\OpenPluginSDK-LICENSE-APACHE.txt"; DestDir: "{app}\Licenses\third-party"
Source: "{#Root}\Licenses\third-party\VST3-SDK-LICENSE-MIT.txt"; DestDir: "{app}\Licenses\third-party"
Source: "{#Root}\Licenses\third-party\VST-TRADEMARK-NOTICE.txt"; DestDir: "{app}\Licenses\third-party"
Source: "{#Root}\Licenses\third-party\CLAP-LICENSE.txt"; DestDir: "{app}\Licenses\third-party"
Source: "{#Root}\Licenses\third-party\Rust-crates-LICENSES.txt"; DestDir: "{app}\Licenses\third-party"
