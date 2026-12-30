#!/usr/bin/env bash
# Offline tests for Android change routing and Solana dApp Store updates. Every
# repository, runner volume, tool and publisher here is a temporary fixture:
# no network, credentials, builds or store actions, and no other checkout.
set -euo pipefail

ROOT=$(cd "$(dirname "${BASH_SOURCE[0]}")/../.." && pwd)
CLASSIFY="$ROOT/scripts/store/android/classify-changes.sh"
for tool in git jq awk sha256sum cargo; do
	command -v "$tool" >/dev/null 2>&1 || {
		printf 'FAIL: required test tool is missing: %s\n' "$tool" >&2
		exit 1
	}
done

WORK=$(mktemp -d)
WORK=$(cd "$WORK" && pwd -P)
trap 'chmod -R u+w "$WORK"; rm -rf "$WORK"' EXIT
export GIT_CONFIG_GLOBAL=/dev/null GIT_CONFIG_NOSYSTEM=1
export GIT_AUTHOR_NAME=fixture GIT_AUTHOR_EMAIL=fixture@example.invalid
export GIT_COMMITTER_NAME=fixture GIT_COMMITTER_EMAIL=fixture@example.invalid
package=com.whelmo.android

fail() {
	printf 'FAIL: %s\n' "$*" >&2
	exit 1
}
pass() { printf 'ok - %s\n' "$*"; }
contains() { [[ $1 == *"$2"* ]] || fail "$3 (missing '$2' in: $1)"; }
lacks() { [[ $1 != *"$2"* ]] || fail "$3 (found '$2')"; }
run() {
	set +e
	OUTPUT=$("$@" 2>&1)
	STATUS=$?
	set -e
}
sha() { sha256sum "$1" | cut -c1-64; }

# --- A local crate registry, so Cargo resolves the fixture offline ------------
registry="$WORK/registry"
export CARGO_HOME="$WORK/cargo-home" CARGO_NET_OFFLINE=true
# The fixture has no rust-toolchain.toml: use the checkout's, as CI does.
if command -v rustup >/dev/null 2>&1; then
	toolchain=$(cd "$ROOT" && rustup show active-toolchain 2>/dev/null | awk 'NR == 1 { print $1 }' || true)
	[[ -z $toolchain ]] || export RUSTUP_TOOLCHAIN=$toolchain
fi
mkdir -p "$CARGO_HOME" "$registry"
printf '[source.crates-io]\nreplace-with = "fixture"\n\n[source.fixture]\ndirectory = "%s"\n' "$registry" \
	>"$CARGO_HOME/config.toml"
publish() { # name version [manifest tables]
	mkdir -p "$registry/$1-$2/src"
	printf '[package]\nname = "%s"\nversion = "%s"\nedition = "2021"\n%b' "$1" "$2" "${3:-}" >"$registry/$1-$2/Cargo.toml"
	: >"$registry/$1-$2/src/lib.rs"
	printf '{"files":{},"package":"%s"}' "$(printf '%s' "$1-$2" | sha256sum | cut -c1-64)" \
		>"$registry/$1-$2/.cargo-checksum.json"
}
android='[target.'"'"'cfg(target_os = "android")'"'"'.dependencies]'
linux='[target.'"'"'cfg(target_os = "linux")'"'"'.dependencies]'
macos='[target.'"'"'cfg(target_os = "macos")'"'"'.dependencies]'
releases() { # version: every registry crate the fixture locks
	publish clap "$1" '[features]\nderive = []\n'
	publish leptoskit "$1"
	publish ndk "$1" '[build-dependencies]\ncc = "1"\n'
	# A build script runs on the build machine, so its Linux edge counts.
	publish cc "$1" "$linux"'\nshlex = "1"\n'
	publish shlex "$1"
	# Like leptoskit_bridge_ffi: AppKit only on macOS, JNI only on Android.
	publish bridge "$1" "$macos"'\nappkit = "1"\n'"$android"'\njni = "1"\n'
	publish appkit "$1"
	publish jni "$1"
	# A proc macro runs on the build machine too.
	publish derive "$1" '[lib]\nproc-macro = true\n'"$linux"'\nsyn = "1"\n'
	publish syn "$1"
}
releases 1.0.0

# --- A small workspace shaped like the app's -------------------------------
repo="$WORK/repo"
git init -q -b main "$repo"
write() {
	mkdir -p "$(dirname "$repo/$1")"
	cat >"$repo/$1"
}
crate() { # directory name [dependency tables]
	{
		printf '[package]\nname = "%s"\nversion.workspace = true\nedition.workspace = true\n' "$2"
		printf '%b' "${3:-}"
	} | write "$1/Cargo.toml"
	echo '// fixture' | write "$1/src/lib.rs"
}
write Cargo.toml <<'EOF'
[workspace]
resolver = "3"
members = [
	"crates/*",
	"platforms/android",
]

[workspace.package]
version = "1.0.0"
edition = "2024"

[workspace.dependencies]
quant_model = { path = "crates/quant_model" }
quant_phone = { path = "crates/quant_phone" }
bridge = "1"
clap = { version = "1", features = ["derive"] } # desktop only
derive = "1"
leptoskit = "1"
ndk = "1"

[profile.release]
lto = true
EOF
crate platforms/android quant_android "$android"'\nbridge = { workspace = true }\nquant_phone = { workspace = true }\n'
crate crates/quant_phone quant_phone \
	'[dependencies]\nquant_model = { workspace = true }\nndk = { workspace = true }\n[dev-dependencies]\nquant_cli = { path = "../quant_cli" }\n'
echo 'pub static NOTIFY: &[u8] = include_bytes!("../../../assets/brand/notify.png");' | write crates/quant_phone/src/lib.rs
crate crates/quant_model quant_model '[dependencies]\nderive = { workspace = true }\n'
crate crates/quant_app quant_app \
	'[dependencies]\nquant_model = { workspace = true }\n[target.'"'"'cfg(target_arch = "wasm32")'"'"'.dependencies]\nleptoskit = { workspace = true }\n'
printf '#[path = "../../../assets/brand/geometry.rs"]\nmod geometry;\n' | write crates/quant_app/src/lib.rs
crate crates/quant_cli quant_cli '[dependencies]\nbridge = { workspace = true }\nclap = { workspace = true }\n'
# The desktop tray icon, loaded the way quant_service loads it.
echo 'fn main() { println!("cargo::rerun-if-changed=../../assets/brand/tray.png"); }' | write crates/quant_cli/build.rs
write leptoskit.toml <<EOF
schema_version = 0

[app]
name = "quant"
version = "1.0.0"
icon = "assets/brand/icon.svg"

[app.icons]
image = "assets/brand/square.svg"

# macOS draws no mask.
[app.icons.macos]
image = "assets/brand/mac.svg"

[frontends.app]
package = "quant_app"

[frontends.app.inputs]
assets = "assets/app"

[frontends.owner]
package = "quant_app"

[frontends.owner.inputs]
assets = "assets/brand"

[targets.android]
platform = "android"
frontend = "app"

[targets.android.native]
package_id = "$package"
plugins = [
	"quant-phone",
]

[targets.desktop]
platform = "macos"

[codepush]
enabled = false
EOF
write .github/workflows/android-store.yml <<'EOF'
jobs:
  validate:
    steps:
      - run: echo validate
  build-solana:
    name: build and verify signed Solana APK
    needs: validate
    runs-on: ubuntu-24.04
    timeout-minutes: 120
    outputs:
      review: ${{ steps.route.outputs.review }}
    steps:
      - name: Checkout validated commit
        uses: actions/checkout@0000000000000000000000000000000000000000 # v4
        with:
          ref: ${{ github.sha }}
          fetch-depth: 0
          persist-credentials: false
      - name: Recheck release after approval
        id: history
        env:
          GH_TOKEN: ${{ github.token }}
        run: |
          set -euo pipefail
          bash scripts/store/android/review.sh solana history
      - name: Install pinned Rust toolchain and Android targets
        run: rustup target add aarch64-linux-android
      - uses: actions/setup-java@0000000000000000000000000000000000000000 # v4
        with:
          java-version: "17"
      - name: Install Android SDK components
        run: sdkmanager "build-tools;36.0.0" "ndk;27.1.12297006"
      - name: Install pinned LeptosKit CLI
        run: bash scripts/install-leptoskit-cli.sh "$RUNNER_TEMP/cli"
      - name: Verify the private runner uses one CLI
        if: env.STORE_REVIEW == 'true'
        run: cmp -s "$(command -v lk)" "$(command -v leptoskit)"
      - name: Install pinned bundletool verifier
        run: |
          jar="$RUNNER_TEMP/bundletool-1.18.3.jar"
          curl --fail --output "$jar" https://example.invalid/bundletool-1.18.3.jar
          echo "BUNDLETOOL_JAR=$jar" >>"$GITHUB_ENV"
      - name: Install pinned Monosecret and 1Password CLI
        run: bash scripts/store/android/install-monosecret.sh "$RUNNER_TEMP/monosecret-bin"
      - name: Build and verify signed Solana APK
        run: bash scripts/store/android/build-and-verify.sh solana "$stage"
      - name: Package
        run: echo package
EOF
# shellcheck disable=SC2016
echo 'java -cp "$BUNDLETOOL_JAR" VerifyAndroidBundle.java' | write scripts/store/android/verify-artifacts.sh
echo '{"build": 5}' | write build.json
printf 'applicationId = "%s"\nres.srcDir("../../../assets/brand/android")\n' "$package" | write platforms/android/app/build.gradle.kts
echo '<svg/>' | write assets/brand/icon.svg
echo '// The mark in mark.svg.' | write assets/brand/geometry.rs
echo 'fetch assets/brand/odd.png' | write third_party/fetch.txt
echo 'fixture' | write docs/a.md
(cd "$repo" && cargo generate-lockfile --quiet)
releases 1.0.1
git -C "$repo" add -A
git -C "$repo" commit -qm shipped
git -C "$repo" tag v1.0.0
shipped=$(git -C "$repo" rev-parse HEAD)

edit() { # file sed-expression
	sed "$2" "$repo/$1" >"$WORK/edited"
	cp "$WORK/edited" "$repo/$1"
}
add() { write "$1" <<<"${2:-changed}"; }
# A real lockfile update to the registry crate's next release.
lockbump() { cargo update --quiet -p "$1" --precise 1.0.1; }
insert() { # file line-regex text: text on its own line before the first matching line
	awk -v re="$2" -v text="$3" '!done && $0 ~ re { print text; done = 1 } { print }' "$repo/$1" >"$WORK/edited"
	cp "$WORK/edited" "$repo/$1"
}
release() { # version build
	edit Cargo.toml "s/^version = \"1.0.0\"/version = \"$1\"/"
	edit leptoskit.toml "s/^version = \"1.0.0\"/version = \"$1\"/"
	awk -v v="$1" '/^name = "quant_/ { quant = 1 } quant && /^version = / { $0 = "version = \"" v "\""; quant = 0 } { print }' \
		"$repo/Cargo.lock" >"$WORK/edited"
	cp "$WORK/edited" "$repo/Cargo.lock"
	echo "{\"build\": $2}" >"$repo/build.json"
}
candidate() { # mutation...: one commit on top of the shipped release
	git -C "$repo" checkout -qf "$shipped"
	git -C "$repo" clean -qfdx
	(cd "$repo" && "$@")
	git -C "$repo" add -A
	git -C "$repo" commit -qm candidate --allow-empty
}
classify() { # mode [base]
	run bash -c 'cd "$1" && bash "$2" "$3" "$4" HEAD' _ "$repo" "$CLASSIFY" "$1" "${2:-$shipped}"
}
expect() { # route mutation...
	local route=$1
	shift
	candidate "$@"
	classify route
	[[ $STATUS == 0 && ${OUTPUT##*$'\n'} == "$route" ]] || fail "expected $route for '$*' (status $STATUS: $OUTPUT)"
}

# --- Classification ---------------------------------------------------------
expect unrelated add docs/a.md
expect unrelated release 1.0.1 6
expect unrelated add crates/quant_cli/src/lib.rs
# quant_cli is only a dev-dependency of the phone service.
expect unrelated lockbump clap
expect unrelated edit Cargo.toml 's/^clap = .*/clap = "5"/'
expect unrelated add crates/quant_phone/tests/spool.rs
expect unrelated edit leptoskit.toml 's/^platform = "macos"/platform = "linux"/'
expect unrelated edit .github/workflows/android-store.yml 's/echo validate/echo checked/'
expect unrelated edit .github/workflows/android-store.yml 's/echo package/echo packaged/'
expect guest add crates/quant_app/src/lib.rs
expect guest lockbump leptoskit
expect guest add assets/app/style.css
expect guest add assets/brand/geometry.rs
expect guest edit leptoskit.toml 's/^package = "quant_app"/package = "quant_app_v2"/'
expect native add platforms/android/app/src/main/AndroidManifest.xml
expect native git rm -q platforms/android/app/build.gradle.kts
expect native add crates/quant_phone/src/lib.rs
expect native add crates/quant_model/src/lib.rs
expect native lockbump ndk
expect native edit Cargo.toml 's/^ndk = "1"/ndk = "2"/'
expect native edit Cargo.toml 's/^lto = true/lto = false/'
expect native edit Cargo.toml 's/^edition = "2024"/edition = "2027"/'
expect native add assets/brand/icon.svg
expect native edit leptoskit.toml 's/^package_id = .*/package_id = "com.example.other"/'
expect native edit leptoskit.toml 's/^icon = .*/icon = "assets\/brand\/other.svg"/'
expect native edit leptoskit.toml 's/^enabled = false/enabled = true/'
expect native edit leptoskit.toml 's/^\t"quant-phone",/\t"quant-phone",\n\t"location",/'
expect native add rust-toolchain.toml
expect native add .cargo/config.toml
expect native add scripts/install-leptoskit-cli.sh
expect native add scripts/store/android/build-and-verify.sh
expect native edit .github/workflows/android-store.yml 's/ndk;27.1.12297006/ndk;28.0.13004108/'
expect native edit .github/workflows/android-store.yml 's/build-tools;36.0.0/build-tools;37.0.0/'
expect native edit .github/workflows/android-store.yml 's/java-version: "17"/java-version: "21"/'
# shellcheck disable=SC2016
expect native edit .github/workflows/android-store.yml 's/build-and-verify.sh solana "$stage"/build-and-verify.sh solana "$stage" --fast/'
phone_uses_cli() { edit crates/quant_phone/Cargo.toml 's/^\[dev-dependencies\]$/quant_cli = { path = "..\/quant_cli" }\n[dev-dependencies]/'; }
expect native phone_uses_cli
pass "native, guest and unrelated changes are told apart, including SDK, NDK, JDK, toolchain and CLI pins"

# A shared asset reaches only what loads it: the desktop tray icon, brand
# notes and the macOS-only icon never reach the phone, its own icons do.
expect unrelated add assets/brand/tray.png
expect unrelated add assets/brand/readme.md
expect unrelated add assets/brand/mac.svg
expect guest add assets/brand/mark.svg
expect native add assets/brand/square.svg
expect native add assets/brand/notify.png
expect native add assets/brand/android/launcher.png
expect unrelated edit leptoskit.toml 's/^image = "assets\/brand\/mac.svg"/image = "assets\/brand\/icon.svg"/'
expect native edit leptoskit.toml 's/^image = "assets\/brand\/square.svg"/image = "assets\/brand\/icon.svg"/'
android_icon() { printf '\n[app.icons.android]\nimage = "assets/brand/mac.svg"\n' >>leptoskit.toml; }
expect native android_icon
pass "assets and icon tables reach only the targets that load them"

# Cargo decides which locked crates the Android build compiles: AppKit only
# on macOS, JNI only on Android, and anything a build script or proc macro
# pulls in on the build machine.
expect unrelated lockbump appkit
expect native lockbump jni
expect native lockbump shlex
expect native lockbump syn
expect native lockbump bridge
pass "a lock entry is native only when Cargo compiles it for Android or the build machine"

# Renamed steps, the checkout, approval gates, the verifier and the
# Monosecret and 1Password setup are CI only. The build environment is not.
yml=.github/workflows/android-store.yml
expect unrelated edit "$yml" 's/- name: Install pinned bundletool verifier/- name: Fetch the verifier/'
expect unrelated edit "$yml" 's/- name: Build and verify signed Solana APK/- name: Build the APK/'
expect unrelated edit "$yml" 's/^    name: build and verify signed Solana APK/    name: build the Solana APK/'
expect unrelated edit "$yml" 's/bundletool-1.18.3/bundletool-1.18.4/g'
expect unrelated edit "$yml" 's/monosecret-bin/secret-bin/'
expect unrelated edit "$yml" 's/solana history/solana history --strict/'
expect unrelated edit "$yml" 's/cmp -s /cmp -s -- /'
expect unrelated edit "$yml" 's/fetch-depth: 0/fetch-depth: 1/'
expect unrelated edit "$yml" 's/timeout-minutes: 120/timeout-minutes: 90/'
expect unrelated edit "$yml" 's/actions\/checkout@0000000000000000000000000000000000000000 # v4/actions\/checkout@0000000000000000000000000000000000000000 # v4.4.0/'
expect native edit "$yml" 's/runs-on: ubuntu-24.04/runs-on: ubuntu-26.04/'
expect native edit "$yml" 's/rustup target add aarch64-linux-android/rustup target add aarch64-linux-android x86_64-linux-android/'
# shellcheck disable=SC2016
expect native edit "$yml" 's/"$RUNNER_TEMP\/cli"/"$RUNNER_TEMP\/lk"/'
expect native insert "$yml" '^          persist-credentials: false$' '          submodules: true'
expect native insert "$yml" '^          echo "BUNDLETOOL_JAR=' '          sdkmanager "cmake;3.22.1"'
pass "renamed steps and CI-only verifier, auth and gate steps are not native"

unknown() { # mutation...
	candidate "$@"
	classify route
	[[ $STATUS == 2 ]] || fail "expected an unclassifiable failure for '$*' (status $STATUS: $OUTPUT)"
}
unknown add new-thing/file
unknown add platforms/orphan/file
unknown edit leptoskit.toml 's/^\[targets.desktop\]/[mystery]/'
unknown edit Cargo.toml 's/^\[profile.release\]/[workspace.metadata]/'
unknown edit Cargo.toml 's/^lto = true/lto = """true"""/'
unknown edit Cargo.lock 's/^version = 4/[[/'
unknown edit crates/quant_phone/Cargo.toml 's/^ndk = { workspace = true }/ndk = { package = "ndk-sys", version = "1" }/'
unknown ln -s docs/a.md docs/link.md
# Ambiguous inputs stop for a rule instead of asking for a store spend: a
# build step nothing recognizes, an export nothing in the repository reads,
# and an asset named by a file without a rule.
unknown insert "$yml" '^      - name: Build and verify signed Solana APK$' '      - run: ./prepare'
unknown insert "$yml" '^      - name: Build and verify signed Solana APK$' '      - uses: example/setup@0000000000000000000000000000000000000000'
unknown edit "$yml" 's/BUNDLETOOL_JAR=/BUNDLETOOL_PATH=/'
unknown add assets/brand/odd.png
# Without Cargo's answer, a lock entry some platform reaches stops the run,
# unless something else already makes the change native.
CARGO=false unknown lockbump appkit
contains "$OUTPUT" "without Cargo's Android reach" "an unanswered lock entry says why it stopped"
lock_and_host() {
	lockbump appkit
	add platforms/android/extra
}
CARGO=false expect native lock_and_host
CARGO=false expect unrelated lockbump clap
both() {
	add platforms/android/extra
	add new-thing/file
}
unknown both
linked() { ln -s ../../docs/a.md platforms/android/notes.md; }
candidate linked
linked_base=$(git -C "$repo" rev-parse HEAD)
(cd "$repo" && add docs/a.md)
git -C "$repo" commit -qam 'docs behind a link'
classify route "$linked_base"
[[ $STATUS == 2 ]] || fail "a link in a shipped path was not refused (status $STATUS: $OUTPUT)"
candidate add docs/a.md
other=$(git -C "$repo" rev-parse HEAD)
git -C "$repo" checkout -qf "$shipped"
run bash -c 'cd "$1" && bash "$2" route "$3" HEAD' _ "$repo" "$CLASSIFY" "$other"
[[ $STATUS == 2 ]] || fail "a base that is not an ancestor was classified"
# Every file the app tracks has a rule: in a private clone, add every file of
# the current commit to a base holding only its manifests and links.
whole="$WORK/whole"
git clone -q --no-checkout --depth 1 "file://$ROOT" "$whole"
git -C "$whole" ls-tree -r HEAD |
	grep -E $'^120000 |\t(Cargo\\.toml|Cargo\\.lock|leptoskit\\.toml|(crates|platforms)/[^/]+/Cargo\\.toml)$' |
	GIT_INDEX_FILE="$WORK/index" git -C "$whole" update-index --add --index-info
manifests=$(GIT_INDEX_FILE="$WORK/index" git -C "$whole" write-tree)
manifests=$(git -C "$whole" commit-tree "$manifests" -m manifests </dev/null)
everything=$(git -C "$whole" commit-tree 'HEAD^{tree}' -p "$manifests" -m everything </dev/null)
run bash -c 'cd "$1" && bash "$2" route "$3" "$4"' _ "$whole" "$CLASSIFY" "$manifests" "$everything"
[[ $STATUS == 0 && ${OUTPUT##*$'\n'} == native ]] || fail "a tracked file has no rule: $OUTPUT"
pass "anything without a rule fails closed, and every tracked file has one"

# --- Pull request gate --------------------------------------------------------
native() { add platforms/android/app/src/main/AndroidManifest.xml; }
pr() { # expected-status mutation...
	local want=$1
	shift
	candidate "$@"
	classify pr
	[[ $STATUS == "$want" ]] || fail "pr gate: expected $want for '$*' (status $STATUS: $OUTPUT)"
}
changeset() { # file front-matter-body
	printf -- '---\n%b---\n\n# Change\n' "$2" | write ".changeset/$1.md"
}
with() { # front-matter-body
	native
	changeset change "$1"
}
pr 1 native
contains "$OUTPUT" 'quant_app: breaking' "the failure says what to add"
pr 1 with 'quant_app: patch\n'
pr 1 with 'quant_app: minor\n'
pr 1 with 'quant_app: feat\n'
pr 1 with 'quant_app:\n  type: fix\n'
pr 0 with 'quant_app: major\n'
pr 0 with 'quant_app: breaking\n'
pr 0 with 'quant_app:\n  bump: major\n  type: fix\n'
pr 0 with 'quant_app:\n  type: breaking\n'
pr 1 with 'quant_app:\n  bump: minor\n  type: breaking\n'
body_only() {
	native
	printf -- '---\nquant_app: patch\n---\n\nquant_app: major\n' | write .changeset/change.md
}
pr 1 body_only
for malformed in 'quant_app: huge\n' 'quant_app: major\nquant_app: patch\n' '"quant_app": major\n' 'quant_app: major # yes\n' \
	'other: major\n' 'quant_app:\n' 'quant_app:\n  bump: major\n  bump: major\n' '\nquant_app: major\n'; do
	malformed_too() {
		with 'quant_app: major\n'
		changeset other "$malformed"
	}
	pr 1 malformed_too
	contains "$OUTPUT" 'malformed front matter' "malformed changeset '$malformed'"
done
unclosed() {
	native
	printf -- '---\nquant_app: major\n' | write .changeset/change.md
}
pr 1 unclosed
crlf() {
	native
	printf -- '---\r\nquant_app: major\r\n---\r\n' | write .changeset/change.md
}
pr 1 crlf
pr 0 add crates/quant_app/src/lib.rs
pr 0 add docs/a.md
pr 2 add new-thing/file
CARGO=false pr 2 lockbump appkit
pr 0 edit "$yml" 's/- name: Install pinned bundletool verifier/- name: Fetch the verifier/'
pr 0 add assets/brand/tray.png
pass "a native pull request needs a well-formed major quant_app changeset"

# --- Release gate: MonoChange evidence ---------------------------------------
released_with() { # front-matter-body version [mutation...]: native by default
	local body=$1 version=$2
	shift 2
	(($#)) || set -- native
	git -C "$repo" checkout -qf "$shipped"
	git -C "$repo" clean -qfdx
	(cd "$repo" && "$@" && changeset intent "$body")
	git -C "$repo" add -A
	git -C "$repo" commit -qm 'native change'
	(cd "$repo" && release "$version" 6 && git rm -q .changeset/intent.md)
	write .monochange/releases/abcd/release.json <<EOF
{"kind":"monochange.releaseRecord","command":"prepare","version":"$version","versions":{"quant_app":"$version"},
 "released_packages":["quant_app"],"deleted_changesets":[".changeset/intent.md"]}
EOF
	git -C "$repo" add -A
	git -C "$repo" commit -qm "release $version"
}
gate_release() { # expected-status
	classify release
	[[ $STATUS == "$1" ]] || fail "release gate: expected $1 (status $STATUS: $OUTPUT)"
}
released_with 'quant_app: major\n' 2.0.0
gate_release 0
released_with 'quant_app:\n  bump: major\n' 2.0.0
gate_release 0
released_with 'quant_app: patch\n' 2.0.0
gate_release 1
contains "$OUTPUT" 'consumed a major quant_app changeset' "major version alone is not proof"
released_with 'quant_app: huge\n' 2.0.0
gate_release 1
released_with 'quant_app: major\n' 1.1.0
gate_release 1
contains "$OUTPUT" 'higher major version' "a native release needs a major version"
no_record() {
	native
	release 2.0.0 6
}
candidate no_record
gate_release 1
contains "$OUTPUT" 'consumed a major quant_app changeset' "a version bump without a release record is not proof"
candidate add crates/quant_app/src/lib.rs
gate_release 0
pass "a native release needs MonoChange evidence of a consumed major changeset, not just a version"

# --- Mocked private runner ------------------------------------------------------
tool="$WORK/tool"
mkdir -p "$tool/scripts/store/android"
cp "$ROOT/scripts/release-common.sh" "$tool/scripts/"
for script in classify-changes.sh update.sh submit-update.sh verify-artifacts.sh check-archive.sh common.sh; do
	cp "$ROOT/scripts/store/android/$script" "$tool/scripts/store/android/"
done
# Updates exist only for the whelmo package, whatever the checkout ships today.
legacy="$WORK/legacy"
cp -R "$tool" "$legacy"
sed "s/^ANDROID_STORE_PACKAGE=.*/ANDROID_STORE_PACKAGE=\"$package\"/" "$ROOT/scripts/store/android/common.sh" \
	>"$tool/scripts/store/android/common.sh"
sed 's/^ANDROID_STORE_PACKAGE=.*/ANDROID_STORE_PACKAGE="dev.leptoskit.quant"/' "$ROOT/scripts/store/android/common.sh" \
	>"$legacy/scripts/store/android/common.sh"
UPDATE="$tool/scripts/store/android/update.sh"

fake="$WORK/fakebin"
mkdir -p "$fake" "$WORK/trusted" "$WORK/calls"
cert_play=$(printf 'a%.0s' {1..64})
cert_solana=$(printf 'b%.0s' {1..64})
cert_app=$(printf 'c%.0s' {1..64})
mint=Mint1111111111111111111111111111111111111111
publisher=Pub11111111111111111111111111111111111111111
api_key=fixture-api-key-canary
keypair=$(jq -nc '[range(64) | . + 100]')
printf 'signed fixture apk' >"$WORK/app.apk"
apk_sha=$(sha "$WORK/app.apk")
cat >"$fake/stat" <<'EOF'
#!/usr/bin/env bash
[[ $1 == -c && $2 == '%u:%a' ]] || exit 1
if [[ -d $3 ]]; then echo "$EUID:700"; else echo '0:555'; fi
EOF
cat >"$fake/mountpoint" <<'EOF'
#!/usr/bin/env bash
[[ $1 == -q && $2 == "$STORE_VOLUME" && ${UNMOUNTED:-} != true ]]
EOF
printf '#!/usr/bin/env bash\necho 2.41.1\n' >"$fake/op"
# shellcheck disable=SC2016
printf '#!/usr/bin/env bash\n[[ $1 == --list && $2 == --file ]] && echo lib/arm64-v8a/libapp.so\n' >"$fake/jar"
cat >"$fake/monosecret" <<EOF
#!/usr/bin/env bash
set -eu
if [[ \$1 == --version ]]; then echo 'monosecret 0.5.4'; exit 0; fi
[[ \$1 == --file && \$2 == */review.toml && \$3 == --reason && \$5 == run && \$6 == --profile && \$7 == solana &&
	\$8 == --include && \$9 == LEPTOSKIT_PUBLISH_SOLANA_API_KEY && \${10} == --include &&
	\${11} == LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR && \${12} == -- ]]
[[ \$OP_SERVICE_ACCOUNT_TOKEN == fixture-token && \$* != *fixture-token* ]]
unset OP_SERVICE_ACCOUNT_TOKEN
shift 12
export LEPTOSKIT_PUBLISH_SOLANA_API_KEY=$api_key
export LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR='$keypair'
if [[ \${BAD_SECRET:-} == yes ]]; then export LEPTOSKIT_PUBLISH_SOLANA_KEYPAIR='"$api_key"'; fi
exec "\$@"
EOF
cat >"$fake/apksigner" <<EOF
#!/usr/bin/env bash
echo 'Verified using v2 scheme (APK Signature Scheme v2): true'
echo "Signer #1 certificate SHA-256 digest: \${FAKE_CERT:-$cert_solana}"
EOF
cat >"$fake/aapt2" <<EOF
#!/usr/bin/env bash
printf '%s\n' "package: name='$package' versionCode='6' versionName='2.0.0'" "sdkVersion:'26'" \
	"targetSdkVersion:'36'" "native-code: 'arm64-v8a'"
EOF
cat >"$fake/gh" <<'EOF'
#!/usr/bin/env bash
[[ $1 == api && $2 == */actions/runs/42/jobs* ]] || exit 1
printf '{"jobs":[{"run_attempt":1,"steps":[{"name":"Submit the approved Solana dApp Store update","conclusion":"%s"}]}]}\n' "$PRIOR"
EOF
# The publisher runs with an empty environment and PATH=/usr/bin:/bin, so its
# fixtures and the tools that PATH may lack (sha256sum on macOS) are baked in.
jq_bin=$(command -v jq)
sha256_bin=$(command -v sha256sum)
cat >"$WORK/trusted/solana-kit-publisher" <<EOF
#!/usr/bin/env bash
set -euo pipefail
if [[ \${1:-} == --version ]]; then
	# Builtins only: the version probe runs with no environment at all.
	reported='solana-kit-publisher 0.1.5'
	[[ ! -f "$WORK/reported-version" ]] || reported=\$(<"$WORK/reported-version")
	printf '%s\n' "\$reported"
	exit 0
fi
die() { echo "\$1" >>"$WORK/calls/errors"; exit 1; }
[[ \$* != *$api_key* && \$* != *'[100,101'* ]] || die 'secret in argv'
extra=\$(compgen -e | grep -Ev '^(HOME|PATH|PWD|SHLVL|OLDPWD|_)\$' || true)
[[ -z \$extra ]] || die "inherited environment: \$extra"
[[ \$PWD == "\$HOME" && \$PWD == */solana-update-6/state ]] || die 'wrong working directory'
[[ \$(cat) == $api_key ]] || die 'api key was not piped'
arguments="\$*" expected='' signer='' apk=''
while ((\$#)); do
	case \$1 in
	--apk-file) apk=\$2 ;;
	--expect-release) expected=\$2 ;;
	--keypair) signer=\$(cat "\$2") ;;
	esac
	shift
done
[[ \$signer == '$keypair' ]] || die 'wrong keypair'
$jq_bin -e --arg sha "\$("$sha256_bin" "\$apk" | cut -c1-64)" '(keys | length) == 7 and .apk_sha256 == \$sha' "\$expected" >/dev/null ||
	die 'expected release must have seven fields and the APK digest'
printf '%s\n' "\$arguments" >>"$WORK/calls/publisher"
mode=\$(cat "$WORK/mode" 2>/dev/null || echo ok)
mkdir -p .solana-kit-publisher
echo '{}' >.solana-kit-publisher/checkpoint.json
# A leaking publisher must still reach neither the job log nor the disk.
echo "leak $api_key \$signer Ticket ID: T-1"
echo "leak $api_key \$signer" >&2
[[ \$mode != no-strict ]] || exit 1
submitted=true
[[ \$mode == ok ]] || submitted=false
$jq_bin -n --argjson submitted "\$submitted" --slurpfile expected "\$expected" \
	'{expected:\$expected[0], release_id:"release-1", submitted:\$submitted}' >.solana-kit-publisher/strict.json
[[ \$mode != fail ]] || exit 1
EOF
# The submission runner has no Cargo: any use of it, as CARGO or on PATH, is
# recorded and fails. It has a directory of its own so real Cargo runs can drop it.
nocargo="$WORK/nocargo"
mkdir -p "$nocargo"
printf '#!/usr/bin/env bash\necho "$*" >>%q\nexit 101\n' "$WORK/calls/cargo" >"$nocargo/cargo"
chmod +x "$fake"/* "$nocargo/cargo" "$WORK/trusted/solana-kit-publisher"
# Only the signing job's route step runs the real Cargo, offline from the registry.
# Its PATH lacks the sentinel: a Cargo shim such as mbx's runs the first cargo on PATH.
with_cargo=(PATH="$fake:$PATH" CARGO="$(command -v cargo)" CARGO_HOME="$CARGO_HOME" CARGO_NET_OFFLINE=true
	RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}")
[[ -z ${RUSTUP_TOOLCHAIN:-} ]] || with_cargo+=(RUSTUP_TOOLCHAIN="$RUSTUP_TOOLCHAIN")
# update.sh pins the publisher at the #241 merge; its parent is the old pin.
publisher_commit=d96d82f28a328bc8f2689a87f8bd0a57297608d6
old_publisher_commit=fef531847ad7c8fd0eebc804b8efb536230b6da2
lock() { # revision [version [sha256]]
	jq -n --arg bin "$WORK/trusted/solana-kit-publisher" \
		--arg sha "${3:-$(sha "$WORK/trusted/solana-kit-publisher")}" --arg revision "$1" --arg version "${2-0.1.5}" \
		'{publisher_bin:$bin, publisher_sha256:$sha, publisher_revision:$revision, publisher_version:$version}' \
		>"$WORK/trusted/solana.json"
}
lock "$publisher_commit"

released_with 'quant_app: major\n' 2.0.0
git -C "$repo" tag v2.0.0
released=$(git -C "$repo" rev-parse HEAD)
notes_sha=$(printf '%s' Fixes | sha256sum | cut -c1-64)
approval() { # apk-sha [release]
	printf '%s' "confirmed:solana-update:$package:v2.0.0:6:${2:-$released}:shipped:v1.0.0:5:$shipped:apk:$1:cert:$cert_solana"
	printf '%s' ":mint:$mint:publisher:$publisher:notes:$notes_sha:lock:$(sha "$WORK/trusted/solana.json")"
	printf ':spend-approved:public-on-approval'
}
bound() { # release [apk-sha [run]]: the signing job's native route output
	printf 'native:%s:%s:%s:%s:%s' "$package" "$shipped" "$1" "${2:-$apk_sha}" "${3:-42}"
}

volume='' temp='' slot=''
fresh() { # a new private volume and runner temp per scenario
	volume=$(mktemp -d "$WORK/volume.XXXXXX")
	temp=$(mktemp -d "$WORK/temp.XXXXXX")
	slot="$volume/solana-update-6"
	mkdir -p "$temp/android-solana-update/artifact" "$temp/android-store/solana"
	cp "$WORK/app.apk" "$temp/android-solana-update/artifact/quant-2.0.0-6.apk"
	jq -n --arg package "$package" --arg sha "$apk_sha" \
		'{package:$package, app_version:"2.0.0", version_code:6, sha256:$sha}' >"$temp/android-store/solana/metadata.json"
	rm -rf "$WORK/calls" "$WORK/mode"
	mkdir "$WORK/calls"
	git -C "$repo" checkout -qf "$released"
}
update() { # phase [VAR=value...]
	local phase=$1 script=$UPDATE secret
	shift
	if [[ ${1:-} == legacy ]]; then
		script="$legacy/scripts/store/android/update.sh"
		shift
	fi
	: >"$temp/output"
	# shellcheck disable=SC2016
	run env -i PATH="$nocargo:$fake:$PATH" HOME="$WORK" \
		GITHUB_REPOSITORY=leptoskit/whelmo GITHUB_EVENT_NAME=push GITHUB_REF=refs/heads/main \
		GITHUB_WORKFLOW_REF=leptoskit/whelmo/.github/workflows/release.yml@refs/heads/main \
		GITHUB_SHA="$released" EXPECTED_COMMIT="$released" GITHUB_RUN_ID=42 GITHUB_RUN_ATTEMPT=1 \
		GITHUB_OUTPUT="$temp/output" RELEASE_TAG=v2.0.0 QUANT_ROOT="$repo" RUNNER_TEMP="$temp" \
		RUNNER_ENVIRONMENT=self-hosted SOLANA_UPDATE=true SOLANA_SHIPPED="live:$package:v1.0.0:5:$shipped" \
		SOLANA_UPDATE_APPROVAL="$(approval "$apk_sha")" STORE_VOLUME="$volume" STORE_LOCK="$WORK/trusted/solana.json" \
		UPLOAD_CERT_SHA256="$cert_play" SOLANA_UPLOAD_CERT_SHA256="$cert_solana" PLAY_APP_CERT_SHA256="$cert_app" \
		SOLANA_APP_MINT="$mint" SOLANA_PUBLISHER="$publisher" SOLANA_WHATS_NEW=Fixes BUILD_SHA256="$apk_sha" \
		BUILD_ROUTE="$(bound "$released")" CARGO="$nocargo/cargo" \
		APKSIGNER="$fake/apksigner" AAPT2="$fake/aapt2" JAR_BIN="$fake/jar" \
		"$@" bash -c 'cd "$1" && shift && exec bash "$@"' _ "$repo" "$script" "$phase"
	for secret in "$api_key" '[100,101' fixture-token 'Ticket ID'; do
		lacks "$OUTPUT" "$secret" "$phase output leaks publisher output or a secret"
	done
}
ok() {
	update "$@"
	[[ $STATUS == 0 ]] || fail "$* failed: $OUTPUT $(cat "$WORK/calls/errors" 2>/dev/null)"
}
refused() { # message phase [VAR=value...]
	local message=$1
	shift
	update "$@"
	[[ $STATUS != 0 ]] || fail "expected refusal for $*"
	contains "$OUTPUT" "$message" "refusal for $*"
}
calls() { if [[ -f $WORK/calls/publisher ]]; then wc -l <"$WORK/calls/publisher" | tr -d ' '; else echo 0; fi; }
output() { cat "$temp/output"; }
submit() { ok submit OP_SERVICE_ACCOUNT_TOKEN=fixture-token "$@"; }
no_cargo() { # [failure]
	[[ ! -e $WORK/calls/cargo ]] || fail "${1:-Cargo ran on the submission runner}: $(cat "$WORK/calls/cargo")"
}
refused_submit() { # message [VAR=value...]
	local message=$1
	shift
	refused "$message" submit OP_SERVICE_ACCOUNT_TOKEN=fixture-token "$@"
}

# --- Routing in the signing job -------------------------------------------------
fresh
ok route
contains "$(output)" 'update=true' "a native release asks for an update"
contains "$(output)" "apk_sha256=$apk_sha" "the route reports the verified digest for the approval"
contains "$(output)" "route=$(bound "$released")" "the route binds package, shipped and release commits, APK and run"
contains "$OUTPUT" 'Nothing is submitted until the owner approves' "routing claims no submission"
for kind in guest:crates/quant_app/src/lib.rs unrelated:docs/a.md; do
	route_release() {
		add "${kind#*:}"
		release 2.0.0 6
	}
	candidate route_release
	git -C "$repo" tag -f v2.0.0 >/dev/null
	other=$(git -C "$repo" rev-parse HEAD)
	ok route GITHUB_SHA="$other" EXPECTED_COMMIT="$other"
	contains "$(output)" 'update=false' "${kind%%:*} releases are not submitted"
	lacks "$(output)" 'route=' "only a native route is passed on"
	contains "$OUTPUT" 'not submitted' "${kind%%:*} message"
	lacks "$OUTPUT" 'CodePush delivers' "no false CodePush claim"
	# A route bound to a guest or unrelated release still never submits.
	refused 'only native' preflight GITHUB_SHA="$other" EXPECTED_COMMIT="$other" BUILD_ROUTE="$(bound "$other")"
done
mystery_release() {
	add new-thing/file
	release 2.0.0 6
}
candidate mystery_release
git -C "$repo" tag -f v2.0.0 >/dev/null
other=$(git -C "$repo" rev-parse HEAD)
refused 'classification or release evidence failed' route GITHUB_SHA="$other" EXPECTED_COMMIT="$other"
candidate no_record
git -C "$repo" tag -f v2.0.0 >/dev/null
other=$(git -C "$repo" rev-parse HEAD)
refused 'classification or release evidence failed' route GITHUB_SHA="$other" EXPECTED_COMMIT="$other"
git -C "$repo" tag -f v2.0.0 "$released" >/dev/null
fresh
for shipped_line in '' "live:$package:v1.0.0:5:${shipped:0:12}" "live:dev.leptoskit.quant:v1.0.0:5:$shipped" \
	"$package:v1.0.0:5:$shipped" "live:$package:v1.0.0:5:$shipped:extra"; do
	refused 'ANDROID_SOLANA_SHIPPED must be' route SOLANA_SHIPPED="$shipped_line"
done
refused 'does not match its confirmation' route SOLANA_SHIPPED="live:$package:v1.0.0:4:$shipped"
refused 'not its published tag' route SOLANA_SHIPPED="live:$package:v1.0.1:5:$shipped"
refused 'not an earlier release' route SOLANA_SHIPPED="live:$package:v2.0.0:6:$released"
refused 'not an earlier release' route SOLANA_SHIPPED="live:$package:v1.0.0:5:0123456789012345678901234567890123456789"
old_identity() { edit leptoskit.toml 's/^package_id = .*/package_id = "dev.leptoskit.quant"/'; }
candidate old_identity
git -C "$repo" tag v0.9.0
legacy_listing=$(git -C "$repo" rev-parse HEAD)
git -C "$repo" checkout -qf "$released"
refused 'not an earlier release' route SOLANA_SHIPPED="live:$package:v1.0.0:5:$legacy_listing"
git -C "$repo" tag -d v0.9.0 >/dev/null
refused "only for $package" route legacy
refused 'disabled' route SOLANA_UPDATE=
refused 'cannot both be enabled' route STORE_REVIEW=true
refused 'unexpected provider token' route OP_SERVICE_ACCOUNT_TOKEN=fixture-token
refused 'trusted release workflow' route GITHUB_REF=refs/heads/other
pass "only native releases since the exact confirmed shipped release of $package are routed"

# --- Gates before any credential or mutation ------------------------------------
fresh
refused 'disabled' preflight SOLANA_UPDATE=false
refused 'cannot both be enabled' preflight STORE_REVIEW=true
refused 'private runner' preflight RUNNER_ENVIRONMENT=github-hosted
refused "only for $package" preflight legacy
refused 'must differ' preflight PLAY_APP_CERT_SHA256="$cert_solana"
refused 'missing app mint' preflight SOLANA_APP_MINT=
refused 'missing app mint' preflight SOLANA_WHATS_NEW=' '
refused 'differs from the verified build' preflight BUILD_SHA256="$cert_play" BUILD_ROUTE="$(bound "$released" "$cert_play")"
refused 'mismatched native route from the signing job' preflight BUILD_SHA256=
refused 'missing exact owner approval' preflight SOLANA_UPDATE_APPROVAL=
refused 'missing exact owner approval' preflight SOLANA_UPDATE_APPROVAL="$(approval "$cert_play")"
refused 'missing exact owner approval' preflight SOLANA_UPDATE_APPROVAL="$(approval "$apk_sha" | sed 's/:spend-approved//')"
refused 'missing exact owner approval' preflight SOLANA_UPDATE_APPROVAL="$(approval "$apk_sha" | sed 's/:public-on-approval//')"
refused 'missing exact owner approval' preflight SOLANA_WHATS_NEW='Other notes'
refused 'missing exact owner approval' preflight SOLANA_APP_MINT=Mint2222222222222222222222222222222222222222
refused 'certificate mismatch' preflight FAKE_CERT="$cert_app"
refused 'missing private mount' preflight UNMOUNTED=true
refused 'unexpected provider token' preflight OP_SERVICE_ACCOUNT_TOKEN=fixture-token
refused 'unexpected credentials' preflight LEPTOSKIT_PUBLISH_SOLANA_API_KEY=x
refused 'unexpected credentials' preflight DAPP_STORE_PORTAL_URL=https://example.invalid
refused_submit 'missing matching preflight'
rm "$temp/android-solana-update/artifact/quant-2.0.0-6.apk"
refused 'downloaded APK' preflight
[[ ! -e $slot && $(calls) == 0 && -z $(ls -A "$volume") ]] || fail "a refused run must not touch the volume or publish"
pass "updates stay off until configured, and nothing changes before the exact owner approval"

# --- Exact publisher pin ------------------------------------------------------------
# The same binary and digest at the same CLI version, approved for that exact
# lock, is still refused under the old revision or any other version.
fresh
for pin in "$old_publisher_commit 0.1.5" "0000000000000000000000000000000000000000 0.1.5" \
	"${publisher_commit:0:12} 0.1.5" "$publisher_commit 0.1.6" "$publisher_commit 0.1.4" \
	"$publisher_commit v0.1.5" "$publisher_commit "; do
	lock "${pin%% *}" "${pin#* }"
	refused 'untrusted Solana publisher' preflight
	refused_submit 'untrusted Solana publisher'
done
# Swapping the lock back to the old revision after a passing preflight is
# refused before the secrets resolve.
lock "$publisher_commit"
ok preflight
lock "$old_publisher_commit"
refused_submit 'untrusted Solana publisher'
# The binary must report exactly the pinned version, even when the lock agrees
# with it, and must still match the locked digest.
lock "$publisher_commit"
for reported in 'solana-kit-publisher 0.1.6' 'solana-kit-publisher 0.1.5-rc.1' \
	'solana-kit-publisher 0.1.5 (fef5318)' 'solana_kit_dapp_publisher_cli 0.1.5' ''; do
	printf '%s' "$reported" >"$WORK/reported-version"
	refused 'untrusted Solana publisher' preflight
done
printf 'solana-kit-publisher 0.1.6' >"$WORK/reported-version"
lock "$publisher_commit" 0.1.6
refused 'untrusted Solana publisher' preflight
refused_submit 'untrusted Solana publisher'
rm "$WORK/reported-version"
lock "$publisher_commit" 0.1.5 "$(printf '0%.0s' {1..64})"
refused 'untrusted Solana publisher' preflight
# An approval given under the old pin does not carry over to the repin.
lock "$old_publisher_commit"
stale=$(approval "$apk_sha")
lock "$publisher_commit"
refused 'missing exact owner approval' preflight SOLANA_UPDATE_APPROVAL="$stale"
[[ ! -e $slot && $(calls) == 0 && -z $(ls -A "$volume") ]] || fail "a refused publisher pin must not touch the volume or publish"
pass "only solana-kit-publisher 0.1.5 at $publisher_commit is trusted, before any change"

# --- One submission ---------------------------------------------------------------
fresh
jq -e --arg revision "$publisher_commit" '.publisher_revision == $revision and .publisher_version == "0.1.5"' \
	"$WORK/trusted/solana.json" >/dev/null || fail "submissions run under the repinned publisher"
ok preflight
contains "$(output)" 'submit=true' "preflight asks for one submission"
[[ $(calls) == 0 && ! -e $slot ]] || fail "preflight must not claim or publish"
submit
contains "$OUTPUT" 'Submitted to the Solana dApp Store for review' "success is reported"
[[ $(calls) == 1 && -d $slot/completed && $(cat "$slot/commit") == "$released" ]] || fail "expected one completed submission"
jq -e --arg package "$package" --arg sha "$apk_sha" --arg cert "$cert_solana" --arg mint "$mint" --arg publisher "$publisher" \
	'. == {package:$package, version_name:"2.0.0", version_code:6, apk_sha256:$sha,
	certificate_sha256:$cert, app_mint:$mint, publisher:$publisher}' "$slot/release.json" >/dev/null ||
	fail "expected the seven release fields"
arguments=$(cat "$WORK/calls/publisher")
for want in "--apk-file $slot/app.apk" "--expect-release $slot/release.json" '--whats-new Fixes' '--idempotency-key ' \
	'--portal-url https://publish.solanamobile.com' '--api-key-stdin' '--keypair /dev/fd/'; do
	contains "$arguments" "$want" "publisher arguments"
done
lacks "$arguments" 'resume' "a new submission never resumes"
if grep -rl -F -e "$api_key" -e '[100,101' -e 'Ticket ID' "$volume" "$temp"; then
	fail "a secret or publisher output was written to disk"
fi
ok preflight GITHUB_RUN_ATTEMPT=2 PREVIOUS_SUBMISSION=true
contains "$(output)" 'submit=false' "a finished update is not submitted again"
refused_submit 'an earlier attempt exists' GITHUB_RUN_ATTEMPT=2
[[ $(calls) == 1 ]] || fail "a finished update reached the publisher again"
pass "one approved native update is submitted once by the repinned publisher, with secrets and publisher output kept out of logs and disk"

# --- Interrupted and uncertain submissions never retry ------------------------------
for mode in fail no-strict unconfirmed; do
	fresh
	ok preflight
	echo "$mode" >"$WORK/mode"
	refused_submit 'reconcile it with the portal, never retry it'
	[[ -d $slot && ! -e $slot/completed && $(calls) == 1 ]] || fail "$mode: the claim stays and nothing completes"
	rm "$WORK/mode"
	refused 'an earlier attempt exists' preflight GITHUB_RUN_ATTEMPT=2 PREVIOUS_SUBMISSION=true
	refused_submit 'an earlier attempt exists' GITHUB_RUN_ATTEMPT=2
	[[ $(calls) == 1 ]] || fail "$mode: an ambiguous attempt was resumed or retried"
done
fresh
ok preflight
refused_submit 'no attempt was made' BAD_SECRET=yes
[[ ! -e $slot && $(calls) == 0 ]] || fail "a bad secret must not claim the release"
refused 'missing from storage' preflight GITHUB_RUN_ATTEMPT=2 PREVIOUS_SUBMISSION=true
PRIOR=failure ok history GITHUB_RUN_ATTEMPT=2 PRIOR=failure
contains "$(output)" 'submitted=true' "history sees an earlier submission step"
ok history GITHUB_RUN_ATTEMPT=2 PRIOR=skipped
contains "$(output)" 'submitted=false' "history ignores a skipped step"
pass "failed, interrupted and unconfirmed attempts stop for manual reconciliation"

# --- Earlier releases ---------------------------------------------------------------
fresh
mkdir -p "$volume/solana-update-4"
refused 'unresolved solana-update-4' preflight
mkdir "$volume/solana-update-4/completed"
echo "$released" >"$volume/solana-update-4/commit"
refused 'not live yet' preflight
echo "$shipped" >"$volume/solana-update-4/commit"
ok preflight
fresh
mkdir -p "$volume/solana-update-4" "$volume/solana-update-4/closed"
ok preflight
fresh
mkdir -p "$volume/solana-6"
refused 'first-listing review already holds' preflight
pass "an unresolved or unpublished earlier update, or a first-listing slot, blocks the next one"

# --- Lock-only native releases ------------------------------------------------------
# The only native change is a locked crate the Android build compiles. The
# signing job asks Cargo. The submission runner never does: it takes only the
# exact bound route for those lock entries and checks everything else itself.
view=()
at() { # release: check it out on a fresh runner, with the update job's view of it
	fresh
	git -C "$repo" checkout -qf "$1"
	view=(GITHUB_SHA="$1" EXPECTED_COMMIT="$1" BUILD_ROUTE="$(bound "$1")" SOLANA_UPDATE_APPROVAL="$(approval "$apk_sha" "$1")")
}
released_with 'quant_app: major\n' 2.0.0 lockbump jni
lock_release=$(git -C "$repo" rev-parse HEAD)
at "$lock_release"
ok route "${view[@]}" "${with_cargo[@]}"
contains "$(output)" 'update=true' "a lock-only native release asks for an update"
contains "$(output)" "route=$(bound "$lock_release")" "the signing job binds Cargo's answer"
contains "$OUTPUT" 'native: Cargo.lock jni' "Cargo decides the lock entry on the signing job"
no_cargo 'the real Cargo run reached the sentinel'
refused 'classification or release evidence failed' route "${view[@]}"
contains "$OUTPUT" "without Cargo's Android reach" "the signing job still stops without Cargo's answer"
lacks "$(output)" 'update=true' "an undetermined release is not routed"
[[ -s $WORK/calls/cargo ]] || fail "the Cargo sentinel must record its use"
at "$lock_release"
ok preflight "${view[@]}"
contains "$(output)" 'submit=true' "the bound route lets a lock-only release through preflight"
contains "$OUTPUT" 'Android reach from the build job' "the lock entry is decided by the bound route"
submit "${view[@]}"
[[ $(calls) == 1 && -d $slot/completed && $(cat "$slot/commit") == "$lock_release" ]] ||
	fail "expected one completed lock-only submission"
no_cargo
pass "a lock-only native release submits once on the signing job's bound Cargo answer, without Cargo"

at "$lock_release"
other_commit=$(printf '1%.0s' {1..40})
for forged in '' "$(bound "$released")" "$(bound "$lock_release" "$cert_play")" "$(bound "$lock_release" "$apk_sha" 41)" \
	"$(bound "$lock_release")0" " $(bound "$lock_release")" "native:dev.leptoskit.quant:$shipped:$lock_release:$apk_sha:42" \
	"native:$package:$other_commit:$lock_release:$apk_sha:42" "guest:$package:$shipped:$lock_release:$apk_sha:42"; do
	refused 'mismatched native route from the signing job' preflight "${view[@]}" BUILD_ROUTE="$forged"
	refused_submit 'mismatched native route from the signing job' "${view[@]}" BUILD_ROUTE="$forged"
done
refused 'differs from the verified build' preflight "${view[@]}" \
	BUILD_SHA256="$cert_play" BUILD_ROUTE="$(bound "$lock_release" "$cert_play")"
# The shipped release and this release are still checked here, independently.
refused 'does not match its confirmation' preflight "${view[@]}" SOLANA_SHIPPED="live:$package:v1.0.0:4:$shipped"
refused 'not its published tag' preflight "${view[@]}" SOLANA_SHIPPED="live:$package:v1.0.1:5:$shipped"
refused 'not an earlier release' preflight "${view[@]}" SOLANA_SHIPPED="live:$package:v2.0.0:6:$lock_release"
refused 'wrong release' preflight "${view[@]}" RELEASE_TAG=v2.0.1
[[ ! -e $slot && $(calls) == 0 && -z $(ls -A "$volume") ]] || fail "a refused route must not touch the volume or publish"
no_cargo
pass "a missing, stale or forged route, or other shipped or release evidence, is refused before any change"

# A lock change the phone host cannot reach, or one Cargo does not compile for
# Android, is not routed. A route bound to the first still never submits.
for crate in appkit clap; do
	released_with 'quant_app: major\n' 2.0.0 lockbump "$crate"
	at "$(git -C "$repo" rev-parse HEAD)"
	ok route "${view[@]}" "${with_cargo[@]}"
	contains "$(output)" 'update=false' "a $crate lock change is not an Android change"
	lacks "$(output)" 'route=' "a $crate lock change passes no route on"
	no_cargo 'the real Cargo run reached the sentinel'
done
at "$(git -C "$repo" rev-parse HEAD)"
refused 'only native' preflight "${view[@]}"
refused_submit 'only native' "${view[@]}"
# Without MonoChange evidence of a consumed major changeset, or with a change
# no rule covers, neither job accepts it: the bound route decides only Cargo's part.
no_record_lock() {
	lockbump jni
	release 2.0.0 6
}
lock_and_unknown() {
	lockbump jni
	add new-thing/file
}
for weak in patch no_record unknown; do
	why='consumed a major quant_app changeset'
	case $weak in
	patch) released_with 'quant_app: patch\n' 2.0.0 lockbump jni ;;
	no_record) candidate no_record_lock ;;
	unknown)
		released_with 'quant_app: major\n' 2.0.0 lock_and_unknown
		why='cannot classify, add a rule: new-thing/file'
		;;
	esac
	at "$(git -C "$repo" rev-parse HEAD)"
	refused 'classification or release evidence failed' route "${view[@]}" "${with_cargo[@]}"
	contains "$OUTPUT" "$why" "$weak: the signing job refuses it"
	no_cargo 'the real Cargo run reached the sentinel'
	at "$(git -C "$repo" rev-parse HEAD)"
	refused 'classification or release evidence failed' preflight "${view[@]}"
	contains "$OUTPUT" "$why" "$weak: the submission runner refuses it itself"
	refused_submit 'classification or release evidence failed' "${view[@]}"
	[[ ! -e $slot && $(calls) == 0 ]] || fail "$weak: an unproven release must not publish"
	no_cargo
done
pass "a non-Android lock change, an unknown change or a release without major evidence never submits"

printf 'all Android Solana update tests passed\n'
