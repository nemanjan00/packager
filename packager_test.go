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
	m := &Manifest{BuildRequires: []string{"cmd(bison)"}}
	good := Patch{AddBuildRequires: []string{"pkgconfig(x)"}, Overrides: []Override{{"debian", "pkgconfig(x)", "libx-dev"}}}
	if err := good.validate(m); err != nil {
		t.Error(err)
	}
	for name, p := range map[string]Patch{
		"empty":          {},
		"distro package": {AddBuildRequires: []string{"libx-dev"}},
		"duplicate":      {AddBuildRequires: []string{"cmd(bison)"}},
		"unknown scope":  {Overrides: []Override{{"gentoo", "cmd(bison)", "bison"}}},
		"not required":   {Overrides: []Override{{"debian", "cmd(flex)", "flex"}}},
		"injection":      {Overrides: []Override{{"debian", "cmd(bison)", "bison; id"}}},
		"option":         {Overrides: []Override{{"debian", "cmd(bison)", "--allow-downgrades"}}},
	} {
		if p.validate(m) == nil {
			t.Errorf("%s: accepted", name)
		}
	}
}

func TestPatchApplyKeepsCommentsAndAffects(t *testing.T) {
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
	if got, _ := o.lookup(targets[0], Capability{"cmd", "b"}); got != "b" {
		t.Error(o)
	}
	only := Patch{Overrides: p.Overrides}
	if !only.affects(targets[0]) || only.affects(targets[4]) || !p.affects(targets[4]) {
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
