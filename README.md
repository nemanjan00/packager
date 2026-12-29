# packager

One YAML manifest in, native packages and signed repositories out: Debian, Ubuntu, Fedora
and Arch, across distro releases and CPU architectures (amd64, arm64, and on Debian and Ubuntu
32-bit ARM and x86).

- **Builds** run in Docker, one container per target, with no network during the build.
- **Web UI** with live logs, reruns, publishing and an editor for the manifests.
- **Tuning harness**: a built-in LLM agent loop that reads logs and sources, edits a draft of
  the YAML, reruns builds, and saves the draft once it passes. Publishing is always up to you.
- **Repositories** for apt, dnf and pacman, signed with your key and served over HTTP.

![Build page with the state of every target and a live log](docs/screenshots/build.png)

| | |
|---|---|
| ![Public package page with install commands](docs/screenshots/catalog-package.png) | ![Tuning session: the agent's steps next to the changes it made](docs/screenshots/tuning-session.png) |
| The public page of a package | The agent repairing a recipe |
| ![Manifest editor and target picker](docs/screenshots/package.png) | ![Signed repositories with setup commands](docs/screenshots/repositories.png) |
| Editing a manifest and starting a build | The signed repositories |

## Run

    cp .env.example .env      # optional: add an LLM key for the harness
    docker compose up -d --build
    docker compose logs packager | grep token

Then open http://localhost:8080 and sign in with the token.

The container needs the Docker socket to start builds. **That socket is equivalent to root on
the host**, and anyone with the admin token can run build scripts, so keep the port private.
The public pages, `/repo/` and `/key.asc` need no token. To publish them, put an HTTPS proxy in
front, set `PACKAGER_URL`, and consider blocking `/admin` and `/api` from outside.
Building for a foreign architecture needs QEMU's binfmt handlers on the host. The service only
builds for those with `PACKAGER_EMULATE=true`.

Without Docker Compose:

    (cd web && yarn && yarn build)
    cargo run --release -- serve
    cargo run --release -- build packages/tmux/package.yaml --targets arch,fedora-45

## Manifest

See `packages/htop/package.yaml`. Build dependencies are capabilities, not package names:
`pkgconfig(x)`, `cmd(x)`, `header(x.h)`, `python(x)`, `perl(X::Y)`. For every target the build

1. looks up which package provides each capability; missing or ambiguous is an error
2. installs them and checks that each capability really is there
3. compiles as non-root, offline, with the distro's own compiler flags
4. finds runtime dependencies in the ELF files
5. packs with the distro's own tools
6. installs the package in a clean image and runs the manifest's tests, then installs it over
   the version that is published now, as an upgrade

Interpreters, Python requirements, Perl modules and the commands of shell scripts become
dependencies too; commands that a script only runs in some branch become recommendations.

Then linked libraries and file lists are compared between targets. A difference fails the
build, because it usually means a feature silently went missing somewhere.

`patches:` and `files:` add what upstream does not ship, such as fixes, desktop entries and
icons. The files live in `files/` next to the manifest, and `only:` limits one to some distros:

    patches:
      - fix-crash.patch
      - {file: old-gcc.patch, only: [debian-12]}
    files:
      - {from: app.desktop, to: /usr/share/applications/app.desktop}

`extra_sources:` pins what upstream would download while building, since builds have no network.
Each one is unpacked at `$SOURCES/<name>`:

    extra_sources:
      - {name: pffft, url: "https://example.org/pffft-1.0.tar.gz", sha256: ...}

`packages:` splits files into packages of their own, with each distro's usual names. What they
need from each other is worked out from the files:

    packages:
      - name: demo-libs
        names: {debian: libdemo1}
        summary: Demo library
        files: ["$LIBDIR/libdemo.so.*"]
      - name: demo-devel
        names: {debian: libdemo-dev}
        summary: Demo library, development files
        files: [/usr/include/*, "$LIBDIR/libdemo.so", "$LIBDIR/pkgconfig/*"]
        only: [debian, fedora]          # Arch keeps these in the main package

Daemons describe what they need, and every distro does it its own way:

    users:
      - {name: _demo, home: /var/lib/demo}
    directories:
      - {path: /var/lib/demo, owner: _demo, mode: 750}
    services:
      - {unit: demo.service}            # enable: distro (default), always or never
    permissions:
      - {path: /usr/bin/demo-helper, mode: 4755}   # unlisted setuid files fail the build
    scripts:                            # a last resort; runs as root on users' machines
      post_install: demo --init

By default Debian and Ubuntu enable and start services, Fedora follows its presets, and Arch
leaves that to the user. `scripts:` has five moments that mean the same everywhere:
`pre_install`, `post_install`, `post_upgrade`, `pre_remove` and `post_remove`.

A recipe can build on packages from your own repository. The distro's packages come first, and
yours fill in what it does not have. When one is published, the packages using it are retested.

`runtime:` lists what scanning cannot see, such as libraries opened with `dlopen`.
`overrides.yaml` maps a capability to a package where lookup is ambiguous or wrong.

## Importing from Arch and the AUR

An import in the UI starts the agent, which begins with a mechanical translation of the PKGBUILD
and then turns it into a proper recipe that passes on every distro. The translation alone:

    packager import dsd-neo             # writes packages/dsd-neo/package.yaml

It pins the sources, brings patches along, runs the PKGBUILD's own build steps, and looks up what
each Arch dependency contains, so that `rtl-sdr` becomes `pkgconfig(librtlsdr)` and works on
every distro. If a dependency is in no distro either, as often in the AUR, the agent has it imported by a
second agent and builds against the result before anything is published. You look at all the
recipes and publish them together, in the right order, with **Publish all**. At most eight
packages are imported this way.

In the translation, `# TODO` comments say what is left; the test is always left, and fails until
someone writes it. Nothing from the PKGBUILD runs outside the build's sandbox.

## Recipes in git

Manifests, their files and the overrides live in a git repository that the service keeps.
Every save is a commit by the web UI or the agent, and every build records its commit.

    git clone http://localhost:8080/recipes.git      # any user name, the token as password
    git push                                         # shows up in the UI at once

Set `PACKAGER_PUBLIC_RECIPES=true` to let anyone clone. Pushing always needs the token.

![History of a package, with the changes of each commit](docs/screenshots/history.png)

Tests can look at `$EMULATED`, which is 1 when the target runs under QEMU: things like setuid
programs and tracing do not work there.

## Distros

Everything distro-specific is in `builders.yaml`. Builders inherit, so a new release is one
word and a derived distro a few lines:

    ubuntu:
      inherit: debian
      image: ubuntu:{release}
      suffix: ~ubuntu{release}
      releases: ["24.04", "26.04"]

## Package names across distros

The service remembers what every distro calls the same thing, from each build that passed and
each lookup. The table is searchable in the UI, and the agent uses it to translate the names in
imported recipes. Builds never rely on it: they always ask the distro's current index.

![The same capability and its package in each distro](docs/screenshots/names.png)

## Tuning harness

The loop is part of this program and talks to any OpenAI-compatible API:

| Variable | Default |
|---|---|
| `PACKAGER_LLM_KEY` | none, the harness is off |
| `PACKAGER_LLM_URL` | `https://api.kimi.ai/coding/v1` |
| `PACKAGER_LLM_MODEL` | `k3.2-flash` |

It sends the model the manifest, overrides, and the logs and source files it asks for. The
agent edits a draft, and can save it only after exactly that draft passed on every native
target. Otherwise you decide whether to apply it. The review screen points out edits to
tests, sources, build steps, patches and comparison rules, and to overrides that other
packages share.
Check your provider's terms before
offering this to others: Kimi's coding plan is for personal, interactive use.

## Web pages

`web/routes.json` describes every page once: path, title, description and the API calls that
fill it. The browser router and the server both read it. The server answers a page request with
the title, meta tags, a plain HTML version and the data already in place, so search engines see
content and the app starts without extra requests. Public pages show only what is published.

## Dependencies

Every repository page has a dependency tree, from packages down to what they need or the other
way round: which packages use a library, and so have to be rebuilt when it changes.

![Which packages of a repository use each library](docs/screenshots/dependencies.png)

## Development

    cargo test && cargo clippy
    (cd web && yarn lint && yarn test && yarn watch)       # UI on :5173, API from :8080
    packager build test/recipes/scripts/package.yaml       # finds what shell scripts need
    packager build test/recipes/sandbox/package.yaml       # packages get no network, anywhere
    test/instead.sh http://127.0.0.1:8080 htop htop-git    # one package replaces another
    test/appimage.sh http://127.0.0.1:8080 htop --version  # on distros it was not built on
    test/repos.sh http://127.0.0.1:8080 htop               # installs with apt, dnf and pacman,
                                                           # and checks tampering is refused
    TOKEN=... test/system.sh http://127.0.0.1:8080 debian-13-amd64 fedora-45-amd64 arch-amd64
                                                           # split packages, users, services, scripts
    TOKEN=... test/lifecycle.sh http://127.0.0.1:8080      # install, upgrade, remove under systemd
    (cd web && PACKAGER_TOKEN=... yarn screenshots http://127.0.0.1:8080)

The two system tests publish demo packages, so run them on a service made for testing.

The UI uses [qrp](https://github.com/nemanjan00/qrp) and
[qrp-shadcdn](https://github.com/nemanjan00/qrp-shadcdn).

## AppImage

`bundle: {}` in a recipe also makes an AppImage: one file that runs on any distro with glibc
2.35 or newer. The libraries go inside, also those the recipe recommends because the program
loads them with `dlopen()`. What has to match the host stays outside: glibc, libstdc++,
graphics drivers, X11, sound and fonts. `command:` names the program to start if it is not
called like the package.

It is for programs. Services, users and setuid files need a real package, and a program that
looks for its files in a fixed place such as `/usr/share/x` does not find them in an AppImage.

## Updates

Once a day the service looks for new upstream versions. GitHub sources work by themselves;
others name a page and a pattern under `update:`. One click on **Update** moves the recipe to
the new version and builds it, also as an upgrade of what is published. If that passes, it is
saved and published. If it breaks, the agent gets the logs, reads what changed upstream and
repairs the recipe. If it had to change anything risky, such as build steps, tests, scripts or
the source, it stops there: you see what changed, and **Apply and publish** finishes the job.
The same goes for every change it makes to a recipe with `nightly: true`.

If upstream signs its releases, name the signature and the key, a file next to the recipe:

    source:
      url: https://ftp.gnu.org/gnu/hello/hello-2.12.1.tar.gz
      sha256: ...
      signature: https://ftp.gnu.org/gnu/hello/hello-2.12.1.tar.gz.sig
      signed_by: gnu-keyring.gpg

Recipes can also follow development, like the AUR's `-git` packages:

    name: htop-git                      # no version: it becomes 3.5.3.r45.gabc1234
    source: {git: "https://github.com/htop-dev/htop", branch: main, nightly: true}
    instead_of: [htop]                  # provides htop and cannot be installed next to it

Every target of a build uses the same commit. With `nightly: true` the service builds and
publishes by itself whenever the branch has moved, without the agent.

`PACKAGER_AUTO_UPDATE=true` starts updates without the click, three days after a version was
first seen (`PACKAGER_UPDATE_DELAY_DAYS`), so that a hijacked release can be noticed. The agent then works unattended,
which not every LLM plan allows; Kimi's coding plan does not.

## MCP

The service is also an MCP server, at `/mcp`, with the admin token as a bearer token. An agent
you already use can then do what the built-in one does, with the same tools and the same
rule that only a draft proven on every native target can be saved. No LLM key is needed for that.

    claude mcp add --transport http packager http://127.0.0.1:8080/mcp \
      --header "Authorization: Bearer $(cat data/token)"

Then ask it to "package ripgrep for all distros". Its work shows up under Tuning like any other
session. Unlike the built-in agent, an MCP client can also publish; those tools are marked as
destructive, so that clients can ask you first.

## Keeping packages working

Published packages are reinstalled and retested daily against the current distros. If one
stops working, for example after a library's soname changed, it is rebuilt with a higher
package release and published when it passes.

## Data and backups

All state is in the data directory (`/data` in the container). **Back up `keys/private.asc`**:
without it every user has to trust a new key.

## Limits

None of these is about a kind of package: split packages, install scripts, users, services,
setuid files, dependencies of scripts, 32-bit targets and building on your own packages all work.

- Builds have no network, so Go, Rust and similar projects only build if their release contains
  the dependencies. Git sources are fetched over https, without submodules.
- Programs named only while a script runs, such as `$(pick_editor)`, and modules of languages
  other than Python and Perl have to be listed under `runtime:`. The build log says which names
  in shell scripts no package has.
- Targets exist where the distro publishes images: Arch only for amd64, Fedora not for 32-bit.
  ARM on an amd64 machine needs QEMU and is slow, so the service leaves it out unless
  `PACKAGER_EMULATE=true`. ARM packages that are already published stay, but are not updated.
- apt refuses repository metadata after two weeks, and the service signs it again every three
  days. dnf and pacman have no such check, so for them an attacker who can change the traffic
  could keep serving an old, still signed state. HTTPS prevents that.
- The expiry of an upstream signing key is not checked.
