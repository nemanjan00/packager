#!/usr/bin/env bash
# Builds and publishes the test recipes on a service: a split library, then a daemon that
# links it from our own repository and uses users, services, scripts, setuid files and
# script dependencies.
# usage: TOKEN=... test/system.sh URL [TARGET...]
set -euo pipefail
here=$(cd "$(dirname "$0")" && pwd)
url=${1%/}; shift
api() { curl -fsS -X "$1" "$url/api$2" -H "Authorization: Bearer $TOKEN" -H 'Content-Type: application/json' ${3:+--data-binary "$3"}; }
targets=$(printf '%s\n' "$@" | jq -R . | jq -sc .)
for name in pkgdemo pkgdemod; do
	dir=$here/recipes/$name
	old=$(api GET "/packages/$name" 2> /dev/null | jq -r .manifest || true)
	api PUT "/packages/$name" "$(jq -n --arg base "${old:+$old$'\n'}" --rawfile text "$dir/package.yaml" '{$base, $text}')" > /dev/null
	for f in "$dir"/files/*; do
		[ ! -f "$f" ] || api PUT "/packages/$name/files/$(basename "$f")" "$(jq -n --arg content "$(base64 -w0 "$f")" '{$content}')" > /dev/null
	done
	id=$(api POST /builds "{\"package\":\"$name\",\"targets\":$targets,\"publish\":true}" | jq -r .id)
	while build=$(api GET "/builds/$id"); [[ $(jq -r .status <<< "$build") =~ ^(queued|running)$ ]]; do sleep 2; done
	jq -r '"\(.package) \(.status) \(if .published_at then "published" else "NOT PUBLISHED" end) \(.error // "")", .differences[], (.targets[] | "  \(.id) \(.status) \(if .status == "passed" then "" else .stage + ": " + (.error // "") end)")' <<< "$build"
	[ "$(jq -r '.status == "passed" and .published_at != null' <<< "$build")" = true ]
done
