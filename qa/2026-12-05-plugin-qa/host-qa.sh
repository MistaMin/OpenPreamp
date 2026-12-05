#!/bin/bash
set -u
qa=/Volumes/Developer/OpenGrid/OpenPreamp/qa/2026-12-05-plugin-qa
wiki='/Volumes/Developer/DSP Engineering Wiki/skills/plugin-daw-test/scripts'
repo=/Volumes/Developer/OpenGrid/OpenPreamp
py=/opt/homebrew/bin/python3.14
plugins="$HOME/Library/Audio/Plug-Ins"
reaper="$qa/reaper"
mkdir -p "$reaper"
for pair in 'VST3:OpenPreamp QA26.vst3' 'Components:OpenPreamp QA26.component' 'CLAP:OpenPreamp QA26.clap' 'LV2:OpenPreampQA26.lv2'; do
  folder=${pair%%:*}
  bundle=${pair#*:}
  if [[ -e "$plugins/$folder/$bundle" ]]; then
    echo "Existing QA test bundle requires identity check: $plugins/$folder/$bundle"
    exit 1
  fi
  ditto "$qa/bundles/$bundle" "$plugins/$folder/$bundle" || exit
 done
auval -v aufx QA26 OPre > "$qa/validators/auval.txt" 2>&1
pluginval='/Volumes/Developer/OpenGrid/Blue Channel/build/pluginval/pluginval.app/Contents/MacOS/pluginval'
for ext in vst3 component; do
  "$pluginval" --strictness-level 10 --validate "$qa/bundles/OpenPreamp QA26.$ext" > "$qa/validators/pluginval-$ext.txt" 2>&1
  printf 'pluginval %s exit %s\n' "$ext" "$?"
done
AAX_VALIDATOR='/Volumes/Developer 2/Dependencies/aax-validator-dsh-2024-6-0-138bab0d-mac-arm64' bash "$wiki/aax_validate.sh" "$qa/bundles/OpenPreamp QA26.aaxplugin" "$qa/validators/aax-escalated" > "$qa/validators/aax-escalated.txt" 2>&1 &
"$py" "$wiki/og9_setup.py" > "$qa/og9-setup.txt" 2>&1 &
if ! "$py" "$wiki/reaper_qa.py" launch --qa-dir "$reaper" > "$reaper/launch.txt" 2>&1; then
  cat "$reaper/launch.txt"
  exit 1
fi
trap '"$py" "$wiki/reaper_qa.py" quit --qa-dir "$reaper" > "$reaper/quit.txt" 2>&1' EXIT
for format in VST3 CLAP AU; do
  "$py" "$wiki/reaper_qa.py" suite --qa-dir "$reaper" --fx "$format: OpenPreamp QA26" --exceptions "$repo/qa/exceptions.txt" > "$reaper/suite-$format.txt" 2>&1
  printf 'REAPER %s exit %s\n' "$format" "$?"
  for ext in md json; do
    [[ -f "$reaper/report.$ext" ]] && cp "$reaper/report.$ext" "$reaper/report-$format.$ext"
  done
  /usr/sbin/lsof -p "$(cat "$reaper/reaper.pid")" | grep 'OpenPreamp.*QA26' > "$reaper/loaded-$format.txt"
done
