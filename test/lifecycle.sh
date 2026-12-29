#!/usr/bin/env bash
# Installs, upgrades and removes the test daemon on machines that really run systemd, and
# checks what happens to its services and scripts. Run test/system.sh first.
# usage: TOKEN=... test/lifecycle.sh URL
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
url=${1%/}
work=$(mktemp -d)
targets=(debian-13-amd64 fedora-45-amd64 arch-amd64)
label=packager-test=1
trap 'docker ps -aq --filter label=$label | xargs -r docker rm -f > /dev/null' EXIT

boot() { # image with systemd, booted; no access to the host's network or devices
	local target=$1 image=$2 install=$3
	printf 'FROM %s\nRUN %s\nRUN systemctl mask systemd-udevd systemd-sysctl systemd-networkd systemd-resolved getty.target\nCMD ["/lib/systemd/systemd"]\n' "$image" "$install" |
		docker build -q --label "$label" -t "packager-test-systemd:$target" - > /dev/null
	docker run -d --name "packager-test-$target" --label "$label" --cap-add SYS_ADMIN --cgroupns private \
		--security-opt writable-cgroups=true --security-opt apparmor=unconfined --tmpfs /run --tmpfs /run/lock \
		--stop-signal SIGRTMIN+3 "packager-test-systemd:$target" > /dev/null
	for _ in $(seq 60); do
		case $(docker exec "packager-test-$target" systemctl is-system-running 2> /dev/null) in running | degraded) return ;; esac
		sleep 0.5
	done
	echo "systemd did not start on $target"; docker logs "packager-test-$target" | tail -5; return 1
}
on() { docker exec -i "packager-test-$1" bash -euo pipefail -c "$2"; }
fetch() { # download the published files of both recipes and copy them into the machine
	local target=$1 dir=$work/$1/$2
	mkdir -p "$dir"
	curl -fsS "$url/api/repos" -H "Authorization: Bearer $TOKEN" |
		jq -r --arg t "$target" '.repos[] | .release as $r | .packages[] | select(.target == $t and (.recipe | startswith("pkgdemo"))) | "\($r)/\(.file)"' |
		while read -r f; do curl -fsS "$url/repo/$f" -o "$dir/$(basename "$f")"; done
	docker cp -q "$dir" "packager-test-$target:/root/$2"
}
install() {
	case $1 in
		debian-*) on "$1" "export DEBIAN_FRONTEND=noninteractive; apt-get update -qq; apt-get install -y /root/$2/*.deb" ;;
		fedora-*) on "$1" "dnf install -y /root/$2/*.rpm" ;;
		arch-*) on "$1" "pacman -Syu --noconfirm; pacman -U --noconfirm /root/$2/*.zst" ;;
	esac
}
remove() {
	case $1 in
		debian-*) on "$1" "apt-get remove -y pkgdemod" ;;
		fedora-*) on "$1" "dnf remove -y pkgdemod" ;;
		arch-*) on "$1" "pacman -R --noconfirm pkgdemod" ;;
	esac
}
state() { on "$1" 'for u in pkgdemod pkgdemod-second; do echo "$u $(systemctl is-enabled $u 2> /dev/null || true) $(systemctl is-active $u || true)"; done'; }
expect() { # target, what, wanted, got
	if [ "$3" = "$4" ]; then echo "ok      $1: $2"; else printf 'FAILED  %s: %s\n  wanted: %s\n  got:    %s\n' "$1" "$2" "${3//$'\n'/, }" "${4//$'\n'/, }"; touch "$work/failed"; fi
}

boot debian-13-amd64 debian:13 'apt-get update && apt-get install -y --no-install-recommends systemd && rm -f /usr/sbin/policy-rc.d' & # Docker's image forbids starting services
boot fedora-45-amd64 fedora:45 'dnf install -y systemd' &
boot arch-amd64 archlinux:latest 'pacman -Syu --noconfirm' &
wait
for t in "${targets[@]}"; do (fetch "$t" first; install "$t" first > "$work/$t.install.log" 2>&1 || { tail -20 "$work/$t.install.log"; touch "$work/failed"; }) & done; wait
expect debian-13-amd64 "install enables and starts" $'pkgdemod enabled active\npkgdemod-second enabled active' "$(state debian-13-amd64)"
expect fedora-45-amd64 "install enables only what asks for it" $'pkgdemod enabled inactive\npkgdemod-second disabled inactive' "$(state fedora-45-amd64)"
expect arch-amd64 "install enables only what asks for it" $'pkgdemod enabled inactive\npkgdemod-second disabled inactive' "$(state arch-amd64)"
for t in "${targets[@]}"; do
	on "$t" 'systemctl start pkgdemod; sleep 0.5'
	expect "$t" "the daemon runs as its user" "_pkgdemod" "$(on "$t" 'stat -c %U /proc/$(systemctl show -P MainPID pkgdemod)')"
	on "$t" 'systemctl show -P MainPID pkgdemod > /root/pid'
done

echo "        publishing a rebuild"
TOKEN=$TOKEN "$here/system.sh" "$url" "${targets[@]}" > "$work/rebuild.log" || { cat "$work/rebuild.log"; exit 1; }
for t in "${targets[@]}"; do (fetch "$t" second; install "$t" second > "$work/$t.upgrade.log" 2>&1 || { tail -20 "$work/$t.upgrade.log"; touch "$work/failed"; }) & done; wait
for t in "${targets[@]}"; do
	sleep 0.5
	wanted=restarted; [ "$t" != arch-amd64 ] || wanted="left running" # Arch never restarts services
	expect "$t" "upgrade: service $wanted" "$wanted active" "$(on "$t" '[ $(cat /root/pid) = $(systemctl show -P MainPID pkgdemod) ] && printf "left running " || printf "restarted "; systemctl is-active pkgdemod')"
	running=1; [ "$t" != debian-13-amd64 ] || running=2 # Debian started the second one too
	expect "$t" "the daemon is found while it runs" $running "$(on "$t" 'grep -lx pkgdemod /proc/[0-9]*/comm 2> /dev/null | wc -l')"
	remove "$t" > "$work/$t.remove.log" 2>&1 || { tail -20 "$work/$t.remove.log"; touch "$work/failed"; }
	expect "$t" "removal stops it" "" "$(on "$t" 'grep -lx pkgdemod /proc/[0-9]*/comm 2> /dev/null || true')"
	expect "$t" "scripts ran once each, in order" "pre_install post_install post_upgrade pre_remove post_remove" "$(on "$t" "cut -d' ' -f1 /var/tmp/pkgdemod.log" | paste -sd' ')"
done
echo "logs: $work"
[ ! -e "$work/failed" ]
