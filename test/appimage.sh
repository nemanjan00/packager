#!/usr/bin/env bash
# Runs a published AppImage on distros it was not built on, following the commands the
# service shows, and checks that a changed file is refused.
# usage: test/appimage.sh URL PACKAGE 'COMMAND ARGS' [IMAGE...]
set -euo pipefail
url=${1%/} package=$2 args=$3; shift 3
images=("$@")
[ $# -gt 0 ] || images=(debian:12 debian:13 ubuntu:22.04 ubuntu:26.04 fedora:45 archlinux:latest opensuse/tumbleweed)
setup=$(curl -fsS "$url/api/public/setup" | jq -r '.repos[] | select(.release == "appimage") | .setup')
install=$(curl -fsS "$url/api/public/packages/$package" | jq -r '.releases[] | select(.release == "appimage") | .install')
dir=$(mktemp -d); trap 'rm -rf "$dir"' EXIT
(
	export GNUPGHOME=$dir/gnupg; mkdir -m 700 "$GNUPGHOME"; cd "$dir"
	bash -euo pipefail -c "$setup" 2> /dev/null
	bash -euo pipefail -c "$install" 2> "$dir/log" || { cat "$dir/log"; exit 1; }
	echo "ok      signature"
	cp "$package.AppImage" changed; printf x >> changed
	if curl -fsS "$url/repo/appimage/$(uname -m)/$package.AppImage.asc" | gpg --verify - changed 2> /dev/null; then echo "ACCEPTED A CHANGED FILE"; exit 1; fi
	echo "ok      a changed file is refused"
	gpgconf --kill all
)
code=0
for i in "${images[@]}"; do
	c=$(docker create --network none -e APPIMAGE_EXTRACT_AND_RUN=1 -e TERM=xterm "$i" sh -c "/$package.AppImage $args")
	docker cp -q "$dir/$package.AppImage" "$c:/$package.AppImage"
	if out=$(docker start -a "$c" 2>&1); then echo "ok      $i: $(head -1 <<< "$out")"; else echo "FAILED  $i: $out"; code=1; fi
	docker rm -f "$c" > /dev/null
done
exit $code
