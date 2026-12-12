#!/usr/bin/env bash
# Build CHIMERA.clap, CHIMERA.vst3 and CHIMERA.component on macOS, as universal binaries, into
# target/bundled, and CHIMERA-FX.clap, .vst3 and .component beside them (the FX: --features fx). The
# bundles of one variant hold the same dylib: it exports clap_entry, and clap-wrapper adds the VST3 and
# AUv2 entry points. The AU type comes from the plist (Info.fx.component.plist: aufx for the FX). They're signed with $CHIMERA_SIGN_IDENTITY when it's set (CI, from
# sign.sh keychain), and ad hoc otherwise.
#
#   crates/chimera-plugin/macos/build.sh           build
#   crates/chimera-plugin/macos/build.sh --install build, then copy into ~/Library/Audio/Plug-Ins
set -euo pipefail
cd "$(git rev-parse --show-toplevel)"

version=$(sed -n '/^\[workspace.package\]/,/^\[/s/^version = "\(.*\)"/\1/p' Cargo.toml)
targets=(aarch64-apple-darwin x86_64-apple-darwin)
out=target/bundled
here=crates/chimera-plugin/macos

# The page the editor shows is embedded by build.rs, so it has to exist first.
bun install --frozen-lockfile
bun run build

# The instrument, then the FX (--features fx): a universal dylib per variant. The target directory is
# shared, so each build is copied out before the next one replaces it.
build_variant() { # instrument or fx
  local variant=$1 target
  local libs=()
  for target in "${targets[@]}"; do
    if [ "$variant" = fx ]; then
      cargo build -p chimera-plugin --profile plugin --target "$target" --features fx
    else
      cargo build -p chimera-plugin --profile plugin --target "$target"
    fi
    cp "target/$target/plugin/libchimera_plugin.dylib" "target/libchimera_plugin.$variant.$target.dylib"
    libs+=("target/libchimera_plugin.$variant.$target.dylib")
  done
  lipo -create "${libs[@]}" -output "target/libchimera_plugin.$variant.universal.dylib"
  lipo -info "target/libchimera_plugin.$variant.universal.dylib"
}
build_variant instrument
build_variant fx

mkdir -p "$out"
bun tools/third-party-notices.ts > "$out/THIRD-PARTY-LICENSES.txt"

# name (CHIMERA or CHIMERA-FX), extension, Info.plist template, dylib, bundle identifier
bundle() {
  local dir="$out/$1.$2"
  rm -rf "$dir"
  mkdir -p "$dir/Contents/MacOS"
  mkdir -p "$dir/Contents/Resources"
  cp "$4" "$dir/Contents/MacOS/$1"
  cp LICENSE "$out/THIRD-PARTY-LICENSES.txt" "$dir/Contents/Resources/"
  # the template names the bundle CHIMERA; for the FX, its name and identifier
  sed -e "s/@VERSION@/$version/g" -e "s|<string>CHIMERA</string>|<string>$1</string>|" -e "s|com.github.jamesondh.chimera.$2|$5|" "$here/$3" > "$dir/Contents/Info.plist"
  printf 'BNDL????' > "$dir/Contents/PkgInfo"
  if [ -n "${CHIMERA_SIGN_IDENTITY:-}" ]; then
    # notarisation wants the hardened runtime and a secure timestamp
    codesign --force --options runtime --timestamp --sign "$CHIMERA_SIGN_IDENTITY" "$dir"
  else
    codesign --force --sign - "$dir"
  fi
  plutil -lint "$dir/Contents/Info.plist"
}
bundle CHIMERA clap Info.clap.plist target/libchimera_plugin.instrument.universal.dylib com.github.jamesondh.chimera.clap
bundle CHIMERA vst3 Info.vst3.plist target/libchimera_plugin.instrument.universal.dylib com.github.jamesondh.chimera.vst3
bundle CHIMERA component Info.component.plist target/libchimera_plugin.instrument.universal.dylib com.github.jamesondh.chimera.component
bundle CHIMERA-FX clap Info.clap.plist target/libchimera_plugin.fx.universal.dylib com.github.jamesondh.chimera-fx.clap
bundle CHIMERA-FX vst3 Info.vst3.plist target/libchimera_plugin.fx.universal.dylib com.github.jamesondh.chimera-fx.vst3
bundle CHIMERA-FX component Info.fx.component.plist target/libchimera_plugin.fx.universal.dylib com.github.jamesondh.chimera-fx.component

if [ "${1:-}" = "--install" ]; then
  base="$HOME/Library/Audio/Plug-Ins"
  # the instrument and the FX, each into its format's folder (the FX's AU is what auval checks in CI)
  for pair in CHIMERA.clap:CLAP CHIMERA.vst3:VST3 CHIMERA.component:Components CHIMERA-FX.clap:CLAP CHIMERA-FX.vst3:VST3 CHIMERA-FX.component:Components; do
    name=${pair%:*}
    folder=${pair#*:}
    mkdir -p "$base/$folder"
    rm -rf "$base/$folder/$name"
    cp -R "$out/$name" "$base/$folder/"
  done
  # the AU registry caches what it has seen
  killall -9 AudioComponentRegistrar 2>/dev/null || true
  echo "installed into $base"
fi
