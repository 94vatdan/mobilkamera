#!/bin/bash
# Første publisering av Mobilkamera til GitHub. Kjøres én gang fra mobilkamera-mappen:
#   bash tools/publiser-forste-gang.sh
#
# Gjør dette:
#  1. Sjekker at de hemmelige nøklene finnes og IKKE blir lagt i git.
#  2. Legger koden i git og pusher til GitHub-repoet i release.conf.
#  3. Legger de tre hemmelighetene inn i repoet (for GitHub Actions).
#  4. Lager taggen v0.2.0. GitHub bygger da APK og Windows-filer og publiserer utgivelsen.
set -euo pipefail
cd "$(dirname "$0")/.."

REPO=$(grep '^GITHUB_REPO=' release.conf | cut -d= -f2)
VERSION=0.2.0
[ -n "$REPO" ] || { echo "Sett GITHUB_REPO i release.conf"; exit 1; }
command -v gh >/dev/null || { echo "Installer GitHub CLI først: brew install gh"; exit 1; }
gh auth status >/dev/null 2>&1 || { echo "Logg inn først: gh auth login"; exit 1; }

for f in android/mobilkamera-release.jks android/keystore.properties windows/release-keys/secret.hex; do
  [ -f "$f" ] || { echo "Mangler $f – avbryter."; exit 1; }
done

echo "== Git"
[ -d .git ] || git init -q -b main
git add -A
if git diff --cached --name-only | grep -qiE 'secret\.hex|\.jks$|keystore\.properties'; then
  echo "STOPP: en hemmelig nøkkel er på vei inn i git. Sjekk .gitignore."; exit 1
fi
git diff --cached --quiet || git commit -q -m "Mobilkamera $VERSION: Android-app, Windows virtuelt kamera, auto-oppdatering"
git remote get-url origin >/dev/null 2>&1 || git remote add origin "https://github.com/$REPO.git"
git push -u origin main

echo "== Hemmeligheter for GitHub Actions"
base64 -i android/mobilkamera-release.jks | gh secret set ANDROID_KEYSTORE_B64 --repo "$REPO"
gh secret set ANDROID_KEYSTORE_PASSWORD --repo "$REPO" --body "$(grep '^storePassword=' android/keystore.properties | cut -d= -f2)"
gh secret set UPDATE_SIGNING_KEY --repo "$REPO" < windows/release-keys/secret.hex

echo "== Utgivelse v$VERSION"
git tag -f "v$VERSION"
git push -f origin "v$VERSION"

echo
echo "Ferdig! GitHub bygger nå utgivelsen (ca. 10 min). Følg med her:"
echo "  https://github.com/$REPO/actions"
echo "Når den er ferdig, ligger filene her:"
echo "  https://github.com/$REPO/releases/latest"
