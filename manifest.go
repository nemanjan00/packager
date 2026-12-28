package main

import (
	"bytes"
	"errors"
	"fmt"
	"io"
	"os"
	"regexp"
	"slices"

	"gopkg.in/yaml.v3"
)

type Manifest struct {
	Name          string   `yaml:"name"`
	Version       string   `yaml:"version"`
	Release       int      `yaml:"release"`
	Summary       string   `yaml:"summary"`
	Description   string   `yaml:"description"`
	Section       string   `yaml:"section"` // Debian archive section
	Homepage      string   `yaml:"homepage"`
	License       string   `yaml:"license"`
	Maintainer    string   `yaml:"maintainer"`
	Source        Source   `yaml:"source"`
	LicenseFiles  []string `yaml:"license_files"`
	Docs          []string `yaml:"docs"`
	BuildRequires []string `yaml:"build_requires"`
	Runtime       Runtime  `yaml:"runtime"`
	Build         Build    `yaml:"build"`
	Test          []string `yaml:"test"`
	Compare       Compare  `yaml:"compare"`
}

// Runtime lists what ELF scanning cannot see: dlopen'd libraries, commands, data.
type Runtime struct {
	Requires   []RuntimeDep `yaml:"requires"`
	Recommends []RuntimeDep `yaml:"recommends"`
	Suggests   []RuntimeDep `yaml:"suggests"`
}

type RuntimeDep struct {
	Needs OneOf  `yaml:"needs"`
	For   string `yaml:"for"` // shown to users where the format allows it
}

// OneOf is a capability, or a list of alternatives where the first one the distro has wins.
type OneOf []string

func (o *OneOf) UnmarshalYAML(n *yaml.Node) error {
	if n.Kind == yaml.ScalarNode {
		*o = OneOf{n.Value}
		return nil
	}
	return n.Decode((*[]string)(o))
}

func (r Runtime) all() []RuntimeDep { return slices.Concat(r.Requires, r.Recommends, r.Suggests) }

func (r Runtime) capabilities() []string {
	var out []string
	for _, d := range r.all() {
		out = appendNew(out, d.Needs)
	}
	return out
}

type Source struct {
	URL    string `yaml:"url"`
	SHA256 string `yaml:"sha256"`
}

type Build struct {
	System    string   `yaml:"system"` // autotools | script
	Configure []string `yaml:"configure"`
	Script    string   `yaml:"script"`
}

type Compare struct {
	EquivalentLibs [][]string `yaml:"equivalent_libs"`
	IgnoreFiles    []string   `yaml:"ignore_files"`
}

// Overrides maps target or distro -> capability -> package name.
type Overrides map[string]map[string]string

var (
	nameRe    = regexp.MustCompile(`^[a-z0-9][a-z0-9+.-]*$`)
	versionRe = regexp.MustCompile(`^[0-9][A-Za-z0-9.+~]*$`)
	sha256Re  = regexp.MustCompile(`^[0-9a-f]{64}$`)
	pkgRe     = regexp.MustCompile(`^[A-Za-z0-9][A-Za-z0-9+._-]*$`)
	capRe     = regexp.MustCompile(`^(pkgconfig|cmd|header|soname)\(([A-Za-z0-9][A-Za-z0-9+._/-]*)\)$`)
)

type Capability struct{ Kind, Name string }

func (c Capability) String() string { return c.Kind + "(" + c.Name + ")" }

func parseCapability(s string) (Capability, error) {
	m := capRe.FindStringSubmatch(s)
	if m == nil {
		return Capability{}, fmt.Errorf("bad capability %q: want pkgconfig(x), cmd(x), header(x.h) or soname(x.so.1)", s)
	}
	return Capability{m[1], m[2]}, nil
}

// parseBuildCapability rejects soname(), which names a runtime library, not something to build against.
func parseBuildCapability(s string) error {
	c, err := parseCapability(s)
	if err == nil && c.Kind == "soname" {
		err = fmt.Errorf("%s: soname() is only for runtime", s)
	}
	return err
}

func decodeStrict(path string, out any) error {
	b, err := os.ReadFile(path)
	if err != nil {
		return err
	}
	d := yaml.NewDecoder(bytes.NewReader(b))
	d.KnownFields(true)
	if err := d.Decode(out); err != nil && !errors.Is(err, io.EOF) {
		return fmt.Errorf("%s: %w", path, err)
	}
	return nil
}

func loadManifest(path string) (*Manifest, error) {
	m := &Manifest{Release: 1, Section: "misc"}
	if err := decodeStrict(path, m); err != nil {
		return nil, err
	}
	var errs []error
	check := func(ok bool, format string, a ...any) {
		if !ok {
			errs = append(errs, fmt.Errorf(format, a...))
		}
	}
	check(nameRe.MatchString(m.Name), "bad name %q", m.Name)
	check(versionRe.MatchString(m.Version), "bad version %q", m.Version)
	check(m.Release > 0, "release must be positive")
	check(m.Maintainer != "", "maintainer is required")
	check(m.Source.URL != "", "source.url is required")
	check(sha256Re.MatchString(m.Source.SHA256), "source.sha256 must be 64 hex digits")
	check(len(m.Test) > 0, "at least one test is required")
	switch m.Build.System {
	case "autotools":
		check(m.Build.Script == "", "build.script needs system: script")
	case "script":
		check(m.Build.Script != "", "build.script is required")
	default:
		check(false, "unknown build.system %q", m.Build.System)
	}
	for _, r := range m.BuildRequires {
		err := parseBuildCapability(r)
		check(err == nil, "%v", err)
	}
	for _, d := range m.Runtime.all() {
		check(len(d.Needs) > 0, "runtime dependency without needs")
	}
	for _, r := range m.Runtime.capabilities() {
		_, err := parseCapability(r)
		check(err == nil, "%v", err)
	}
	if err := errors.Join(errs...); err != nil {
		return nil, fmt.Errorf("%s: %w", path, err)
	}
	return m, nil
}

func loadOverrides(path string) (Overrides, error) {
	o := Overrides{}
	err := decodeStrict(path, &o)
	if errors.Is(err, os.ErrNotExist) {
		return o, nil
	}
	if err != nil {
		return nil, err
	}
	for scope, m := range o {
		for c, p := range m {
			if _, err := parseCapability(c); err != nil {
				return nil, fmt.Errorf("%s: %s: %w", path, scope, err)
			}
			if !pkgRe.MatchString(p) {
				return nil, fmt.Errorf("%s: %s: bad package name %q", path, scope, p)
			}
		}
	}
	return o, nil
}

func (o Overrides) lookup(t Target, c Capability) (string, bool) {
	for _, scope := range t.scopes() {
		if p, ok := o[scope][c.String()]; ok {
			return p, true
		}
	}
	return "", false
}
