package main

import "strings"

// Target is one distro release. Everything format-specific lives in Family.
type Target struct {
	ID, Distro, Image, ReleaseSuffix string
	Family                           *Family
}

type Family struct {
	Format  string // nfpm packager name
	Ext     string
	Base    string // Dockerfile body for the toolchain image
	Install string // installs "$@" from the repos
	Resolve string // prints "<capability>\t<package>" lines for "$@"
	Env     string // sets compiler flags and LIBDIR
	Scan    string // prints runtime deps, one per line, for ELF files "$@"
	Test    string // installs the package file "$1" in a clean image
}

var deb = &Family{
	Format: "deb", Ext: ".deb",
	Base: `ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends build-essential dpkg-dev pkgconf file ca-certificates apt-file && apt-file update
`,
	Install: `apt-get install -y --no-install-recommends "$@"`,
	Resolve: `
arch=$(dpkg-architecture -qDEB_HOST_MULTIARCH)
for cap; do
  n=${cap#*(}; n=${n%)}; q=$(printf %s "$n" | sed 's/[.+]/\\&/g')
  case $cap in
    pkgconfig*) s="/pkgconfig/$n.pc"; re="/usr/(lib|lib/$arch|share)/pkgconfig/$q\.pc";;
    cmd*) s="bin/$n"; re="(/usr)?/s?bin/$q";;
    header*) s="$n"; re="/usr/include/($arch/)?$q";;
  esac
  apt-file search "$s" | grep -E "^[^:]+: $re\$" | cut -d: -f1 | sort -u | sed "s|^|$cap\t|" || true
done`,
	Env: `eval "$(dpkg-buildflags --export=sh)"
export LIBDIR=/usr/lib/$(dpkg-architecture -qDEB_HOST_MULTIARCH)`,
	Scan: `mkdir -p /tmp/scan/debian && cd /tmp/scan
printf 'Source: x\n\nPackage: x\nArchitecture: any\n' > debian/control
out=$(dpkg-shlibdeps -O "$@")
printf '%s\n' "$out" | sed -n 's/^shlibs:Depends=//p' | sed 's/, /\n/g'`,
	Test: `export DEBIAN_FRONTEND=noninteractive
apt-get update -qq && apt-get install -y --no-install-recommends "$1"`,
}

var rpm = &Family{
	Format: "rpm", Ext: ".rpm",
	Base: `RUN dnf install -y --setopt=install_weak_deps=False gcc gcc-c++ make pkgconf-pkg-config redhat-rpm-config annobin-plugin-gcc rpm-build file diffutils findutils tar gzip xz bzip2 patch
`,
	Install: `dnf install -y --setopt=install_weak_deps=False "$@"`,
	Resolve: `
for cap; do
  n=${cap#*(}; n=${n%)}
  case $cap in
    pkgconfig*) p=$cap;;
    cmd*) p=/usr/bin/$n;;
    header*) p=/usr/include/$n;;
  esac
  dnf -q repoquery --setopt=optional_metadata_types=filelists --latest-limit=1 --arch="$(uname -m),noarch" --qf '%{name}\n' --whatprovides "$p" | sort -u | sed "/^\$/d;s|^|$cap\t|"
done`,
	Env: `export RPM_ARCH=$(uname -m) RPM_PACKAGE_NAME=$NAME RPM_PACKAGE_VERSION=$VERSION RPM_PACKAGE_RELEASE=$RELEASE
export CFLAGS="$(rpm -E '%{build_cflags}')" CXXFLAGS="$(rpm -E '%{build_cxxflags}')" LDFLAGS="$(rpm -E '%{build_ldflags}')"
export LIBDIR=$(rpm -E '%{_libdir}')`,
	Scan: `for f; do /usr/lib/rpm/elfdeps --requires "$f"; done | sort -u`,
	Test: `dnf install -y --setopt=install_weak_deps=False "$1"`,
}

var arch = &Family{
	Format: "archlinux", Ext: ".pkg.tar.zst",
	Base: `RUN pacman -Syu --noconfirm --needed base-devel && pacman -Fy
`,
	Install: `pacman -S --noconfirm --needed "$@"`,
	Resolve: `
for cap; do
  n=${cap#*(}; n=${n%)}; q=$(printf %s "$n" | sed 's/[.+]/\\&/g')
  case $cap in
    pkgconfig*) re="^usr/(lib|share)/pkgconfig/$q\.pc\$";;
    cmd*) re="^usr/bin/$q\$";;
    header*) re="^usr/include/$q\$";;
  esac
  { pacman -Fxq "$re" || true; } | sed 's|.*/||' | sort -u | sed "s|^|$cap\t|"
done`,
	Env: `. /etc/makepkg.conf
export CFLAGS CXXFLAGS LDFLAGS LIBDIR=/usr/lib`,
	Scan: `for f; do
  ldd "$f" > /tmp/ldd
  if grep 'not found' /tmp/ldd >&2; then exit 1; fi
  readelf -d "$f" | sed -n 's/.*(NEEDED).*\[\(.*\)\]/\1/p' | while read -r so; do
    p=$(awk -v s="$so" '$1==s && $2=="=>" {print $3}' /tmp/ldd)
    [ -n "$p" ] || p=/usr/lib/$so
    pacman -Qqo "$(realpath "$p")"
  done
done | sort -u`,
	Test: `pacman -Syu --noconfirm && pacman -U --noconfirm "$1"`,
}

var targets = []Target{
	{"debian-13", "debian", "debian:13", "~deb13", deb},
	{"ubuntu-24.04", "ubuntu", "ubuntu:24.04", "~ubuntu24.04", deb},
	{"ubuntu-26.04", "ubuntu", "ubuntu:26.04", "~ubuntu26.04", deb},
	{"fedora-45", "fedora", "fedora:45", ".fc45", rpm},
	{"arch", "arch", "archlinux:latest", "", arch},
}

func targetIDs() string {
	var ids []string
	for _, t := range targets {
		ids = append(ids, t.ID)
	}
	return strings.Join(ids, ", ")
}
