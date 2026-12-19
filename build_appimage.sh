#!/bin/bash
set -e

APP=Rupos
BIN=rupos
ARCH=$(uname -m)

# Ensure appimagetool exists
if [ ! -f appimagetool-$ARCH.AppImage ]; then
  wget -O appimagetool-$ARCH.AppImage \
    https://github.com/AppImage/AppImageKit/releases/download/continuous/appimagetool-$ARCH.AppImage
  chmod +x appimagetool-$ARCH.AppImage
fi

# Prepare AppDir
rm -rf AppDir
mkdir -p AppDir/usr/bin
cp iconps.png AppDir/

# Copy binary (make sure it's built for correct architecture)
BINARY_PATH="${1:-target/${ARCH}-unknown-linux-gnu/release/${BIN}}"
cp "$BINARY_PATH" AppDir/usr/bin/${BIN}

# Create .desktop
cat > AppDir/${APP}.desktop <<EOF
[Desktop Entry]
Name=${APP}
Comment=Fast async Rust port scanner with TUI
Exec=${BIN}
Icon=iconps
Type=Application
Categories=Utility;Network;
Terminal=true
EOF

# Create AppRun launcher
cat > AppDir/AppRun <<'EOF'
#!/bin/bash
HERE="$(dirname "$(readlink -f "$0")")"
exec "$HERE/usr/bin/rupos" "$@"
EOF
chmod +x AppDir/AppRun

# Build AppImage
echo "🚀 Creating AppImage..."
./appimagetool-$ARCH.AppImage AppDir

echo "✅ Done: ${APP}-${ARCH}.AppImage"
