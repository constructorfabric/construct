#!/usr/bin/env bash
# Test of scripts/macos-check-passkey-signing.sh on a Mac, with no certificate: small apps are signed ad hoc with
# the entitlements under test (codesign keeps any entitlements in an ad hoc signature, and only reads them here),
# and their provisioning profiles are property lists signed with a throw-away certificate. An ad hoc signature
# has no certificate, so a stand-in for codesign hands out a throw-away one when the check asks which certificate
# signed the app. It shows that the check passes an app that has what native passkeys need and fails, naming the
# cause, each one that lacks a piece.
# It does not show that macOS accepts such an app: that needs a Developer ID certificate and a profile of Apple.
#
# usage: scripts/test-macos-check-passkey-signing.sh
set -euo pipefail

if [ "$(uname)" != Darwin ]; then
  echo 'skipped: the check reads signatures with codesign, which only a Mac has'
  exit 0
fi

script=$(cd "$(dirname "$0")" && pwd)/macos-check-passkey-signing.sh
base=$(mktemp -d "${TMPDIR:-/tmp}/check-passkey-signing-test.XXXXXX")
trap 'rm -rf "$base"' EXIT

fail() {
  echo "FAIL: $*" >&2
  exit 1
}
ok() { echo "ok: $*"; }

team=ABCDE12345
other_team=ZZZZZ99999
bundle_id=cf.construct.browser
group=$team.$bundle_id.webauthn
browser_key=com.apple.developer.web-browser.public-key-credential

# A throw-away certificate: a provisioning profile is a CMS message, and `security cms` reads one without trusting it.
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$base/key.pem" -out "$base/cert.pem" -subj /CN=profile-test -days 2 2>/dev/null

# The certificate that "signed" the apps, and another one; the profiles list the first unless a test says otherwise.
openssl x509 -in "$base/cert.pem" -outform DER -out "$base/signer.der"
openssl req -x509 -newkey rsa:2048 -nodes -keyout "$base/key2.pem" -out "$base/cert2.pem" -subj /CN=renewed -days 2 2>/dev/null
openssl x509 -in "$base/cert2.pem" -outform DER -out "$base/renewed.der"
signer_data() { printf '<data>%s</data>' "$(base64 <"$1" | tr -d '\n')"; }
mkdir "$base/bin"
cat >"$base/bin/codesign" <<'SHIM'
#!/bin/bash
# The real codesign, except that the certificate of the signature is the file FAKE_SIGNER_DER names, if any, and
# the team that it reports is FAKE_TEAM_ID.
for argument in "$@"; do
  case "$argument" in
    --extract-certificates*)
      if [ -n "${FAKE_SIGNER_DER:-}" ]; then cp "$FAKE_SIGNER_DER" signer0; exit 0; fi
      ;;
    --verbose*)
      # An ad hoc signature has no team: the one that FAKE_TEAM_ID names is the team of the signature.
      if [ -n "${FAKE_TEAM_ID:-}" ]; then
        /usr/bin/codesign "$@" 2>&1 | sed "s/^TeamIdentifier=.*/TeamIdentifier=$FAKE_TEAM_ID/" >&2
        exit 0
      fi
      ;;
  esac
done
exec /usr/bin/codesign "$@"
SHIM
chmod +x "$base/bin/codesign"

# profile <file> <team> <expiry as a date> <the entitlements as `<key>..` lines> [<extra top-level key lines>]
# The certificates it lists are $PROFILE_CERTIFICATES, by default the one that signed the apps; whether it
# provisions all devices, as a Developer ID profile does, is $PROFILE_ALL_DEVICES (a `<true/>` or `<false/>`).
profile() {
  cat >"$base/profile.plist" <<EOF
<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0"><dict>
<key>Name</key><string>test</string>
<key>TeamIdentifier</key><array><string>$2</string></array>
<key>ExpirationDate</key><date>$3</date>
<key>ProvisionsAllDevices</key>${PROFILE_ALL_DEVICES-<true/>}
<key>DeveloperCertificates</key><array>${PROFILE_CERTIFICATES-$(signer_data "$base/signer.der")}</array>
${5:-}
<key>Entitlements</key><dict>$4</dict>
</dict></plist>
EOF
  openssl smime -sign -nodetach -binary -outform DER -signer "$base/cert.pem" -inkey "$base/key.pem" \
    -in "$base/profile.plist" -out "$1"
}

entitlements_xml() { # <application identifier> <team> <group> [<extra lines>]
  echo "<key>com.apple.application-identifier</key><string>$1</string>
<key>com.apple.developer.team-identifier</key><string>$2</string>
<key>keychain-access-groups</key><array><string>$3</string></array>${4:-}"
}

# A program that is built for both architectures, as the native module is.
printf 'int main(void) { return 0; }\n' >"$base/stub.c"
cc -x c "$base/stub.c" -arch arm64 -arch x86_64 -o "$base/universal-stub" 2>/dev/null || fail 'cc cannot build the stand-in for the native module'
cc -x c "$base/stub.c" -arch arm64 -o "$base/arm64-stub" 2>/dev/null || fail 'cc cannot build the stand-in for the native module'

sign() { # sign <path> <entitlements lines or empty>
  if [ -n "$2" ]; then
    printf '<?xml version="1.0" encoding="UTF-8"?>\n<plist version="1.0"><dict>%s</dict></plist>\n' "$2" >"$base/e.plist"
    codesign --force --sign - --entitlements "$base/e.plist" "$1" 2>/dev/null
  else
    codesign --force --sign - "$1" 2>/dev/null
  fi
}

future=2099-01-01T00:00:00Z
past=2020-01-01T00:00:00Z
jit='<key>com.apple.security.cs.allow-jit</key><true/>'
good_entitlements=$(entitlements_xml "$team.$bundle_id" "$team" "$group" "$jit")
good_profile_entitlements=$(entitlements_xml "$team.$bundle_id" "$team" "$team.*")

# app <profile file or none> <entitlements of the main program> [<entitlements of a helper>]: the path of an app.
app() {
  # Made in a subshell by the caller, so each app has a directory of its own from mktemp, not from a counter.
  local dir
  dir="$(mktemp -d "$base/app.XXXXXX")/Construct.app"
  mkdir -p "$dir/Contents/MacOS" "$dir/Contents/Frameworks/Helper.app/Contents/MacOS" "$dir/Contents/Resources"
  cp /bin/echo "$dir/Contents/MacOS/construct-browser"
  cp /bin/echo "$dir/Contents/Resources/construct-agent"
  # The native module of the system's passkeys: $MODULE is the program to use as it, or `none`.
  case "${MODULE:-universal}" in
    none) ;;
    plain) printf 'not a program' >"$dir/Contents/Resources/passkeys.node" ;;
    *) cp "$base/${MODULE:-universal}-stub" "$dir/Contents/Resources/passkeys.node"; sign "$dir/Contents/Resources/passkeys.node" "${MODULE_ENTITLEMENTS:-}" ;;
  esac
  cp /bin/echo "$dir/Contents/Frameworks/Helper.app/Contents/MacOS/Helper"
  for name in Contents/Info.plist Contents/Frameworks/Helper.app/Contents/Info.plist; do
    local exe=construct-browser id=$bundle_id
    case "$name" in *Helper*) exe=Helper id=$bundle_id.helper ;; esac
    printf '<?xml version="1.0" encoding="UTF-8"?>\n<plist version="1.0"><dict><key>CFBundleExecutable</key><string>%s</string><key>CFBundleIdentifier</key><string>%s</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>\n' \
      "$exe" "$id" >"$dir/$name"
  done
  sign "$dir/Contents/Resources/construct-agent" ''
  sign "$dir/Contents/Frameworks/Helper.app" "${3:-}"
  # The memory helper, which has the app's bundle name, when $MEMORY_ENTITLEMENTS gives it a signature to check.
  if [ -n "${MEMORY_ENTITLEMENTS:-}" ]; then
    local memory="$dir/Contents/Resources/Construct.app"
    mkdir -p "$memory/Contents/MacOS"
    cp /bin/echo "$memory/Contents/MacOS/Construct"
    printf '<?xml version="1.0" encoding="UTF-8"?>\n<plist version="1.0"><dict><key>CFBundleExecutable</key><string>Construct</string><key>CFBundleIdentifier</key><string>cf.construct.memory</string><key>CFBundlePackageType</key><string>APPL</string></dict></plist>\n' >"$memory/Contents/Info.plist"
    sign "$memory" "$MEMORY_ENTITLEMENTS"
  fi
  if [ "$1" != none ]; then cp "$1" "$dir/Contents/embedded.provisionprofile"; fi
  sign "$dir" "$2"
  echo "$dir"
}

# check <what> <passes|fails> <app> <message that a failure names> [<VARIABLE=value>...]
check() {
  local what=$1 wanted=$2 dir=$3 message=$4 output status=0
  shift 4
  output=$(env PATH="$base/bin:$PATH" FAKE_SIGNER_DER="$base/signer.der" FAKE_TEAM_ID=$team APPLE_TEAM_ID=$team \
    MAC_BROWSER_PASSKEY_ENTITLEMENT= MAC_KEYCHAIN_ACCESS_GROUP= "$@" "$script" "$dir" 2>&1) || status=$?
  if [ "$wanted" = passes ]; then
    [ "$status" -eq 0 ] || fail "$what: wanted it to pass, got $status: $output"
  else
    [ "$status" -ne 0 ] || fail "$what: wanted it to fail, and it passed: $output"
    grep -Fq -- "$message" <<<"$output" || fail "$what: the failure does not say '$message': $output"
  fi
  ok "$what"
}

profile "$base/good.provisionprofile" "$team" "$future" "$good_profile_entitlements"
profile "$base/browser.provisionprofile" "$team" "$future" "$good_profile_entitlements<key>$browser_key</key><true/>"

# --- an app that has what native passkeys need
check 'the main program has the entitlements and the profile allows them' passes \
  "$(app "$base/good.provisionprofile" "$good_entitlements")" ''
check 'the browser entitlement is in the signature and the profile, and the switch is on' passes \
  "$(app "$base/browser.provisionprofile" "$good_entitlements<key>$browser_key</key><true/>")" '' \
  MAC_BROWSER_PASSKEY_ENTITLEMENT=1
check 'a keychain group of its own is the one the signature and the profile name' passes \
  "$(app "$base/good.provisionprofile" "$(entitlements_xml "$team.$bundle_id" "$team" "$team.cf.construct.keys" "$jit")")" '' \
  MAC_KEYCHAIN_ACCESS_GROUP=$team.cf.construct.keys

# --- a profile that is missing, or not the one the app needs
check 'no profile in the app' fails "$(app none "$good_entitlements")" 'no provisioning profile'
printf 'not a profile' >"$base/broken.provisionprofile"
check 'a profile that cannot be read' fails "$(app "$base/broken.provisionprofile" "$good_entitlements")" 'cannot be read'
profile "$base/other-team.provisionprofile" "$other_team" "$future" "$(entitlements_xml "$other_team.$bundle_id" "$other_team" "$other_team.*")"
check 'a profile of another team' fails "$(app "$base/other-team.provisionprofile" "$good_entitlements")" 'belongs to another team'
profile "$base/expired.provisionprofile" "$team" "$past" "$good_profile_entitlements"
check 'a profile that has expired' fails "$(app "$base/expired.provisionprofile" "$good_entitlements")" 'expired on'
profile "$base/development.provisionprofile" "$team" "$future" "$good_profile_entitlements" \
  '<key>ProvisionedDevices</key><array><string>00000000-0000000000000000</string></array>'
check 'a development profile' fails "$(app "$base/development.provisionprofile" "$good_entitlements")" 'development profile'
PROFILE_ALL_DEVICES='<false/>' profile "$base/not-developer-id.provisionprofile" "$team" "$future" "$good_profile_entitlements"
check 'a profile that is not a Developer ID profile' fails \
  "$(app "$base/not-developer-id.provisionprofile" "$good_entitlements")" 'not a Developer ID profile'
profile "$base/other-app.provisionprofile" "$team" "$future" "$(entitlements_xml "$team.cf.other.app" "$team" "$team.*")"
check 'a profile for another App ID' fails "$(app "$base/other-app.provisionprofile" "$good_entitlements")" 'does not allow the app'
profile "$base/no-group.provisionprofile" "$team" "$future" "$(entitlements_xml "$team.$bundle_id" "$team" "$team.other")"
check 'a profile that does not allow the keychain group' fails \
  "$(app "$base/no-group.provisionprofile" "$good_entitlements")" 'does not allow the app'

# --- the certificate of the signature has to be one that the profile lists
PROFILE_CERTIFICATES=$(signer_data "$base/renewed.der") profile "$base/renewed.provisionprofile" "$team" "$future" "$good_profile_entitlements"
check 'a profile made for another certificate than the one that signed' fails \
  "$(app "$base/renewed.provisionprofile" "$good_entitlements")" 'does not list the certificate'
PROFILE_CERTIFICATES='' profile "$base/no-certs.provisionprofile" "$team" "$future" "$good_profile_entitlements"
check 'a profile that lists no certificate' fails \
  "$(app "$base/no-certs.provisionprofile" "$good_entitlements")" 'does not list the certificate'
PROFILE_CERTIFICATES="$(signer_data "$base/renewed.der")$(signer_data "$base/signer.der")" \
  profile "$base/two-certs.provisionprofile" "$team" "$future" "$good_profile_entitlements"
check 'a profile that lists the certificate among others' passes "$(app "$base/two-certs.provisionprofile" "$good_entitlements")" ''
check 'a signature with no certificate (ad hoc)' fails "$(app "$base/good.provisionprofile" "$good_entitlements")" \
  'has no certificate' FAKE_SIGNER_DER=

# --- a signature that lacks what the profile backs
check 'an ad hoc signature with no entitlements' fails "$(app "$base/good.provisionprofile" '')" 'lacks the entitlements of the team'
check 'a signature with the keychain group only' fails \
  "$(app "$base/good.provisionprofile" "<key>keychain-access-groups</key><array><string>$group</string></array>$jit")" \
  'lacks the entitlements of the team'
check 'a signature with another keychain group than the one asked for' fails \
  "$(app "$base/good.provisionprofile" "$(entitlements_xml "$team.$bundle_id" "$team" "$team.cf.construct.keys" "$jit")")" \
  'lacks the entitlements of the team'
check 'a main program that lost the entitlement of the JIT' fails \
  "$(app "$base/good.provisionprofile" "$(entitlements_xml "$team.$bundle_id" "$team" "$group")")" 'allow-jit'

# --- the browser entitlement follows the switch, in the profile and in the signature
check 'the switch is on and the signature has none' fails \
  "$(app "$base/browser.provisionprofile" "$good_entitlements")" "lacks $browser_key" MAC_BROWSER_PASSKEY_ENTITLEMENT=1
check 'the switch is on and the profile does not allow it' fails \
  "$(app "$base/good.provisionprofile" "$good_entitlements<key>$browser_key</key><true/>")" \
  "does not allow $browser_key" MAC_BROWSER_PASSKEY_ENTITLEMENT=1
check 'the switch is off and the signature has the entitlement' fails \
  "$(app "$base/browser.provisionprofile" "$good_entitlements<key>$browser_key</key><true/>")" \
  "carries $browser_key" MAC_BROWSER_PASSKEY_ENTITLEMENT=0

# --- the other programs of the app
check 'a helper that carries the keychain group' fails \
  "$(app "$base/good.provisionprofile" "$good_entitlements" "$good_entitlements")" 'only the main program does'
check 'the memory helper carries the keychain group' fails \
  "$(MEMORY_ENTITLEMENTS="$good_entitlements" app "$base/good.provisionprofile" "$good_entitlements")" \
  'Construct.app carries the entitlements of the team'

# --- the native module of the system's passkeys, which the browser entitlement is for
check 'the module is in the app, universal and signed by the team' passes \
  "$(app "$base/browser.provisionprofile" "$good_entitlements<key>$browser_key</key><true/>")" '' \
  MAC_BROWSER_PASSKEY_ENTITLEMENT=1
check 'the switch is on and the app has no module' fails \
  "$(MODULE=none app "$base/browser.provisionprofile" "$good_entitlements<key>$browser_key</key><true/>")" \
  'has no Contents/Resources/passkeys.node' MAC_BROWSER_PASSKEY_ENTITLEMENT=1
check 'the switch is on and the module is not a program' fails \
  "$(MODULE=plain app "$base/browser.provisionprofile" "$good_entitlements<key>$browser_key</key><true/>")" \
  'not a program that macOS can load' MAC_BROWSER_PASSKEY_ENTITLEMENT=1
check 'the switch is on and the module is for one architecture only' fails \
  "$(MODULE=arm64 app "$base/browser.provisionprofile" "$good_entitlements<key>$browser_key</key><true/>")" \
  'has to be for arm64 and x86_64' MAC_BROWSER_PASSKEY_ENTITLEMENT=1
check 'the switch is on and another team signed the module' fails \
  "$(app "$base/browser.provisionprofile" "$good_entitlements<key>$browser_key</key><true/>")" \
  'loads only one signed by' MAC_BROWSER_PASSKEY_ENTITLEMENT=1 FAKE_TEAM_ID=$other_team
check 'the switch is off and the app has no module' passes "$(MODULE=none app "$base/good.provisionprofile" "$good_entitlements")" ''
check 'the module carries the entitlements of the team' fails \
  "$(MODULE_ENTITLEMENTS="$good_entitlements" app "$base/good.provisionprofile" "$good_entitlements")" 'only the main program does'

# --- what the check is given
check 'a team that is not a team identifier' fails "$(app "$base/good.provisionprofile" "$good_entitlements")" \
  'not a ten-character team identifier' APPLE_TEAM_ID=team
check 'a switch that is neither on nor off' fails "$(app "$base/good.provisionprofile" "$good_entitlements")" \
  'has to be 1 or 0' MAC_BROWSER_PASSKEY_ENTITLEMENT=yes
echo "All checks passed."
