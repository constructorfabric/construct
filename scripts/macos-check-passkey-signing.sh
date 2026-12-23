#!/bin/bash
# Checks that a signed Construct app can use native passkeys: its main program carries the entitlements
# of the team and the provisioning profile inside the app allows them, nothing else in the app carries them, and with
# the browser entitlement the native module of the system's passkeys is in the app and signed by the team.
# It fails the signed release job when the build was made without the profile or without the entitlements,
# before the disk image is signed and uploaded, because such an app is notarized and shipped without Touch ID
# passkeys, or macOS refuses to start it, and nobody finds out until a person tries.
# docs/passkeys-on-macos.md says what each piece is.
#
# usage: scripts/macos-check-passkey-signing.sh "app/out/Construct-darwin-arm64/Construct.app"
#
# Reads, by name:
#   APPLE_TEAM_ID                   the team identifier of the signature (required)
#   MAC_KEYCHAIN_ACCESS_GROUP       the keychain group of the Touch ID passkeys; default <team>.cf.construct.browser.webauthn
#   MAC_BROWSER_PASSKEY_ENTITLEMENT 1 when the signature has to carry Apple's browser entitlement, 0 or empty when it must not
set -euo pipefail

bundle_id=cf.construct.browser
browser_key=com.apple.developer.web-browser.public-key-credential

fail() {
  echo "::error::$*" >&2
  exit 1
}
ok() { echo "ok: $*"; }

app=${1:-}
[ -n "$app" ] || fail "usage: $0 <path to the app>"
[ -d "$app" ] || fail "$app is not a directory"
team=${APPLE_TEAM_ID:-}
[[ "$team" =~ ^[A-Z0-9]{10}$ ]] || fail 'APPLE_TEAM_ID is not a ten-character team identifier'
group=${MAC_KEYCHAIN_ACCESS_GROUP:-$team.$bundle_id.webauthn}
case "${MAC_BROWSER_PASSKEY_ENTITLEMENT:-}" in
  1 | true | TRUE | True) browser=true ;;
  '' | 0 | false | FALSE | False) browser=false ;;
  *) fail "MAC_BROWSER_PASSKEY_ENTITLEMENT is '$MAC_BROWSER_PASSKEY_ENTITLEMENT', and it has to be 1 or 0" ;;
esac
for tool in codesign plutil security jq openssl shasum lipo; do
  command -v "$tool" >/dev/null || fail "$tool is not installed"
done

work=$(mktemp -d "${TMPDIR:-/tmp}/passkey-signing.XXXXXX")
trap 'rm -rf "$work"' EXIT

# The entitlements in the signature of a program, as JSON; {} when the signature has none.
entitlements_of() {
  local xml
  xml=$(codesign -d --xml --entitlements - "$1" 2>/dev/null) || fail "$1 is not signed"
  if [ -z "$xml" ]; then
    echo '{}'
  else
    plutil -convert json -o - - <<<"$xml"
  fi
}

# --- the provisioning profile inside the app
profile="$app/Contents/embedded.provisionprofile"
[ -s "$profile" ] || fail "The app has no provisioning profile (Contents/embedded.provisionprofile): set MAC_PROVISIONING_PROFILE for the build"
security cms -D -i "$profile" >"$work/profile.plist" 2>/dev/null || fail 'The provisioning profile of the app cannot be read'
profile_json() { plutil -extract "$1" json -o - "$work/profile.plist" 2>/dev/null; }

profile_teams=$(profile_json TeamIdentifier) || fail 'The provisioning profile names no team'
jq -e --arg team "$team" 'index($team) != null' <<<"$profile_teams" >/dev/null \
  || fail "The provisioning profile belongs to another team than $team: $profile_teams"
expires=$(plutil -extract ExpirationDate raw -o - "$work/profile.plist" 2>/dev/null) || fail 'The provisioning profile has no expiry date'
[[ "$expires" > "$(date -u +%Y-%m-%dT%H:%M:%SZ)" ]] || fail "The provisioning profile expired on $expires"
if profile_json ProvisionedDevices >/dev/null; then
  fail 'The provisioning profile is a development profile (it lists devices): a Developer ID profile is needed'
fi
[ "$(plutil -extract ProvisionsAllDevices raw -o - "$work/profile.plist" 2>/dev/null)" = true ] \
  || fail 'The provisioning profile is not a Developer ID profile (it does not provision all devices)'
profile_entitlements=$(profile_json Entitlements) || fail 'The provisioning profile allows no entitlements'
jq -e --arg id "$team.$bundle_id" --arg any "$team.*" --arg group "$group" '
    (.["com.apple.application-identifier"] | . == $id or . == $any)
    and ((.["keychain-access-groups"] // []) | any(. == $group or . == $any))
  ' <<<"$profile_entitlements" >/dev/null \
  || fail "The provisioning profile does not allow the app $team.$bundle_id with the keychain group $group: register the App ID $bundle_id and make the profile for it"
ok "the provisioning profile belongs to $team, has not expired and allows $team.$bundle_id and the group $group"
if [ "$browser" = true ]; then
  jq -e --arg key "$browser_key" '.[$key] == true' <<<"$profile_entitlements" >/dev/null \
    || fail "The provisioning profile does not allow $browser_key: Apple has to grant it to the team, and the profile has to be made again"
  ok "the provisioning profile allows the browser entitlement"
fi

# --- the certificate that signed the app is one that the profile lists: after the certificate is renewed or
# replaced, the old profile still names the old one, and macOS refuses to start an app signed with the new one.
(cd "$work" && codesign -d --extract-certificates=signer "$app" >/dev/null 2>&1) || true
[ -s "$work/signer0" ] || fail 'The signature of the app has no certificate: it is not signed with the Developer ID certificate'
signer=$(shasum -a 1 "$work/signer0" | cut -d' ' -f1)
listed=false
for ((i = 0; ; i++)); do
  entry=$(plutil -extract "DeveloperCertificates.$i" raw -o - "$work/profile.plist" 2>/dev/null) || break
  if [ "$(printf '%s' "$entry" | openssl base64 -d -A | shasum -a 1 | cut -d' ' -f1)" = "$signer" ]; then
    listed=true
    break
  fi
done
[ "$listed" = true ] \
  || fail "The provisioning profile does not list the certificate that signed the app (SHA-1 $signer): make the profile again with that certificate"
ok 'the provisioning profile lists the certificate that signed the app'

# --- the entitlements in the signature of the main program
main=$(entitlements_of "$app")
jq -e --arg id "$team.$bundle_id" --arg team "$team" --arg group "$group" '
    .["com.apple.application-identifier"] == $id
    and .["com.apple.developer.team-identifier"] == $team
    and .["keychain-access-groups"] == [$group]
  ' <<<"$main" >/dev/null \
  || fail "The signature of the app lacks the entitlements of the team: com.apple.application-identifier $team.$bundle_id, com.apple.developer.team-identifier $team, keychain-access-groups [$group]. It has: $(jq -c 'keys' <<<"$main")"
ok 'the main program carries the application identifier, the team and the keychain group'
# The entitlements of the main program replace the packager's, and V8 does not run under the hardened runtime without this one.
jq -e '.["com.apple.security.cs.allow-jit"] == true' <<<"$main" >/dev/null \
  || fail 'The main program lost com.apple.security.cs.allow-jit, and the app would not start under the hardened runtime'
if [ "$browser" = true ]; then
  jq -e --arg key "$browser_key" '.[$key] == true' <<<"$main" >/dev/null \
    || fail "The signature of the app lacks $browser_key, though MAC_BROWSER_PASSKEY_ENTITLEMENT is on"
  ok 'the main program carries the browser entitlement'
else
  jq -e --arg key "$browser_key" 'has($key) | not' <<<"$main" >/dev/null \
    || fail "The signature of the app carries $browser_key, though MAC_BROWSER_PASSKEY_ENTITLEMENT is off"
  ok 'the browser entitlement is off, and the signature has none'
fi

# --- the native module of the system's passkeys, which only a build with the browser entitlement is for: without
# it the entitlement is in the signature and nothing in the app uses it, and a module that another team signed
# is one that the hardened runtime refuses to load.
module="$app/Contents/Resources/passkeys.node"
if [ "$browser" = true ]; then
  [ -s "$module" ] || fail "The app has no Contents/Resources/passkeys.node, the native module of the system's passkeys: the build could not make it, or the package did not take it in"
  archs=$(lipo -archs "$module" 2>/dev/null) || fail 'passkeys.node is not a program that macOS can load'
  [[ " $archs " == *' arm64 '* && " $archs " == *' x86_64 '* ]] \
    || fail "passkeys.node is built for: $archs, and it has to be for arm64 and x86_64"
  module_team=$(codesign -d --verbose=2 "$module" 2>&1 | sed -n 's/^TeamIdentifier=//p') || true
  [ "$module_team" = "$team" ] \
    || fail "passkeys.node is signed by team '${module_team:-none}', and the hardened runtime loads only one signed by $team"
  ok "the native module of the system's passkeys is in the app, universal and signed by $team"
fi

# --- no other program carries them: a helper or the agent that did would hold the keychain group too
others=("$app/Contents/Resources/construct-agent" "$module" "$app/Contents/Resources/Construct.app")
while IFS= read -r helper; do
  others+=("$helper")
done < <(find "$app/Contents/Frameworks" -maxdepth 1 -name '*.app' 2>/dev/null)
for other in "${others[@]}"; do
  [ -e "$other" ] || continue
  held=$(entitlements_of "$other")
  jq -e '
      [.["com.apple.application-identifier"], .["com.apple.developer.team-identifier"], .["keychain-access-groups"]]
      | all(. == null)
    ' <<<"$held" >/dev/null \
    || fail "${other##*/} carries the entitlements of the team: only the main program does"
done
ok "no other program of the app carries them (${#others[@]} looked at)"
echo "The app is ready for native passkeys."
