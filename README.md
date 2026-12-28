# packager

One manifest in, native packages out: Debian 13, Ubuntu 24.04 and 26.04, Fedora 45 and Arch (x86_64).

    go build -o packager .
    ./packager packages/tmux/package.yaml           # build everything
    ./packager -targets arch,fedora-45 <manifest>
    ./packager -fix 3 <manifest>                    # let the agent repair the recipe

Needs Docker. `-fix` also needs the `claude` CLI, and sends it the manifest, the overrides and the end of the failing logs.

## How it works

Build deps are capabilities (`pkgconfig(x)`, `cmd(x)`, `header(x.h)`), not package names. Per target:

1. look up which package provides each capability; ambiguous or missing is an error
2. install them, then check each capability really is there
3. build as non-root with no network, using the distro's own compiler flags
4. derive runtime deps from the ELF files (`dpkg-shlibdeps`, `elfdeps`, `pacman -Qo`)
5. pack with nfpm, install in a clean distro image, run the manifest's tests

Finally the linked libraries and file lists are compared across targets, and any difference fails the run.

`overrides.yaml` holds capability-to-package fixes shared by all manifests.

## What the agent may do

Add a `build_requires` capability or an override. It has no tools, and its patch is validated before being applied.
Anything else (flags, tests, source, dropped features) is reported as needing a human.

## Not supported yet

Split packages, scripts/users/systemd units, setuid files, shared libraries for others to link against,
non-ELF runtime deps, other architectures, signing and repository metadata.
