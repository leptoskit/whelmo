#!/usr/bin/env bash
# What the changes between two commits mean for the Android phone app:
#   native     only a new store binary delivers it
#   guest      only the screen's Wasm guest changed
#   unrelated  nothing the Android app ships
# A path, manifest key, lock entry or build step without a rule is an error,
# never a guess, and so is a lock entry whose Android reach Cargo cannot report.
#
#   classify-changes.sh route   BASE HEAD  print the route
#   classify-changes.sh pr      BASE HEAD  native also needs a major quant_app changeset in BASE..HEAD
#   classify-changes.sh release BASE HEAD  native also needs a MonoChange release in BASE..HEAD that
#                                          consumed a major quant_app changeset, and a higher major
#   classify-changes.sh release BASE HEAD cargo-native
#                                          the same without Cargo: lock entries it would decide count
#                                          as native, because the trusted build job found this exact
#                                          range native. Everything else is classified as usual.
# Exit status: 0 classified, 1 gate failed, 2 could not classify.
set -euo pipefail
export GIT_NO_REPLACE_OBJECTS=1 LC_ALL=C
unknown() {
	printf 'classify-changes: cannot classify, add a rule: %s\n' "$*" >&2
	exit 2
}
gate() {
	printf 'classify-changes: %s\n' "$*" >&2
	exit 1
}
[[ ($# == 3 && $1 =~ ^(route|pr|release)$) || ($# == 4 && $1 == release && $4 == cargo-native) ]] ||
	unknown 'usage: classify-changes.sh route|pr|release BASE HEAD, or release BASE HEAD cargo-native'
mode=$1
cargo_native=${4:+true}
base=$(git rev-parse --verify --quiet --end-of-options "$2^{commit}") || unknown "no commit $2"
head=$(git rev-parse --verify --quiet --end-of-options "$3^{commit}") || unknown "no commit $3"
git merge-base --is-ancestor "$base" "$head" || unknown 'the base is not an ancestor of the head'
work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT

# One `section<US>key<US>value` record per TOML key. Comments and layout are
# dropped and multi-line arrays and tables joined. Multi-line strings and
# anything else unexpected fail.
# shellcheck disable=SC2016
toml_awk='
function scan(s,   i, c, q, out) {
	out = ""; q = ""; depth = 0
	for (i = 1; i <= length(s); i++) {
		c = substr(s, i, 1)
		if (q == "") {
			if (c == "#") break
			if (c == "\"" || c == "\047") q = c
			else if (c == "[" || c == "{") depth++
			else if (c == "]" || c == "}") depth--
		} else if (c == "\\" && q == "\"") { out = out c; i++; c = substr(s, i, 1) }
		else if (c == q) q = ""
		out = out c
	}
	if (q != "") bad = 1
	return out
}
function emit() { printf "%s\037%s\037%s\n", section, key, value; open = 0 }
{
	if (index($0, "\"\"\"") || index($0, "\047\047\047")) { bad = 1; exit }
	line = scan($0); gsub(/^[ \t\r]+|[ \t\r]+$/, "", line)
	if (bad) exit
	if (open > 0) { value = value " " line; open += depth; if (open <= 0) emit(); next }
	if (line == "") next
	if (line ~ /^\[\[.*\]\]$/) { h = substr(line, 3, length(line) - 4); count[h]++; section = h "#" count[h]; next }
	if (line ~ /^\[.*\]$/) { section = substr(line, 2, length(line) - 2); next }
	if (match(line, /^("[^"]+"|[A-Za-z0-9_.-]+)[ \t]*=/)) {
		key = substr(line, 1, RLENGTH - 1); sub(/[ \t]+$/, "", key); gsub(/"/, "", key)
		value = substr(line, RLENGTH + 1); sub(/^[ \t]+/, "", value)
		open = depth; if (open <= 0) emit()
		next
	}
	bad = 1; exit
}
END { if (bad || open > 0) exit 3 }'
records() { # rev path
	git show "$1:$2" 2>/dev/null | awk "$toml_awk" || unknown "$2 is missing or unreadable at ${1:0:12}"
}

# The workspace's crates, their non-dev dependencies, and what each app half
# builds. Dependency keys must be package names: a rename hides an edge.
# shellcheck disable=SC2016
graph() { # rev out
	local rev=$1 out=$2 path
	mkdir "$out"
	: >"$out/host"
	while IFS= read -r -d '' path; do
		[[ $path =~ ^(crates|platforms)/[^/]+/Cargo\.toml$ ]] || continue
		records "$rev" "$path" | awk -F '\037' -v dir="${path%/Cargo.toml}" '
			$1 == "package" && $2 == "name" { name = $3; gsub(/"/, "", name) }
			$1 ~ /(^|\.)(build-)?dependencies$/ { key = $2; sub(/\..*/, "", key); deps[key]; if ($3 ~ /(^|[{,])[ \t]*package[ \t]*=/) bad = 1 }
			$1 ~ /(^|\.)(build-)?dependencies\.[^.]+$/ { key = $1; sub(/.*\./, "", key); deps[key]; if ($2 == "package") bad = 1 }
			END {
				if (bad || name == "") exit 3
				print "N\037" dir "\037" name
				for (key in deps) print "D\037" name "\037" key
			}' || unknown "renamed dependency or no package name in $path at ${rev:0:12}"
	done < <(git ls-tree -r -z --name-only "$rev" -- crates platforms) >"$out/graph"
	for half in native:platforms/android guest:crates/quant_app; do
		awk -F '\037' -v root="${half#*:}" '
			$1 == "N" { dir[$3] = $2; name[$2] = $3 }
			$1 == "D" { deps[$2] = deps[$2] "\037" $3 }
			END {
				if (!(root in name)) exit 3
				queue[1] = name[root]; seen[name[root]]; first = 1; last = 1
				while (first <= last) {
					crate = queue[first++]; print "dir\037" dir[crate]
					n = split(deps[crate], list, "\037")
					for (i = 2; i <= n; i++) {
						print "key\037" list[i]
						if ((list[i] in dir) && !(list[i] in seen)) { seen[list[i]]; queue[++last] = list[i] }
					}
				}
			}' "$out/graph" >"$out/${half%%:*}" || unknown "${half#*:} is not a crate at ${rev:0:12}"
	done
	# Lock entries without the release's workspace version bump, and every
	# package name each half reaches on any platform. A crate's own lock edges
	# are limited to its non-dev dependencies. `host` keeps every locked edge
	# by name and version, for what build scripts and proc macros pull in.
	records "$rev" Cargo.lock | awk -F '\037' -v native="$(awk -F '\037' '$2 == "platforms/android" { print $3 }' "$out/graph")" \
		-v guest="$(awk -F '\037' '$2 == "crates/quant_app" { print $3 }' "$out/graph")" -v out="$out" '
		FNR == NR { if ($1 == "N") member[$3]; if ($1 == "D") allowed[$2 "\037" $3]; next }
		$1 ~ /^package#/ { field[$1, $2] = $3; if (!($1 in seen)) { seen[$1]; order[++n] = $1 } }
		END {
			for (i = 1; i <= n; i++) {
				p = order[i]; name = field[p, "name"]; version = field[p, "version"]; gsub(/"/, "", name); gsub(/"/, "", version)
				if (name == "" || version == "") exit 3
				again = (name in versions)
				versions[name] = again ? "" : version
			}
			for (i = 1; i <= n; i++) {
				p = order[i]; name = field[p, "name"]; version = field[p, "version"]; gsub(/"/, "", name); gsub(/"/, "", version)
				own = ((name in member) && field[p, "source"] == "")
				print "lock\037" name "\037" (own ? "" : version) "\037" field[p, "source"] "\037" field[p, "checksum"] "\037" field[p, "dependencies"] > (out "/lock")
				m = split(field[p, "dependencies"], list, "\"")
				for (j = 2; j <= m; j += 2) {
					k = split(list[j], words, " "); dep = words[1]
					locked = k > 1 ? words[2] : versions[dep]
					if (locked == "") exit 3
					print name "@" version "\037" dep "@" locked > (out "/host")
					if (!own || ((name "\037" dep) in allowed)) edges[name] = edges[name] "\037" dep
				}
			}
			reach(native, "native"); reach(guest, "guest")
		}
		function reach(root, half,   queue, done, first, last, crate, list, k, i) {
			queue[1] = root; done[root]; first = 1; last = 1
			while (first <= last) {
				crate = queue[first++]; print crate > (out "/" half "-lock")
				k = split(edges[crate], list, "\037")
				for (i = 2; i <= k; i++) if (!(list[i] in done)) { done[list[i]]; queue[++last] = list[i] }
			}
		}' "$out/graph" - || unknown "Cargo.lock at ${rev:0:12}"
}
graph "$base" "$work/base"
graph "$head" "$work/head"
records "$base" leptoskit.toml >"$work/base/app"
records "$head" leptoskit.toml >"$work/head/app"
worst() { # route...: the one that decides, unknown first
	local route best=unrelated
	for route in "$@"; do
		case $route in
		unknown) echo unknown && return ;;
		native) best=native ;;
		guest) [[ $best == native ]] || best=guest ;;
		unrelated) ;;
		*) echo unknown && return ;;
		esac
	done
	echo "$best"
}

# What the Android build compiles from the lockfile, as name@version: Cargo's
# own resolve for aarch64-linux-android with every feature, walked from the
# phone host. A build dependency or proc macro runs on the build machine, so
# from there every locked edge counts, on any platform. Cargo may download
# crate manifests to answer.
cargo_reach() { # rev out
	local rev=$1 out=$2 tree=$2/tree root
	root=$(awk -F '\037' '$2 == "platforms/android" { print $3 }' "$out/graph")
	mkdir "$tree"
	git archive "$rev" -- Cargo.toml Cargo.lock crates platforms | tar -x -C "$tree" &&
		"${CARGO:-cargo}" metadata --quiet --format-version 1 --locked --all-features \
			--filter-platform aarch64-linux-android --manifest-path "$tree/Cargo.toml" >"$out/metadata" 2>"$out/cargo-error" &&
		jq -r --arg root "$root" '
			(.packages | map({key: .id, value: "\(.name)@\(.version)"}) | from_entries) as $id |
			(.packages[] | select(.name == $root and .source == null) | "R\u001f\(.name)@\(.version)"),
			(.packages[] | select(any(.targets[].kind[]; . == "proc-macro")) | "P\u001f\(.name)@\(.version)"),
			(.resolve.nodes[] | .id as $from | .deps[] |
				"E\u001f\($id[$from])\u001f\($id[.pkg])\u001f\([.dep_kinds[] | .kind // "normal"] | unique | join(","))")
		' "$out/metadata" >"$out/resolve" &&
		awk -F '\037' '
			FNR == NR { host[$1] = host[$1] "\037" $2; next }
			$1 == "R" { root = $2 }
			$1 == "P" { macro[$2] }
			$1 == "E" && $4 ~ /normal/ { normal[$2] = normal[$2] "\037" $3 }
			$1 == "E" && $4 ~ /build/ { build[$2] = build[$2] "\037" $3 }
			function push(key, where) { if (!((key, where) in seen)) { seen[key, where]; queue[++last] = key; side[last] = where } }
			END {
				if (root == "") exit 3
				last = 0; push(root, "target")
				for (first = 1; first <= last; first++) {
					key = queue[first]; print key
					if (side[first] == "host") {
						n = split(host[key], list, "\037"); for (i = 2; i <= n; i++) push(list[i], "host")
						continue
					}
					n = split(normal[key], list, "\037"); for (i = 2; i <= n; i++) push(list[i], (list[i] in macro) ? "host" : "target")
					n = split(build[key], list, "\037"); for (i = 2; i <= n; i++) push(list[i], "host")
				}
			}' "$out/host" "$out/resolve" | sort -u >"$out/compiled"
}
in_half() { # kind value half: whether either tree's half contains it
	grep -Fxq -- "$1"$'\037'"$2" "$work/base/$3" "$work/head/$3"
}
used_by() { # dependency key
	if in_half key "$1" native; then echo native; elif in_half key "$1" guest; then echo guest; else echo unrelated; fi
}
differing() { # old new: the section<US>key of every record in only one of them
	sort "$1" >"$work/a"
	sort "$2" >"$work/b"
	comm -3 "$work/a" "$work/b" | sed 's/^\t//' | awk -F '\037' '{ print $1 "\037" $2 }' | sort -u
}
cargo_rule() { # section key
	case "$1:$2" in
	workspace.package:version) ;;
	workspace:resolver | workspace.package:edition | workspace.package:rust-version | profile*:* | patch*:* | replace:*) echo native ;;
	workspace:members | workspace:default-members | workspace:exclude | workspace.lints*:* | \
		workspace.package:license | workspace.package:repository | workspace.package:publish) echo unrelated ;;
	workspace.dependencies:*) used_by "$2" ;;
	*) echo unknown ;;
	esac
}
# Android draws `[app.icons.android]`, else `[app.icons].image`, else
# `app.icon`. Another platform's icon table never reaches it.
app_rule() { # section key
	case "$1:$2" in
	app:version) ;;
	app.icons.ios:* | app.icons.ios.*:* | app.icons.macos:* | app.icons.macos.*:* | app.icons.windows:* | \
		app.icons.windows.*:* | app.icons.linux:* | app.icons.linux.*:* | app.icons.web:* | app.icons.web.*:* | \
		app.icons.extension:* | app.icons.extension.*:*) echo unrelated ;;
	:schema_version | app:name | app:icon | app.icons*:* | app.launch_screen*:* | native*:* | codepush*:* | \
		targets.android:* | targets.android.*:*) echo native ;;
	frontends.app.lint*:*) echo unrelated ;;
	frontends.app:* | frontends.app.*:* | bundle*:*) echo guest ;;
	app:default_target | app:default_platform | app:platforms | targets.*:* | frontends.*:* | cloud*:* | db*:* | lint*:*) echo unrelated ;;
	*) echo unknown ;;
	esac
}
manifest() { # path rule
	local section key route
	records "$base" "$1" >"$work/old"
	records "$head" "$1" >"$work/new"
	differing "$work/old" "$work/new" >"$work/changes"
	while IFS=$'\037' read -r section key; do
		route=$("$2" "$section" "$key")
		[[ -z $route ]] || printf '%s\t%s [%s] %s\n' "$route" "$1" "$section" "$key"
	done <"$work/changes"
}
guest_or_unrelated() { # lock name
	if grep -Fxq -- "$1" "$work/base/guest-lock" "$work/head/guest-lock"; then echo guest; else echo unrelated; fi
}
# A changed entry no platform's edges reach from the phone host is settled
# here. One they do reach waits in `maybe`: Cargo decides it if nothing else
# makes the change native.
lockfile() {
	local side name version
	sort "$work/base/lock" >"$work/a"
	sort "$work/head/lock" >"$work/b"
	while IFS=$'\037' read -r side name version; do
		if grep -Fxq -- "$name" "$work/base/native-lock" "$work/head/native-lock"; then
			printf '%s\037%s\037%s\n' "$side" "$name" "$version" >>"$work/maybe"
		else
			printf '%s\tCargo.lock %s\n' "$(guest_or_unrelated "$name")" "$name"
		fi
	done < <(comm -3 "$work/a" "$work/b" | awk -F '\037' '{ side = sub(/^\t/, "") ? "head" : "base"; print side "\037" $2 "\037" $3 }' | sort -u)
}

# The build jobs through the signed build step, one unit per job key and per
# step: `job<US>kind<US>key<US>lines`, lines joined by RS. Names, comments and
# action version comments are dropped, so renaming a step changes nothing.
build_units() { # rev
	git show "$1:.github/workflows/android-store.yml" 2>/dev/null | awk '
		function flush() { if (kind != "") printf "%s\037%s\037%s\037%s\n", job, kind, key, text; kind = "" }
		function add(line) {
			if (line ~ /^ +uses: /) sub(/[ \t]+#.*$/, "", line)
			if (kind == "step" && line ~ /build-and-verify\.sh/) built = 1
			text = text "\036" line
		}
		/^  [^ ]/ || /^[^ ]/ {
			flush(); job = ""
			if ($0 ~ /^  build-(play|solana):$/) { job = substr($1, 1, length($1) - 1); steps = 0; built = 0 }
			next
		}
		job == "" || /^[ \t]*(#.*)?$/ { next }
		/^    [^ ]/ {
			flush(); key = $1; sub(/:.*/, "", key)
			if (key == "steps") { steps = 1; next }
			steps = 0
			if (built) { job = ""; next }
			kind = "key"; text = ""
			if (key != "name") add($0)
			next
		}
		steps && /^      - / {
			flush()
			if (built) { job = ""; next }
			kind = "step"; key = ""; text = ""; line = "        " substr($0, 9)
			if (line !~ /^        name:/) add(line)
			next
		}
		kind == "step" && /^        name:/ { next }
		kind != "" { add($0) }
		END { flush() }'
}
# The text under one step key: an inline value, or the block below it.
step_key() { # key lines
	awk -v key="$1" '
		/^        [^ ]/ { open = 0 }
		open { sub(/^ +/, ""); print; next }
		index($0, "        " key ":") == 1 {
			value = substr($0, length(key) + 10); sub(/^ +/, "", value)
			if (value ~ /^[|>][-+]?$/ || value == "") open = 1; else print value
		}' <<<"$2"
}
# A build step reaches the Android build unless it is CI only: a read-only
# check, a checkout that only shapes CI, repository scripts that reach
# nothing (the approval gates and the Monosecret and 1Password setup), or a
# verifier whose exports only code that reaches nothing reads. The toolchain,
# SDK, NDK, JDK, CLI and build steps are native, and any other step unknown.
step_role() { # rev lines build-steps
	local rev=$1 lines run keys with names name consumers script routes=()
	local check='^(cmp -s|diff -q|grep -q|test) [^;&|<>`$]+$'
	local scripts='set -[a-z]+( pipefail)?|bash scripts/[A-Za-z0-9_./-]+( ([^;&|<>`$]|\$[A-Za-z_{])*)?'
	local tools='build-and-verify\.sh|install-leptoskit-cli\.sh|rustup|cargo|sdkmanager|gradle|ANDROID_|JAVA_HOME|GITHUB_PATH|actions/setup-java|(^|[^A-Za-z0-9_-])(lk|leptoskit|ndk|cmake)([^A-Za-z0-9_-]|$)'
	lines=$(tr '\036' '\n' <<<"$2")
	run=$(step_key run "$lines")
	keys=$(awk '/^        [A-Za-z-]+:/ { key = $1; sub(/:$/, "", key); print key }' <<<"$lines")
	if [[ $run != *$'\n'* && $(sed -E 's/\$\(command -v [A-Za-z0-9_-]+\)//g' <<<"$run") =~ $check ]] &&
		! grep -Evxq 'run|if|id|env|shell|timeout-minutes|continue-on-error' <<<"$keys"; then
		echo unrelated
	elif grep -Eq -e "$tools" <<<"$lines"; then
		echo native
	elif grep -q '^        uses: actions/checkout@' <<<"$lines"; then
		# Captured first: under pipefail, grep -q stopping early can fail the pipe.
		with=$(step_key with "$lines" | sed 's/:.*//')
		if [[ -n $with ]] && grep -Evxq 'ref|fetch-depth|fetch-tags|persist-credentials' <<<"$with"; then
			echo native
		else
			echo unrelated
		fi
	elif grep -q '^        uses:' <<<"$lines" || [[ -z $run ]]; then
		echo unknown
	elif ! grep -Evxq -e "$scripts" <<<"$run"; then
		while read -r _ script _; do
			[[ $script != scripts/* ]] || routes+=("$(path_route "$script")")
		done <<<"$run"
		worst ${routes[@]+"${routes[@]}"}
	else
		names=$(grep 'GITHUB_ENV' <<<"$run" | grep -Eo '[A-Z][A-Z0-9_]*=' | tr -d '=' | sort -u || true)
		[[ -n $names ]] || routes+=(unknown)
		for name in $names; do
			consumers=$(git grep -l -w -F -e "$name" "$rev" -- . ':(exclude).github/workflows/android-store.yml' |
				sed -E 's/^[0-9a-f]+://' || true)
			[[ -n $consumers ]] || routes+=(unknown)
			! grep -qw -F -e "$name" <<<"$3" || routes+=(native)
			while IFS= read -r script; do
				[[ -z $script ]] || routes+=("$(path_route "$script")")
			done <<<"$consumers"
		done
		worst ${routes[@]+"${routes[@]}"}
	fi
}
unit_role() { # rev kind key lines build-steps
	case $2:$3 in
	key:name | key:needs | key:if | key:outputs | key:timeout-minutes | key:environment | key:permissions | \
		key:concurrency | key:continue-on-error) echo unrelated ;;
	key:runs-on | key:env | key:container | key:services | key:defaults | key:strategy) echo native ;;
	step:) step_role "$1" "$4" "$5" ;;
	*) echo unknown ;;
	esac
}
# The units that are not CI only, in order, each with its role. A unit both
# trees share stays `shared` unless every role is asked for.
build_inputs() { # rev units other-units all
	local mark job kind key lines role steps
	steps=$(awk -F '\037' '$2 == "step" && index($4, "build-and-verify.sh")' "$2")
	while IFS=$'\037' read -r mark job kind key lines; do
		if [[ $mark == shared && -z ${4:-} ]]; then
			role=shared
		else
			role=$(unit_role "$1" "$kind" "$key" "$lines" "$steps")
		fi
		[[ $role == unrelated ]] || printf '%s\037%s\037%s\037%s\037%s\n' "$role" "$job" "$kind" "$key" "$lines"
	done < <(awk 'FNR == NR { other[$0]; next } { print (($0 in other) ? "shared" : "changed") "\037" $0 }' "$3" "$2")
}
workflow_route() {
	local all='' roles
	build_units "$base" >"$work/units-base"
	build_units "$head" >"$work/units-head"
	while ! cmp -s "$work/units-base" "$work/units-head"; do
		build_inputs "$base" "$work/units-base" "$work/units-head" "$all" >"$work/inputs-base"
		build_inputs "$head" "$work/units-head" "$work/units-base" "$all" >"$work/inputs-head"
		cmp -s "$work/inputs-base" "$work/inputs-head" && break
		roles=$(comm -3 <(sort "$work/inputs-base") <(sort "$work/inputs-head") | sed 's/^\t//' | cut -d $'\037' -f1 | sort -u)
		if grep -qx unknown <<<"$roles"; then
			echo unknown
		elif grep -qx native <<<"$roles" || [[ -n $all ]]; then
			# With every role known, what is left is build steps in a new order.
			echo native
		else
			# Only shared units moved: decide with every unit's role.
			all=all
			continue
		fi
		return
	done
	echo unrelated
}

# shellcheck disable=SC2001 # a class of characters, not one string
escape() { sed 's/[][\.*^$+?(){}|]/\\&/g' <<<"$1"; }
# A file outside the crates reaches what loads it: a file or leptoskit.toml
# key that names it or one of its directories, from the root or relative to
# one. Documentation loads nothing, and a file nothing names reaches nothing.
reference_route() { # path [paths it is being resolved for...]
	local path=$1 dir rel rev section key referrer referrers rooted single='' pattern units routes=()
	local ends='($|[^A-Za-z0-9_.+@/-]|\.($|[^A-Za-z0-9_+@/-]))'
	shift
	# leptoskit.toml strings naming the path, one of its directories or a glob over it.
	while IFS=$'\037' read -r section key; do
		routes+=("$(app_rule "$section" "$key")")
	done < <(awk -F '\037' -v path="$path" 'BEGIN { q = "\047"; quoted = "\"[^\"]*\"|" q "[^" q "]*" q } {
		value = $3
		while (match(value, quoted)) {
			named = substr(value, RSTART + 1, RLENGTH - 2); value = substr(value, RSTART + RLENGTH)
			sub(/^\.\//, "", named); sub(/\/$/, "", named)
			if (named == "") continue
			glob = named; gsub(/[.+^$(){}|\\]/, "\\\\&", glob); gsub(/\*+/, ".*", glob); gsub(/\?/, ".", glob)
			if (path == named || index(path, named "/") == 1 || path ~ ("^" glob "$")) print $1 "\037" $2
		}
	}' "$work/base/app" "$work/head/app")
	referrers=$(mktemp "$work/referrers.XXXXXX")
	rooted=$(escape "$path")
	dir=$path
	while [[ $dir == */* ]]; do
		dir=${dir%/*}
		rel=${path#"$dir"/}
		if [[ $dir == */* ]]; then rooted+="|$(escape "$dir")/?"; else single=$(escape "$dir"); fi
		for rev in "$base" "$head"; do
			git grep -I -l -E -e "(^|[^A-Za-z0-9_.+@-])$(escape "$rel")$ends" "$rev" -- "$dir" || true
		done
	done >"$referrers"
	pattern="((^|[^A-Za-z0-9_.+@-])($rooted)|(^|[/\"'\`])$single/?)$ends"
	for rev in "$base" "$head"; do
		git grep -I -l -E -e "$pattern" "$rev" -- . ':(exclude)leptoskit.toml' || true
	done >>"$referrers"
	while IFS= read -r referrer; do
		[[ $referrer == "$path" || $referrer == *.md || $referrer == leptoskit.toml ]] && continue
		case $referrer in
		.github/workflows/android-store.yml)
			# Captured first: under pipefail, grep -q stopping early can fail the pipe.
			units=$({ build_units "$base" || true; build_units "$head" || true; } | tr '\036' '\n')
			if grep -Eq -e "$pattern" <<<"$units"; then
				routes+=(native)
			fi
			;;
		assets/*) [[ " $* " == *" $referrer "* ]] || routes+=("$(reference_route "$referrer" "$path" "$@")") ;;
		*) routes+=("$(path_route "$referrer")") ;;
		esac
	done < <(sed -E 's/^[0-9a-f]+://' "$referrers" | sort -u)
	worst ${routes[@]+"${routes[@]}"}
}
path_route() { # path
	local path=$1 dir rest
	if [[ $path =~ ^((crates|platforms)/[^/]+)/(.+)$ ]]; then
		dir=${BASH_REMATCH[1]}
		rest=${BASH_REMATCH[3]}
		if ! grep -Fq -- $'N\037'"$dir"$'\037' "$work/base/graph" "$work/head/graph"; then
			echo unknown
		elif [[ $dir == platforms/android ]]; then
			echo native
		elif [[ $rest =~ ^(tests|benches|examples)/ || $rest =~ ^[^/]+\.md$ ]]; then
			echo unrelated
		elif in_half dir "$dir" native; then
			echo native
		elif in_half dir "$dir" guest; then
			echo guest
		else
			echo unrelated
		fi
		return
	fi
	case $path in
	.github/workflows/android-store.yml) workflow_route ;;
	assets/app/*) worst guest "$(reference_route "$path")" ;;
	assets/*) reference_route "$path" ;;
	web/app/* | public/app/*) echo guest ;;
	rust-toolchain.toml | .cargo/* | scripts/install-leptoskit-cli.sh | scripts/store/android/build-and-verify.sh) echo native ;;
	web/landing/* | web/owner/* | public/landing/* | public/owner/* | \
		.changeset/* | .cursor/* | .github/* | .monochange/* | deploy/* | docs/* | scripts/* | tests/* | \
		.dockerignore | .gitattributes | .gitignore | AGENTS.md | CLAUDE.md | Dockerfile | build.json | \
		license | monochange.toml | package-lock.json | package.json | readme.md | rustfmt.toml) echo unrelated ;;
	*) echo unknown ;;
	esac
}

: >"$work/found"
: >"$work/maybe"
while IFS= read -r -d '' meta && IFS= read -r -d '' path; do
	read -r old_mode new_mode _ <<<"${meta#:}"
	if [[ " $old_mode $new_mode " =~ \ (120000|160000)\  ]]; then
		printf 'unknown\t%s (symlink or submodule)\n' "$path"
	else
		case $path in
		Cargo.toml) manifest Cargo.toml cargo_rule ;;
		Cargo.lock) lockfile ;;
		leptoskit.toml) manifest leptoskit.toml app_rule ;;
		*)
			route=$(path_route "$path")
			printf '%s\t%s\n' "${route:-unknown}" "$path"
			;;
		esac
	fi >>"$work/found"
done < <(git diff --no-renames --raw -z "$base" "$head")
# A link that ships with the app could follow content no rule sees.
while IFS= read -r path; do
	kind=$(path_route "$path")
	kind=${kind:-unknown}
	[[ $kind == unrelated ]] || printf 'unknown\t%s (symlink or submodule in a %s path)\n' "$path" "$kind" >>"$work/found"
done < <(git ls-tree -r "$head" | awk -F '\t' '$1 ~ /^(120000|160000) / { print $2 }')
if grep -q '^unknown' "$work/found"; then
	unknown "$(grep '^unknown' "$work/found" | cut -f2- | paste -sd ',' - | sed 's/,/, /g')"
fi
# Lock entries some platform's edges reach from the phone host. Cargo says
# whether the Android build compiles them, unless the change is native anyway.
if [[ -s $work/maybe && $cargo_native == true ]] && ! grep -q '^native' "$work/found"; then
	printf 'native\tCargo.lock %s (Android reach from the build job)\n' \
		"$(cut -d $'\037' -f2 "$work/maybe" | sort -u | paste -sd ',' - | sed 's/,/, /g')" >>"$work/found"
elif [[ -s $work/maybe ]] && ! grep -q '^native' "$work/found"; then
	for side in base head; do
		cargo_reach "${!side}" "$work/$side" || {
			reason=$(grep -m1 -v '^[[:space:]]*$' "$work/$side/cargo-error" 2>/dev/null || true)
			printf 'classify-changes: cannot classify Cargo.lock %s without Cargo'\''s Android reach at %s%s\n' \
				"$(cut -d $'\037' -f2 "$work/maybe" | sort -u | paste -sd ',' - | sed 's/,/, /g')" "${!side:0:12}" \
				"${reason:+ ($reason)}" >&2
			exit 2
		}
	done
	# A workspace member's lock entry carries no version: match its name.
	while IFS=$'\037' read -r side name version; do
		if { [[ -n $version ]] && grep -Fxq -- "$name@$version" "$work/$side/compiled"; } ||
			{ [[ -z $version ]] && grep -q -- "^$(escape "$name")@" "$work/$side/compiled"; }; then
			printf 'native\tCargo.lock %s\n' "$name"
		else
			printf '%s\tCargo.lock %s\n' "$(guest_or_unrelated "$name")" "$name"
		fi
	done <"$work/maybe" >>"$work/found"
fi
grep '^native' "$work/found" | cut -f2- | sort -u | sed 's/^/native: /' >&2 || true
route=unrelated
if grep -q '^native' "$work/found"; then
	route=native
elif grep -q '^guest' "$work/found"; then
	route=guest
fi

# quant_app's bump in one changeset, as MonoChange reads it: `major`,
# `breaking`, or `bump: major` in the object form are major. Any other
# front matter is malformed.
# shellcheck disable=SC2016
bump() { # rev path
	git show "$1:$2" 2>/dev/null | awk '
		BEGIN {
			split("major:major breaking:major minor:minor feat:minor change:minor patch:patch fix:patch refactor:patch none:none docs:none security:none test:none", pairs, " ")
			for (i in pairs) { split(pairs[i], pair, ":"); types[pair[1]] = pair[2] }
		}
		NR == 1 { if ($0 != "---") exit 3; next }
		$0 == "---" { closed = 1; exit }
		object && match($0, /^  (bump|type): [a-z]+$/) {
			split(substr($0, 3), field, ": ")
			if (field[1] in seen || !(field[2] in types)) exit 3
			seen[field[1]]; value[field[1]] = field[2]; next
		}
		!found && $0 ~ /^quant_app: [a-z]+$/ {
			found = 1; sub(/^quant_app: /, ""); if (!($0 in types)) exit 3
			value["type"] = $0; next
		}
		!found && $0 == "quant_app:" { found = 1; object = 1; next }
		{ exit 3 }
		END {
			if (!closed || !found) exit 3
			if ("bump" in value) { if (value["bump"] !~ /^(major|minor|patch|none)$/) exit 3; print value["bump"] }
			else if ("type" in value) print types[value["type"]]
			else exit 3
		}'
}
major() { # rev
	git show "$1:Cargo.toml" | awk -F '"' '/^\[workspace\.package\]$/ { p = 1; next } /^\[/ { p = 0 }
		p && /^version = "[0-9]+\.[0-9]+\.[0-9]+"$/ { split($2, v, "."); print v[1]; found = 1 } END { exit !found }'
}

if [[ $route == native && $mode == pr ]]; then
	breaking=false
	while IFS= read -r -d '' path; do
		[[ $path == *.md ]] || continue
		value=$(bump "$head" "$path") || gate "$path has malformed front matter. Use \`quant_app: major\` or \`quant_app: breaking\`."
		[[ $value != major ]] || breaking=true
	done < <(git diff --no-renames --name-only -z --diff-filter=AM "$base" "$head" -- .changeset)
	[[ $breaking == true ]] ||
		gate "native Android changes need a breaking changeset: add a .changeset/*.md whose front matter is \`quant_app: major\` or \`quant_app: breaking\`."
fi
if [[ $route == native && $mode == release ]]; then
	from=$(major "$base") || unknown 'stable workspace versions required'
	to=$(major "$head") || unknown 'stable workspace versions required'
	((to > from)) || gate 'native Android changes since the shipped release need a higher major version'
	# The version alone proves nothing. Require a prepared MonoChange release in
	# the range that consumed a major quant_app changeset.
	evidence=false
	while IFS= read -r commit; do
		while IFS= read -r -d '' record; do
			[[ $record =~ ^\.monochange/releases/[0-9a-f]+/release\.json$ ]] || gate "unexpected release record $record"
			git show "$commit:$record" | jq -e --argjson from "$from" '
				.kind == "monochange.releaseRecord" and .command == "prepare" and
				(.versions.quant_app | type == "string" and test("^[0-9]+[.][0-9]+[.][0-9]+$") and
					(split(".")[0] | tonumber) > $from) and
				(.deleted_changesets | type == "array" and all(type == "string"))' >/dev/null 2>&1 || continue
			while IFS= read -r path; do
				[[ $path =~ ^\.changeset/[A-Za-z0-9._-]+\.md$ ]] && ! git cat-file -e "$commit:$path" 2>/dev/null &&
					value=$(bump "$commit^1" "$path") && [[ $value == major ]] && evidence=true
			done < <(git show "$commit:$record" | jq -r '.deleted_changesets[]')
		done < <(git diff --no-renames --name-only -z --diff-filter=A "$commit^1" "$commit" -- .monochange/releases)
	done < <(git rev-list --first-parent "$base..$head")
	[[ $evidence == true ]] ||
		gate 'no MonoChange release since the shipped release consumed a major quant_app changeset'
fi
echo "$route"
