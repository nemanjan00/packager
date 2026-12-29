# Plan and handoff

Goal: a package builder system. One YAML manifest per package, built in Docker for
many distros, releases and CPU architectures, with a web UI, live build logs, an LLM
harness that tunes the YAML and reruns builds, signing, and an HTTP server for the
apt/dnf/pacman repos. The whole thing also runs in Docker.

## Status
Everything in the goal exists and was tested end to end: builds, web UI, live logs, tuning
harness, signing, apt/dnf/pacman repositories, Docker image. See README.md.
The program is **Rust** (`src/`) with the UI in `web/` (qrp, qrp-shadcdn). The first prototype
was Go; the owner dislikes Go, so do not bring it back.
Commit and push at every working milestone with `bin/push.sh` (it refuses to push secrets).

Tested: htop, tmux and jq on 7 amd64 releases, installed from the served repositories with
signature checks on (`test/repos.sh`); jq was imported by the agent from its name alone.
jq also passed on Debian 13 and Fedora 45 arm64 (QEMU) and is published for both. The arm64
packages were tested in clean images at build time, not installed from the served repository.

The limits the README once listed are gone: services, users, directories, install scripts,
setuid files, split packages, script dependencies, 32-bit targets and building on our own
packages. `test/recipes/` holds two demo recipes that use all of it.

They pass on all 13 targets (`test/system.sh`), emulated ones included, and behave under a real
systemd on Debian 13, Fedora 45 and Arch (`test/lifecycle.sh`). QEMU here ignores setuid bits
(binfmt without the C flag), so tests can skip such checks with `$EMULATED`.

Commands of shell scripts (`src/shell.rs`): a real parser in a child process, because scripts are
untrusted. What always runs is required, what runs in some branch is recommended, and functions
count as their callers do. For `pass`, with nothing listed by hand, that gives practically the
dependencies Debian maintains by hand; it works on 7 releases (needs `cmd(gpg)`: gnupg on Debian).

Updates (`src/updates.rs`): htop 3.4.1 with two configure flags that upstream has since removed
was updated to 3.5.3. The plain version bump failed, the agent found the removal in the
ChangeLog, dropped the flags, and the result was published for 7 releases.

Git sources (`src/vcs.rs`), like `-git` in the AUR: htop-git was published for 7 releases,
replaces htop from the signed repositories (`test/instead.sh`), and a nightly build started by
itself when the branch was ahead of what was published.

MCP (`src/mcp.rs`): the official SDK client packaged and published `tree` with it.

AppImage (`appimage` in builders.yaml): built on Ubuntu 22.04; htop runs on Debian, Ubuntu,
Fedora, Arch and openSUSE (`test/appimage.sh`).

Security review of 2026-12-29, all fixed:
- Installing and testing a package runs its code as root, so it happens without a network. A
  first container downloads the dependencies (`download` in builders.yaml) and is kept as an
  image; everything after runs offline. `test/recipes/sandbox` tries to get out.
- The agent cannot save what would be published unseen: `Session::held` compares with what a
  person last accepted, or with the plain version bump.
- Automatic updates wait three days; upstream signatures can be required.
- Memory and process limits per container; apt metadata expires.

Imports (`src/pkgbuild.rs`): a mechanical translation of .SRCINFO and the PKGBUILD, then the agent.
Dependencies are translated by what the Arch package contains (`capabilities` in builders.yaml).
Given only the name dsd-neo, the agent noticed that no distro has mbelib-neo, had it imported by a
second agent (`import_dependency`), and built on it before either was published. Both were
published with one click for 7 releases, install with apt, dnf and pacman, and decode a real P25
recording on Debian 13, Fedora 45 and Arch. It took 40 minutes and 4.5 million tokens.
`extra_sources` exists because of it: upstream downloads pinned libraries while building.

The service does not build for emulated CPUs unless `PACKAGER_EMULATE` is set (owner's decision:
too slow). Published ARM packages stay in the repositories, but are not updated.

## Ideas, not started
- Vendoring for Go, Rust and others: a step that downloads the dependencies named in the
  project's lock file, with their hashes, before the offline build. Likely the first wall when
  importing more packages.
- Submodules for git sources.
- Import 20 varied packages and count how many need a person: the number that decides whether
  this is a product.
- Native arm64 builder through a second Docker host.
- Rebuild when a build dependency changes, not only when a published package breaks.

## Decisions for the service
- **One binary**, subcommands `build` (today's CLI) and `serve`. State is plain
  files under a data dir (`recipes/` as a git repository, `builds/<id>/`, `repo/`, `keys/`, `sessions/`).
- **No bind mounts for builds**: use `docker create` + `docker cp` + `docker start -a`.
  The service then works from inside a container, and with remote Docker hosts
  (native arm64 later).
- **Logs**: one file per build and target with stage headers, streamed to the UI by SSE.
- **Rebuild numbers** per target, so an upgrade is always visible: deb `+bN`, rpm `.N`.
  pacman gets a higher integer pkgrel instead.
- **Publishing** only when every selected target passed and the comparison is clean.
  Metadata is made by an `index` script per builder (apt-ftparchive, createrepo_c,
  repo-add) and swapped in atomically.
- **Signing**: one OpenPGP key generated on first start, kept 0600 in the data dir.
  Sign rpm packages (`rpm` crate), InRelease/Release.gpg, repomd.xml.asc, Arch .sig files.
  Test by installing from the served repo with signature checks ON.
- **Auth**: admin token -> HttpOnly SameSite=Strict cookie. `/repo` and the public key
  are open. Listen on 127.0.0.1 by default. Docker socket access equals root on the host.
- **Rebuild trigger**: rerun the install test of published packages against live
  indexes daily; rebuild on failure.
- **Arch deps**: use `libfoo.so=N-64` when the providing package declares it.

## LLM harness
- Our own tool loop, no Claude CLI, against an OpenAI-compatible or Anthropic-compatible API.
  Tools: read/write draft manifest and overrides, find package for a capability,
  list and read source files, start build, wait for build, read/grep logs.
- The agent edits a DRAFT. It may save it only after exactly that draft passed on every
  native target; otherwise a person applies it. Publishing takes a person, who may give
  that consent up front: by clicking Update, with `nightly: true` or with PACKAGER_AUTO_UPDATE. Changes
  to tests, source or comparison rules are highlighted. Logs and imported recipes are untrusted data.
- Provider: Kimi Code. Base URL `https://api.kimi.ai/coding/v1` (OpenAI protocol) or
  `https://api.kimi.ai/coding/` (Anthropic protocol), model `k3.2-flash` or `k3.1-pro`.
  Key is in `.env` as PACKAGER_LLM_KEY (gitignored). Tool calls work.
- Kimi's guidelines: personal interactive use only, no unattended automation, no
  reselling, no spoofed client identity. So a person starts every session, the
  User-Agent is honest, and a hosted product needs a Kimi Platform (or other) key.

## Web UI
- qrp + qrp-shadcdn (NOT React). Vite + Tailwind v4 in `web/`, built files embedded in the binary.
- Styled after Linear, following ~/meat-proxy/docs/stylebook.md: navy palette, Inter and
  JetBrains Mono, 13px text, 36px rows, 44px header with breadcrumbs, status circles, a
  properties panel on the right, Ctrl+K. Tokens are in `web/src/style.css`. No cards for lists.
- Load `/implement-js` first: tabs, double quotes, Promise chains instead of async/await.
- Also read qrp's docs/SHARP-EDGES.md and docs/RECIPES.md in /home/nemanjan00/qrp/qrp.
