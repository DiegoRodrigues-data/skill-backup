#!/usr/bin/env bash
# Gera o Skill Backup para macOS: um .app universal (Apple Silicon + Intel) e um .dmg.
#
# Uso:  ./packaging/macos/build.sh
#   ASSINATURA="Developer ID Application: Nome (TIME)" ./packaging/macos/build.sh
#       assina para distribuição (sem isso a assinatura é local, "ad-hoc").
#   NOTARY_KEY=/caminho/AuthKey_XXXX.p8 NOTARY_KEY_ID=XXXX NOTARY_ISSUER=<uuid>
#       com ASSINATURA, também notariza na Apple e grampeia o tíquete no app e no .dmg.
#       A chave e o issuer nunca entram no repositório: passe sempre pelo ambiente.
set -euo pipefail

RAIZ="$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)"
cd "$RAIZ"
export PATH="$HOME/.cargo/bin:$PATH"
export MACOSX_DEPLOYMENT_TARGET=11.0
# Tira do executável os caminhos da pasta do usuário que o compilador embutiria.
SEP=$'\x1f'
export CARGO_ENCODED_RUSTFLAGS="--remap-path-prefix=$HOME=/build${SEP}--remap-path-prefix=$RAIZ=/src"

NOME="Skill Backup"
VERSAO="$(grep -m1 '^version' gui/Cargo.toml | cut -d'"' -f2)"
DIST="$RAIZ/dist"
APP="$DIST/$NOME.app"
DMG="$DIST/SkillBackup-$VERSAO-macos.dmg"
ASSINATURA="${ASSINATURA:--}"
ALVOS=(aarch64-apple-darwin x86_64-apple-darwin)

echo "==> Compilando $NOME $VERSAO (${ALVOS[*]})"
for alvo in "${ALVOS[@]}"; do
  rustup target add "$alvo" >/dev/null 2>&1 || true
  cargo build --release --workspace --locked --target "$alvo"
done

echo "==> Montando $APP"
rm -rf "$APP"
mkdir -p "$APP/Contents/MacOS" "$APP/Contents/Resources"
for bin in skill-backup-gui skill-backup; do
  lipo -create -output "$APP/Contents/MacOS/$bin" \
    "target/${ALVOS[0]}/release/$bin" "target/${ALVOS[1]}/release/$bin"
done
sed "s/@VERSAO@/$VERSAO/g" packaging/macos/Info.plist > "$APP/Contents/Info.plist"

# Ícone: refeito a partir do desenho se o .icns ainda não existir.
ICNS="packaging/macos/AppIcon.icns"
if [ ! -f "$ICNS" ]; then
  echo "==> Desenhando o ícone"
  TMP="$(mktemp -d)"
  swift packaging/macos/icone.swift "$TMP/icone.png"
  mkdir "$TMP/AppIcon.iconset"
  for lado in 16 32 128 256 512; do
    sips -z "$lado" "$lado" "$TMP/icone.png" --out "$TMP/AppIcon.iconset/icon_${lado}x${lado}.png" >/dev/null
    sips -z "$((lado * 2))" "$((lado * 2))" "$TMP/icone.png" --out "$TMP/AppIcon.iconset/icon_${lado}x${lado}@2x.png" >/dev/null
  done
  iconutil -c icns "$TMP/AppIcon.iconset" -o "$ICNS"
  rm -rf "$TMP"
fi
cp "$ICNS" "$APP/Contents/Resources/AppIcon.icns"

echo "==> Assinando ($([ "$ASSINATURA" = "-" ] && echo "local, ad-hoc" || echo "$ASSINATURA"))"
OPCOES=(--force --sign "$ASSINATURA")
[ "$ASSINATURA" = "-" ] || OPCOES+=(--options runtime --timestamp)
codesign "${OPCOES[@]}" "$APP/Contents/MacOS/skill-backup"
codesign "${OPCOES[@]}" "$APP"
codesign --verify --strict "$APP"

notarizar() {
  xcrun notarytool submit "$1" --key "$NOTARY_KEY" --key-id "$NOTARY_KEY_ID" \
    --issuer "$NOTARY_ISSUER" --wait | grep -E '^ *(id|status):' | tail -2
}
NOTARIZAR=0
if [ "$ASSINATURA" != "-" ] && [ -n "${NOTARY_KEY:-}" ] && [ -n "${NOTARY_KEY_ID:-}" ] && [ -n "${NOTARY_ISSUER:-}" ]; then
  NOTARIZAR=1
  echo "==> Notarizando o app na Apple (pode levar alguns minutos)"
  ZIP="$(mktemp -d)/app.zip"
  ditto -c -k --keepParent "$APP" "$ZIP"
  notarizar "$ZIP"
  rm -rf "$(dirname "$ZIP")"
  xcrun stapler staple "$APP" >/dev/null
fi

echo "==> Gerando $DMG"
PASTA="$(mktemp -d)"
cp -R "$APP" "$PASTA/"
ln -s /Applications "$PASTA/Applications"
rm -f "$DMG"
hdiutil create -volname "$NOME" -srcfolder "$PASTA" -ov -format UDZO "$DMG" >/dev/null
rm -rf "$PASTA"
[ "$ASSINATURA" = "-" ] || codesign --force --sign "$ASSINATURA" --timestamp "$DMG"
if [ "$NOTARIZAR" = 1 ]; then
  echo "==> Notarizando o .dmg"
  notarizar "$DMG"
  xcrun stapler staple "$DMG" >/dev/null
  spctl --assess --type execute --verbose=2 "$APP" 2>&1 | sed 's/^/    /'
fi

echo
echo "Pronto:"
echo "    $APP"
echo "    $DMG"
lipo -archs "$APP/Contents/MacOS/skill-backup-gui" | sed 's/^/    arquiteturas: /'
