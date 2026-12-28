# Plan and handoff

Goal: a package builder system. One YAML manifest per package, built in Docker for
many distros, releases and CPU architectures, with a web UI, live build logs, an LLM
harness that tunes the YAML and reruns builds, signing, and an HTTP server for the
apt/dnf/pacman repos. The whole thing also runs in Docker.

## Done
- Build pipeline CLI (`pipeline.go`, `manifest.go`, `compare.go`), see README.
- `builders.yaml`: builders that inherit (ubuntu -> debian -> deb), loaded by `target.go`.
- `packages/tmux`, `packages/htop`. Both passed on the 5 original amd64 targets.
- Commit e46ffb5 holds the first prototype. htop, `runtime:` deps, builders.yaml and
  the arch matrix are NOT committed yet.

## Open right now
- Full htop matrix: 11 of 13 passed. debian-12 (both arches) failed on an ambiguous
  soname(libsystemd.so.0); an override was added. debian-12-amd64 was rechecked after
  that, debian-12-arm64 and the 13-way comparison were not.
- Then commit the uncommitted work and start on `serve`.

## Decisions for the service
- **One Go binary**, subcommands `build` (today's CLI) and `serve`. State is plain
  files under a data dir (`packages/`, `overrides.yaml`, `builds/<id>/`, `repo/`, `keys/`).
- **No bind mounts for builds**: use `docker create` + `docker cp` + `docker start -a`.
  The service then works from inside a container, and with remote Docker hosts
  (native arm64 later).
- **Logs**: one file per build and target with stage headers, streamed to the UI by SSE.
- **Rebuild numbers** per target, so an upgrade is always visible: deb `+bN`, rpm `.N`.
  nfpm only accepts an integer pkgrel for Arch, so there use max(release, published + 1).
- **Publishing** only when every selected target passed and the comparison is clean.
  Metadata is made by an `index` script per builder (apt-ftparchive, createrepo_c,
  repo-add) and swapped in atomically.
- **Signing**: one OpenPGP key generated on first start, kept 0600 in the data dir.
  Sign rpm packages (nfpm), InRelease/Release.gpg, repomd.xml.asc, Arch .sig files.
  Test by installing from the served repo with signature checks ON.
- **Auth**: admin token -> HttpOnly SameSite=Strict cookie. `/repo` and the public key
  are open. Listen on 127.0.0.1 by default. Docker socket access equals root on the host.
- **Rebuild trigger**: rerun the install test of published packages against live
  indexes daily; rebuild on failure.
- **Arch deps**: use `libfoo.so=N-64` when the providing package declares it.

## LLM harness
- Our own tool loop in Go, against an OpenAI-compatible or Anthropic-compatible API.
  Tools: read/write draft manifest and overrides, find package for a capability,
  list and read source files, start build, wait for build, read/grep logs.
- The agent edits a DRAFT. A person reviews the diff and applies it. Changes to tests,
  source or comparison rules are highlighted. Logs and imported recipes are untrusted data.
- This replaces `fix.go`.
- Provider: Kimi Code. Base URL `https://api.kimi.ai/coding/v1` (OpenAI protocol) or
  `https://api.kimi.ai/coding/` (Anthropic protocol), model `k3.2-flash` or `k3.1-pro`.
  Key is in `.env` as PACKAGER_LLM_KEY (gitignored). Not tested yet.
- Kimi's guidelines: personal interactive use only, no unattended automation, no
  reselling, no spoofed client identity. So a person starts every session, the
  User-Agent is honest, and a hosted product needs a Kimi Platform (or other) key.

## Web UI
- qrp + qrp-shadcdn (NOT React). Vite + Tailwind v4 in `web/`, built files embedded in Go.
- Load `/implement-js` first: tabs, double quotes, Promise chains instead of async/await,
  no `const { x } = require()`. Browser code has to use ES modules.
- Also read qrp's docs/SHARP-EDGES.md and docs/RECIPES.md in /home/nemanjan00/qrp/qrp.
- Pages: packages, package detail (YAML editor, builds, published), build detail
  (target matrix, live log, rerun failed, publish), tuning session (transcript, diff,
  apply), repos (setup instructions, key), login.
