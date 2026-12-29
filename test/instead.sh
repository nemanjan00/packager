#!/usr/bin/env bash
# Installs a published package, then the one that stands in for it (instead_of), and checks
# that the second replaces the first and satisfies what depends on it.
# usage: test/instead.sh URL PACKAGE REPLACEMENT [RELEASE...]   e.g. ... htop htop-git
set -euo pipefail
url=${1%/} old=$2 new=$3; shift 3
logs=$(mktemp -d)
setup=$(curl -fsS "$url/api/public/setup")
releases=("$@")
[ $# -gt 0 ] || releases=(debian-13 ubuntu-24.04 fedora-45 arch)

try() {
	local release=$1 image prepare first second gone provided
	case $release in
		arch)
			image=archlinux:latest prepare='pacman-key --init; pacman -Syu --noconfirm'
			first="pacman -Syu packager/$old" second="pacman -Syu packager/$new"
			gone="! pacman -Qq | grep -qx $old" provided="pacman -T $old" ;;
		fedora-*)
			image=${release/-/:} prepare=true
			first="dnf install $old" second="dnf install --allowerasing $new"
			gone="! rpm -q $old" provided="rpm -q --whatprovides $old" ;;
		*)
			image=${release/-/:}
			prepare='export DEBIAN_FRONTEND=noninteractive; apt-get update; apt-get install -y curl ca-certificates'
			first="apt-get install $old" second="apt-get install $new"
			gone="! dpkg-query -W -f '\${db:Status-Status}' $old 2>/dev/null | grep -qx installed"
			provided="apt-get install -s -y $old | tee /dev/stderr | grep -q '^0 upgraded, 0 newly installed' || dpkg-query -W -f '\${Provides}\n' $new | grep -w $old" ;;
	esac
	cat > "$logs/$release.sh" <<-EOF
		set -exo pipefail
		sudo() { "\$@"; }
		$prepare
		$(jq -r --arg r "$release" '.repos[] | select(.release == $r) | .setup' <<< "$setup")
		(yes || true) | $first
		(yes || true) | $second
		if $gone; then echo "$old was replaced"; else echo "$old IS STILL INSTALLED"; exit 1; fi
		$provided
	EOF
	if docker run --rm --network host "$image" bash -c "$(cat "$logs/$release.sh")" > "$logs/$release.log" 2>&1; then
		echo "ok      $release: $new replaced $old and provides it"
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
