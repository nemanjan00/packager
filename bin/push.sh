#!/usr/bin/env bash
# Pushes the current branch, unless any value from .env appears in what would be pushed.
set -euo pipefail
cd "$(dirname "$0")/.."
if [ -f .env ]; then
	while IFS='=' read -r name value; do
		[ "${#value}" -ge 12 ] || continue
		if git log --branches --not --remotes -p | grep -qF -- "$value"; then
			echo "refusing to push: the value of $name is in the commits" >&2
			exit 1
		fi
	done < <(grep -v '^#' .env)
fi
git push -u origin HEAD
