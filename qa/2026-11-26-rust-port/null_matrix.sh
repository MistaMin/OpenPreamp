#!/bin/bash
# Null matrix: 1.3.0 CLAP vs the port's CLAP, CLAP-normalized automation at frame 0.
SP="${1:?usage: null_matrix.sh <work dir holding dist/OpenPreamp.clap>}"; P=/Volumes/Developer/Dependencies/OpenPluginSDK/target/release/openplugin-port
R=/Volumes/Developer/OpenGrid/OpenPreamp/build-release/OpenPreamp_artefacts/Release/CLAP/OpenPreamp.clap
mkdir -p "$SP/null"
run() { # name automation input
  out=$("$P" null "$R" "$SP/dist/OpenPreamp.clap" --input "$3" --rate 48000 --automation "$2" --tolerance 1e-4 --json "$SP/null/$1.json" 2>&1)
  verdict=$(echo "$out" | tail -1)
  worst=$(echo "$out" | grep -o 'max |diff| [0-9.e-]*.*RMS diff [-0-9.]* dB' | awk '{print $3, $(NF-1)}' | sort -g -k1 | tail -1)
  printf "%-26s %-5s maxdiff,rmsdB=%s\n" "$1" "$verdict" "$worst"
}
HOT="0:Preamp Gain=0.6666667"   # +12 dB into the preamp
X1="0:Preamp Oversampling=0.3333333"
i=0; for t in brit:0 ntype:0.25 fsf:0.5 atype:1; do n=${t%%:*}; v=${t##*:}
  run "std-$n-1x"  "$HOT,0:Preamp Type=$v,0:Modeled Preamp=0,$X1" sweep:2
  run "hq-$n-1x"   "$HOT,0:Preamp Type=$v,$X1" sweep:2
  run "circ-$n-1x" "$HOT,0:Preamp Type=$v,0:Circuit Engine=1,$X1" sweep:2
done
run "off"            "0:Preamp Type=0.75" sweep:2
run "tools-std-n"    "$HOT,0:Modeled Preamp=0,$X1,0:Mid / Side=1,0:Mono Maker=1,0:Mono Maker Frequency=0.6033,0:High Pass=0.2959,0:Low Pass=0.8103,0:Right / Side Input Gain=0.5,0:Output Gain=0.4375" noise:2
run "tools-lr-link"  "$HOT,0:Modeled Preamp=0,$X1,0:Mono Maker=1,0:Link L/R Gains=1,0:Preamp Pad=1,0:Output Gain=0.375" noise:2
run "bypass"         "0:Preamp Bypass=1,0:Output Gain=0.625" noise:2
run "legacy-std"     "$HOT,0:Modeled Preamp=0,0:Preamp Oversampling=0" sweep:2
run "hq-ntype-2x"    "$HOT" sweep:2
run "hq-brit-4x"     "$HOT,0:Preamp Type=0,0:Preamp Oversampling=1" sweep:2
run "std-fsf-2x"     "$HOT,0:Preamp Type=0.5,0:Modeled Preamp=0" sweep:2
