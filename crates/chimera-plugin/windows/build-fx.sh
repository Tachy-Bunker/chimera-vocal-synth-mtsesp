#!/usr/bin/env bash
# CHIMERA FX for Windows (x64), in Git Bash: the plugin with the oscillator off and the host's audio
# sung through the vocal tract (`--features fx`), into target/fx as CHIMERA-FX.clap and CHIMERA-FX.vst3.
# Built into its own target directory, so it doesn't replace the instrument's DLL. Unsigned.
set -euo pipefail
cd "$(dirname "$0")/../../.."

CARGO_TARGET_DIR=target/fx-build cargo build -p chimera-plugin --profile plugin --features fx

out=target/fx
rm -rf "$out"
mkdir -p "$out/CHIMERA-FX.vst3/Contents/x86_64-win" "$out/CHIMERA-FX.vst3/Contents/Resources"
cp target/fx-build/plugin/chimera_plugin.dll "$out/CHIMERA-FX.clap"
cp target/fx-build/plugin/chimera_plugin.dll "$out/CHIMERA-FX.vst3/Contents/x86_64-win/CHIMERA-FX.vst3"
cp LICENSE "$out/CHIMERA-FX.vst3/Contents/Resources/"
echo "built $out/CHIMERA-FX.clap and $out/CHIMERA-FX.vst3"
