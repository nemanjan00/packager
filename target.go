package main

import (
	"bytes"
	"context"
	_ "embed"
	"encoding/json"
	"errors"
	"fmt"
	"os"
	"os/exec"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"time"

	"gopkg.in/yaml.v3"
)

//go:embed builders.yaml
var defaultBuilders []byte

// Builder is one entry of builders.yaml after inheritance is applied.
type Builder struct {
	Inherit  string   `yaml:"inherit"`
	Image    string   `yaml:"image"`
	Suffix   string   `yaml:"suffix"`
	Releases []string `yaml:"releases"`
	Arches   []string `yaml:"arches"`

	Format          string `yaml:"format"`
	LicenseDir      string `yaml:"license_dir"`
	OptionalReasons bool   `yaml:"optional_reasons"`
	LongDescription bool   `yaml:"long_description"`
	Base            string `yaml:"base"`
	Install         string `yaml:"install"`
	Resolve         string `yaml:"resolve"`
	Env             string `yaml:"env"`
	Scan            string `yaml:"scan"`
	Test            string `yaml:"test"`
}

// Target is one cell of the matrix: distro, release and CPU architecture.
type Target struct {
	ID      string // debian-13-amd64
	Release string // debian-13, or just the distro when rolling
	Distro  string
	Arch    string // Go/Docker name: amd64, arm64
	Image   string
	Suffix  string
	Parents []string // builders it inherits from, nearest first
	Builder *Builder
}

// names select this target on the command line.
func (t Target) names() []string { return []string{t.ID, t.Release, t.Distro} }

// scopes are where its overrides come from, most specific first.
func (t Target) scopes() []string { return append(t.names(), t.Parents...) }

var tokenRe = regexp.MustCompile(`^[a-z0-9][a-z0-9.]*$`)

func loadBuilders(path string) ([]Target, error) {
	b := defaultBuilders
	if path != "" {
		var err error
		if b, err = os.ReadFile(path); err != nil {
			return nil, err
		}
	}
	var raw map[string]yaml.Node
	if err := yaml.Unmarshal(b, &raw); err != nil {
		return nil, fmt.Errorf("builders: %w", err)
	}
	var ts []Target
	var errs []error
	for name := range raw {
		dist, parents, err := inherit(raw, name, nil)
		if err != nil {
			errs = append(errs, fmt.Errorf("builders: %s: %w", name, err))
			continue
		}
		if dist.Image == "" {
			continue // abstract
		}
		for field, v := range map[string]string{"format": dist.Format, "license_dir": dist.LicenseDir, "base": dist.Base,
			"install": dist.Install, "resolve": dist.Resolve, "env": dist.Env, "scan": dist.Scan, "test": dist.Test} {
			if v == "" {
				errs = append(errs, fmt.Errorf("builders: %s: %s is missing", name, field))
			}
		}
		if len(dist.Arches) == 0 {
			errs = append(errs, fmt.Errorf("builders: %s: arches is missing", name))
		}
		releases := dist.Releases
		if len(releases) == 0 {
			releases = []string{""}
		}
		for _, r := range releases {
			rel := name
			if r != "" {
				rel += "-" + r
			}
			for _, a := range dist.Arches {
				if !tokenRe.MatchString(name) || !tokenRe.MatchString(a) || r != "" && !tokenRe.MatchString(r) {
					errs = append(errs, fmt.Errorf("builders: bad name in %s %s %s", name, r, a))
				}
				ts = append(ts, Target{ID: rel + "-" + a, Release: rel, Distro: name, Arch: a, Parents: parents, Builder: dist,
					Image: strings.ReplaceAll(dist.Image, "{release}", r), Suffix: strings.ReplaceAll(dist.Suffix, "{release}", r)})
			}
		}
	}
	slices.SortFunc(ts, func(a, b Target) int { return strings.Compare(a.ID, b.ID) })
	return ts, errors.Join(errs...)
}

// inherit decodes a builder on top of its parent, so only the fields it sets change.
func inherit(raw map[string]yaml.Node, name string, seen []string) (*Builder, []string, error) {
	if slices.Contains(seen, name) {
		return nil, nil, fmt.Errorf("inheritance loop: %s", strings.Join(append(seen, name), " -> "))
	}
	node, ok := raw[name]
	if !ok {
		return nil, nil, fmt.Errorf("unknown builder %q", name)
	}
	// Node.Decode cannot reject unknown fields, so go through bytes to catch typos.
	b, err := yaml.Marshal(&node)
	if err != nil {
		return nil, nil, err
	}
	decode := func(into *Builder) error {
		d := yaml.NewDecoder(bytes.NewReader(b))
		d.KnownFields(true)
		return d.Decode(into)
	}
	own := &Builder{}
	if err := decode(own); err != nil || own.Inherit == "" {
		return own, nil, err
	}
	merged, parents, err := inherit(raw, own.Inherit, append(seen, name))
	if err != nil {
		return nil, nil, err
	}
	return merged, append([]string{own.Inherit}, parents...), decode(merged)
}

// selectTargets keeps the wanted architectures, then any target matching a requested scope.
func selectTargets(ts []Target, only, arches string) ([]Target, error) {
	want := strings.Split(arches, ",")
	for _, a := range want {
		if !slices.ContainsFunc(ts, func(t Target) bool { return t.Arch == a }) {
			return nil, fmt.Errorf("no target has architecture %q", a)
		}
	}
	ts = slices.DeleteFunc(slices.Clone(ts), func(t Target) bool { return !slices.Contains(want, t.Arch) })
	if only == "" {
		return ts, nil
	}
	var sel []Target
	for _, s := range strings.Split(only, ",") {
		n := len(sel)
		for _, t := range ts {
			if slices.Contains(t.names(), s) && !slices.ContainsFunc(sel, func(x Target) bool { return x.ID == t.ID }) {
				sel = append(sel, t)
			}
		}
		if len(sel) == n {
			return nil, fmt.Errorf("%q adds no target for %s; have %s", s, arches, targetIDs(ts))
		}
	}
	return sel, nil
}

func targetIDs(ts []Target) string {
	var ids []string
	for _, t := range ts {
		ids = append(ids, t.ID)
	}
	return strings.Join(ids, ", ")
}

// pinImage turns a tag into the digest for the target's architecture. Docker's classic
// image store keeps one platform per tag, so parallel builds would otherwise fight over it.
func pinImage(ctx context.Context, t Target) (string, error) {
	name := strings.NewReplacer("/", "_", ":", "_").Replace(t.Image)
	cache := filepath.Join(workDir, "images", time.Now().UTC().Format(time.DateOnly), name+".json")
	b, err := os.ReadFile(cache)
	if err != nil {
		if b, err = exec.CommandContext(ctx, "docker", "manifest", "inspect", t.Image).Output(); err != nil {
			return "", fmt.Errorf("docker manifest inspect %s: %w", t.Image, err)
		}
		if err := errors.Join(os.MkdirAll(filepath.Dir(cache), 0o755), os.WriteFile(cache, b, 0o644)); err != nil {
			return "", err
		}
	}
	var index struct {
		Manifests []struct {
			Digest   string
			Platform struct{ OS, Architecture string }
		}
	}
	if err := json.Unmarshal(b, &index); err != nil {
		return "", fmt.Errorf("%s: %w", t.Image, err)
	}
	for _, m := range index.Manifests {
		if m.Platform.OS == "linux" && m.Platform.Architecture == t.Arch {
			repo := t.Image
			if i := strings.LastIndex(repo, ":"); i > strings.LastIndex(repo, "/") {
				repo = repo[:i]
			}
			return repo + "@" + m.Digest, nil
		}
	}
	return "", fmt.Errorf("%s has no linux/%s image", t.Image, t.Arch)
}
