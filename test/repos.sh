#!/usr/bin/env bash
# Installs a published package in clean containers, following the setup commands the
# service shows to users. Then serves the same repositories with changed metadata and
# checks that every package manager refuses them.
# usage: test/repos.sh URL PACKAGE [RELEASE...]     MAINTAINER=... if not the default
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
url=${1%/} package=$2; shift 2
maintainer=${MAINTAINER:-packager@localhost}
logs=$(mktemp -d)
port=$((20000 + RANDOM % 20000)) evil="http://127.0.0.1:$port"
python3 "$here/tamper.py" "$port" "$url" & proxy=$!
trap 'kill $proxy' EXIT
setup=$(curl -fsS "$url/api/public/setup")
info=$(curl -fsS "$url/api/public/packages/$package")
releases=("$@")
[ $# -gt 0 ] || mapfile -t releases < <(jq -r '.releases[].release' <<< "$info")

try() {
	local release=$1 image prepare config origin forget refresh
	case $release in
		arch)
			image=archlinux:latest config=/etc/pacman.conf
			prepare='pacman-key --init; pacman -Syu --noconfirm'
			origin="LC_ALL=C pacman -Qi $package | grep ^Packager"
			forget='rm -f /var/lib/pacman/sync/packager*' refresh='pacman -Sy' ;; # only to read the metadata
		fedora-*)
			image=${release/-/:} config=/etc/yum.repos.d/packager.repo prepare=true
			origin="rpm -q --qf '%{packager}\n' $package"
			forget='rm -rf /var/cache/libdnf5' refresh="dnf -q repoquery --repo=packager $package | grep ." ;; # dnf skips a bad repository
		*)
			image=${release/-/:} config=/etc/apt/sources.list.d/packager.list
			prepare='export DEBIAN_FRONTEND=noninteractive; apt-get update; apt-get install -y curl ca-certificates'
			origin="dpkg-query -W -f '\${Maintainer}\n' $package"
			forget='rm -rf /var/lib/apt/lists/*127.0.0.1*' refresh='apt-get update -o APT::Update::Error-Mode=any' ;;
	esac
	local commands install
	commands=$(jq -r --arg r "$release" '.repos[] | select(.release == $r) | .setup' <<< "$setup")
	install=$(jq -r --arg r "$release" '.releases[] | select(.release == $r) | .install' <<< "$info")
	# "yes" stands in for the person who confirms the key and the install.
	cat > "$logs/$release.sh" <<-EOF
		set -eo pipefail
		sudo() { "\$@"; }
		$prepare
		$commands
		(yes || true) | $install
		$origin | tee /dev/stderr | grep -qF '$maintainer' || { echo 'NOT INSTALLED FROM OUR REPOSITORY'; exit 1; }
		sed -i 's|$url|$evil|g' $config
		$forget
		echo '--- now with tampered metadata'
		if (yes || true) | $refresh; then echo 'ACCEPTED TAMPERED METADATA'; exit 1; fi
		echo refused
	EOF
	if docker run --rm --network host "$image" bash -c "$(cat "$logs/$release.sh")" > "$logs/$release.log" 2>&1; then
		echo "ok      $release: installed from our repository, tampering refused"
	else
		echo "FAILED  $release, see $logs/$release.log"
		tail -25 "$logs/$release.log"
		return 1
	fi
}

pids=() code=0
for r in "${releases[@]}"; do try "$r" & pids+=($!); done
for p in "${pids[@]}"; do wait "$p" || code=1; done
exit $code
