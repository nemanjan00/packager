package main

import (
	"os"
	"os/exec"
	"path/filepath"
	"strings"
	"testing"
)

func TestParseCapability(t *testing.T) {
	for _, s := range []string{"pkgconfig(gtk+-3.0)", "cmd(bison)", "header(sys/queue.h)"} {
		if c, err := parseCapability(s); err != nil || c.String() != s {
			t.Errorf("%s: %v %v", s, c, err)
		}
	}
	for _, s := range []string{"libssl-dev", "cmd()", "cmd(a b)", "cmd($(id))", "cmd(-x)", "cmd(x);id"} {
		if _, err := parseCapability(s); err == nil {
			t.Errorf("%q accepted", s)
		}
	}
}

func TestCompareFindsDroppedFeature(t *testing.T) {
	m := &Manifest{Compare: Compare{EquivalentLibs: [][]string{{"libtinfo", "libncursesw"}}}}
	a := &Result{Target: "a", Files: []string{"/usr/bin/x"}, Needed: map[string][]string{"/usr/bin/x": {"libtinfo.so.6", "libssl.so.3"}}}
	b := &Result{Target: "b", Files: []string{"/usr/bin/x"}, Needed: map[string][]string{"/usr/bin/x": {"libncursesw.so.6"}}}
	got := compareResults(m, []*Result{a, b})
	if len(got) != 1 || !strings.Contains(got[0], "libssl: on a, missing on b") {
		t.Fatal(got)
	}
}

func TestPatchValidate(t *testing.T) {
	ts := mustTargets(t)
	m := &Manifest{BuildRequires: []string{"cmd(bison)"}}
	good := Patch{AddBuildRequires: []string{"pkgconfig(x)"}, Overrides: []Override{{"debian", "pkgconfig(x)", "libx-dev"}}}
	if err := good.validate(m, ts); err != nil {
		t.Error(err)
	}
	for name, p := range map[string]Patch{
		"empty":          {},
		"distro package": {AddBuildRequires: []string{"libx-dev"}},
		"build soname":   {AddBuildRequires: []string{"soname(libx.so.1)"}},
		"duplicate":      {AddBuildRequires: []string{"cmd(bison)"}},
		"unknown scope":  {Overrides: []Override{{"gentoo", "cmd(bison)", "bison"}}},
		"not required":   {Overrides: []Override{{"debian", "cmd(flex)", "flex"}}},
		"injection":      {Overrides: []Override{{"debian", "cmd(bison)", "bison; id"}}},
		"option":         {Overrides: []Override{{"debian", "cmd(bison)", "--allow-downgrades"}}},
	} {
		if p.validate(m, ts) == nil {
			t.Errorf("%s: accepted", name)
		}
	}
}

func TestPatchApplyKeepsCommentsAndAffects(t *testing.T) {
	ts := mustTargets(t)
	arch, deb := ts[0], ts[1]
	dir := t.TempDir()
	mp, op := filepath.Join(dir, "package.yaml"), filepath.Join(dir, "overrides.yaml")
	os.WriteFile(mp, []byte("# keep me\nname: x\nbuild_requires:\n  - cmd(a) # and me\n\nversion: 1\n"), 0o644)
	os.WriteFile(op, []byte("# top\n{}\n"), 0o644)
	p := Patch{AddBuildRequires: []string{"cmd(b)"}, Overrides: []Override{{"debian", "cmd(b)", "b"}}}
	if err := p.apply(mp, op); err != nil {
		t.Fatal(err)
	}
	b, _ := os.ReadFile(mp)
	if s := string(b); s != "# keep me\nname: x\nbuild_requires:\n  - cmd(a) # and me\n  - cmd(b)\n\nversion: 1\n" {
		t.Error(s)
	}
	o, err := loadOverrides(op)
	if err != nil {
		t.Fatal(err)
	}
	if got, _ := o.lookup(deb, Capability{"cmd", "b"}); got != "b" {
		t.Error(o)
	}
	only := Patch{Overrides: p.Overrides}
	if !only.affects(deb) || only.affects(arch) || !p.affects(arch) {
		t.Error("affects is wrong")
	}
}

// Both streams once shared a bytes.Buffer, which silently dropped stdout from every log.
func TestRunLoggedKeepsBothStreams(t *testing.T) {
	out, all, err := runLogged(exec.Command("sh", "-c", "echo one; sleep 0.05; echo two >&2; sleep 0.05; echo three; exit 3"))
	if err == nil || out != "one\nthree\n" || all != "one\ntwo\nthree\n" {
		t.Errorf("out=%q all=%q err=%v", out, all, err)
	}
}

func TestPickAlternatives(t *testing.T) {
	same := func(err error) error { return err }
	wants := []OneOf{{"soname(a.so.5)", "soname(a.so.4)"}}
	got, err := pick(wants, map[string][]string{"soname(a.so.4)": {"a-libs"}}, same)
	if err != nil || got["soname(a.so.5)|soname(a.so.4)"] != "a-libs" {
		t.Error(got, err)
	}
	if _, err := pick(wants, nil, same); err == nil {
		t.Error("missing dependency accepted")
	}
	if _, err := pick(wants, map[string][]string{"soname(a.so.5)": {"x", "y"}}, same); err == nil {
		t.Error("ambiguous dependency accepted")
	}
}

func mustTargets(t *testing.T) []Target {
	t.Helper()
	ts, err := loadBuilders("")
	if err != nil {
		t.Fatal(err)
	}
	return ts
}

func TestSelectTargets(t *testing.T) {
	ts := mustTargets(t)
	for _, c := range []struct{ only, arch, want string }{
		{"debian-13", "amd64", "debian-13-amd64"},
		{"debian-13", "amd64,arm64", "debian-13-amd64, debian-13-arm64"},
		{"arch,debian-12-arm64", "amd64,arm64", "arch-amd64, debian-12-arm64"},
	} {
		sel, err := selectTargets(ts, c.only, c.arch)
		if err != nil || targetIDs(sel) != c.want {
			t.Errorf("%+v: got %s, %v", c, targetIDs(sel), err)
		}
	}
	for _, c := range [][2]string{{"gentoo", "amd64"}, {"arch", "arm64"}, {"", "vax"}} {
		if _, err := selectTargets(ts, c[0], c[1]); err == nil {
			t.Errorf("%v accepted", c)
		}
	}
}

func TestInherit(t *testing.T) {
	ts := mustTargets(t)
	sel, err := selectTargets(ts, "ubuntu-26.04", "arm64")
	if err != nil {
		t.Fatal(err)
	}
	u := sel[0]
	if u.Image != "ubuntu:26.04" || u.Suffix != "~ubuntu26.04" || u.Builder.Format != "deb" || u.Builder.Resolve == "" {
		t.Errorf("%+v", u)
	}
	// Overrides reach derived distros, and the derived distro can replace them.
	c := Capability{"cmd", "bison"}
	o := Overrides{"debian": {"cmd(bison)": "bison"}}
	if p, _ := o.lookup(u, c); p != "bison" {
		t.Errorf("got %q", p)
	}
	o["ubuntu"] = map[string]string{"cmd(bison)": "other"}
	if p, _ := o.lookup(u, c); p != "other" {
		t.Errorf("got %q", p)
	}
	for name, y := range map[string]string{
		"loop":    "a: {inherit: b}\nb: {inherit: a}\n",
		"unknown": "a: {inherit: nope}\n",
		"typo":    "a: {imagee: x}\n",
		"no base": "a: {image: x, arches: [amd64]}\n",
	} {
		f := filepath.Join(t.TempDir(), "b.yaml")
		os.WriteFile(f, []byte(y), 0o644)
		if _, err := loadBuilders(f); err == nil {
			t.Errorf("%s accepted", name)
		}
	}
}
