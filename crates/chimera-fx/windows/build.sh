#!/usr/bin/env bash
# Build CHIMERA FX for Windows (x64), in Git Bash, into target/fx: CHIMERA-FX.clap and CHIMERA-FX.vst3.
# Both hold the same DLL: it exports clap_entry, and clap-wrapper adds the VST3 entry point. Unsigned.
#
#   crates/chimera-fx/windows/build.sh
# Copy CHIMERA-FX.clap into your CLAP folder (C:\Program Files\Common Files\CLAP, or
# %LOCALAPPDATA%\Programs\Common\CLAP) and CHIMERA-FX.vst3 into C:\Program Files\Common Files\VST3,
# then rescan in the host.
set -euo pipefail
cd "$(dirname "$0")/../../.."

cargo build -p chimera-fx --profile plugin

out=target/fx
rm -rf "$out"
mkdir -p "$out/CHIMERA-FX.vst3/Contents/x86_64-win" "$out/CHIMERA-FX.vst3/Contents/Resources"
cp target/plugin/chimera_fx.dll "$out/CHIMERA-FX.clap"
cp target/plugin/chimera_fx.dll "$out/CHIMERA-FX.vst3/Contents/x86_64-win/CHIMERA-FX.vst3"
cp LICENSE "$out/CHIMERA-FX.vst3/Contents/Resources/"
echo "built $out/CHIMERA-FX.clap and $out/CHIMERA-FX.vst3"
