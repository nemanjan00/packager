package main

import (
	"bytes"
	"context"
	"crypto/sha256"
	"debug/elf"
	"encoding/hex"
	"errors"
	"fmt"
	"io"
	"io/fs"
	"net/http"
	"os"
	"os/exec"
	"path"
	"path/filepath"
	"regexp"
	"slices"
	"strings"
	"sync"
	"time"

	"github.com/goreleaser/nfpm/v2"
	_ "github.com/goreleaser/nfpm/v2/arch"
	_ "github.com/goreleaser/nfpm/v2/deb"
	"github.com/goreleaser/nfpm/v2/files"
	_ "github.com/goreleaser/nfpm/v2/rpm"
)

const (
	workDir = ".packager"
	distDir = "dist"
	label   = "packager.prototype=1"
)

// StageError says where a target failed, which decides what may fix it.
type StageError struct {
	Target, Stage, Log string
	Err                error
}

func (e *StageError) Error() string {
	s := fmt.Sprintf("%s: %s failed: %v", e.Target, e.Stage, e.Err)
	if e.Log != e.Err.Error() {
		l := nonEmptyLines(e.Log)
		for _, line := range l[max(0, len(l)-3):] {
			s += "\n    " + line
		}
	}
	return s
}
func (e *StageError) Unwrap() error { return e.Err }

type Result struct {
	Target      string              `json:"target"`
	Package     string              `json:"package"`
	BuildDeps   map[string]string   `json:"build_deps"`
	RuntimeDeps []string            `json:"runtime_deps"`
	Recommends  []string            `json:"recommends,omitempty"`
	Suggests    []string            `json:"suggests,omitempty"`
	Needed      map[string][]string `json:"needed"` // ELF file -> sonames
	Files       []string            `json:"files"`  // LIBDIR normalised
}

type job struct {
	m        *Manifest
	o        Overrides
	t        Target
	tarball  string
	cpus     int
	stageDir string
}

func (j *job) logPath(stage string) string {
	return filepath.Join(workDir, "logs", j.m.Name, j.t.ID+"."+stage+".log")
}

func (j *job) release() string { return fmt.Sprintf("%d%s", j.m.Release, j.t.Suffix) }

// docker runs one docker command, sending stdout to the caller and everything to the stage log.
func (j *job) docker(ctx context.Context, stage, stdin string, args ...string) (string, error) {
	cmd := exec.CommandContext(ctx, "docker", args...)
	cmd.Stdin = strings.NewReader(stdin)
	out, all, err := runLogged(cmd)
	if werr := os.WriteFile(j.logPath(stage), []byte(all), 0o644); werr != nil && err == nil {
		err = werr
	}
	if err != nil {
		return "", &StageError{j.t.ID, stage, all, err}
	}
	return out, nil
}

// lockedBuffer collects stdout and stderr, which os/exec copies from separate goroutines.
type lockedBuffer struct {
	mu sync.Mutex
	b  bytes.Buffer
}

func (l *lockedBuffer) Write(p []byte) (int, error) {
	l.mu.Lock()
	defer l.mu.Unlock()
	return l.b.Write(p)
}

func runLogged(cmd *exec.Cmd) (stdout, combined string, err error) {
	var out bytes.Buffer
	var all lockedBuffer
	cmd.Stdout = io.MultiWriter(&out, &all)
	cmd.Stderr = &all
	err = cmd.Run()
	return out.String(), all.b.String(), err
}

func (j *job) fail(stage, format string, a ...any) error {
	err := fmt.Errorf(format, a...)
	return &StageError{j.t.ID, stage, err.Error(), err}
}

// run executes a script in a throwaway container; args become "$@".
func (j *job) run(ctx context.Context, stage, image, script string, opts, args []string) (string, error) {
	a := []string{"run", "--rm", "--label", label, "--platform", "linux/" + j.t.Arch, "--cpus", fmt.Sprint(j.cpus)}
	a = append(a, opts...)
	a = append(a, image, "bash", "-euo", "pipefail", "-c", script, "packager")
	return j.docker(ctx, stage, "", append(a, args...)...)
}

func (j *job) image(ctx context.Context, stage, dockerfile string) (string, error) {
	sum := sha256.Sum256([]byte(dockerfile))
	tag := "packager/" + j.t.ID + ":" + hex.EncodeToString(sum[:8])
	if exec.CommandContext(ctx, "docker", "image", "inspect", tag).Run() == nil {
		return tag, nil
	}
	_, err := j.docker(ctx, stage, dockerfile, "build", "--progress=plain", "--platform", "linux/"+j.t.Arch, "--label", label, "-t", tag, "-")
	return tag, err
}

func (j *job) build(ctx context.Context) (*Result, error) {
	say := func(s string) { fmt.Printf("%-19s %s\n", j.t.ID, s) }
	f := j.t.Builder

	// The date keeps package indexes fresh; a stale index gives 404s on install.
	clean, err := pinImage(ctx, j.t)
	if err != nil {
		return nil, j.fail("image", "%w", err)
	}
	say("toolchain image")
	base, err := j.image(ctx, "base", fmt.Sprintf("FROM %s\n# %s\nLABEL packager.date=%[2]s\n%s",
		clean, time.Now().UTC().Format(time.DateOnly), f.Base))
	if err != nil {
		return nil, err
	}

	say("resolve build deps")
	var wants []OneOf
	for _, c := range j.m.BuildRequires {
		wants = append(wants, OneOf{c})
	}
	for _, d := range j.m.Runtime.all() {
		wants = append(wants, d.Needs)
	}
	all, err := j.resolve(ctx, base, wants)
	if err != nil {
		return nil, err
	}
	deps := map[string]string{}
	for _, c := range j.m.BuildRequires {
		deps[c] = all[c]
	}
	img := base
	if pkgs := sortedValues(deps); len(pkgs) > 0 {
		img, err = j.image(ctx, "install", fmt.Sprintf("FROM %s\nRUN set -- %s && %s\n", base, strings.Join(pkgs, " "), f.Install))
		if err != nil {
			return nil, err
		}
	}
	if err := j.verifyDeps(ctx, img); err != nil {
		return nil, err
	}

	say("build (no network)")
	if err := j.compile(ctx, img); err != nil {
		return nil, err
	}
	res, err := j.inspect()
	if err != nil {
		return nil, j.fail("inspect", "%w", err)
	}
	res.BuildDeps = deps

	say("scan runtime deps")
	if len(res.Needed) > 0 {
		var elfs []string
		for p := range res.Needed {
			elfs = append(elfs, "/stage"+p)
		}
		slices.Sort(elfs)
		out, err := j.run(ctx, "scan", img, f.Scan,
			[]string{"--network", "none", "-v", j.stageDir + ":/stage:ro"}, elfs)
		if err != nil {
			return nil, err
		}
		res.RuntimeDeps = nonEmptyLines(out)
		if len(res.RuntimeDeps) == 0 {
			return nil, j.fail("scan", "dynamic ELF files but no runtime dependencies found")
		}
	}

	res.RuntimeDeps = appendNew(res.RuntimeDeps, j.packages(j.m.Runtime.Requires, all, false))
	res.Recommends = j.packages(j.m.Runtime.Recommends, all, f.OptionalReasons)
	res.Suggests = j.packages(j.m.Runtime.Suggests, all, f.OptionalReasons)

	say("pack")
	if res.Package, err = j.pack(res); err != nil {
		return nil, j.fail("pack", "%w", err)
	}

	say("install + test in clean image")
	abs, err := filepath.Abs(res.Package)
	if err != nil {
		return nil, err
	}
	inside := "/pkg/" + filepath.Base(abs)
	script := f.Test + "\nexport LC_ALL=C.UTF-8\n" + testScript(j.m.Test)
	if _, err := j.run(ctx, "test", clean, script, []string{"-v", abs + ":" + inside + ":ro"}, []string{inside}); err != nil {
		return nil, err
	}
	say("ok  " + res.Package)
	return res, nil
}

// testScript runs each test in its own shell so pipelines and exit codes stay isolated.
func testScript(tests []string) string {
	var b strings.Builder
	for _, t := range tests {
		fmt.Fprintf(&b, "echo %s\nbash -euo pipefail -c %s\n", shellQuote("+ "+t), shellQuote(t))
	}
	return b.String()
}

// packages maps runtime deps to names. pacman shows the reason after a colon; deb and rpm have no such field.
func (j *job) packages(deps []RuntimeDep, names map[string]string, reasons bool) []string {
	var out []string
	for _, d := range deps {
		s := names[strings.Join(d.Needs, "|")]
		if reasons && d.For != "" {
			s += ": " + d.For
		}
		out = appendNew(out, []string{s})
	}
	return out
}

func appendNew(to, add []string) []string {
	for _, a := range add {
		if !slices.Contains(to, a) {
			to = append(to, a)
		}
	}
	return to
}

func (j *job) resolve(ctx context.Context, base string, wants []OneOf) (map[string]string, error) {
	found := map[string][]string{}
	var ask []string
	for _, want := range wants {
		for _, r := range want {
			c, err := parseCapability(r)
			if err != nil {
				return nil, err
			}
			if p, ok := j.o.lookup(j.t, c); ok {
				found[r] = []string{p}
			} else {
				ask = appendNew(ask, []string{r})
			}
		}
	}
	if len(ask) > 0 {
		out, err := j.run(ctx, "resolve", base, j.t.Builder.Resolve, nil, ask)
		if err != nil {
			return nil, err
		}
		for _, l := range nonEmptyLines(out) {
			c, p, ok := strings.Cut(l, "\t")
			if !ok || !pkgRe.MatchString(p) {
				return nil, j.fail("resolve", "unexpected resolver output %q", l)
			}
			found[c] = append(found[c], p)
		}
	}
	return pick(wants, found, func(err error) error { return j.fail("resolve", "%w", err) })
}

// pick chooses one package per want, keyed by the want's alternatives joined with "|".
func pick(wants []OneOf, found map[string][]string, fail func(error) error) (map[string]string, error) {
	deps := map[string]string{}
	var problems []error
	for _, want := range wants {
		key := strings.Join(want, "|")
		i := slices.IndexFunc(want, func(c string) bool { return len(found[c]) > 0 })
		if i < 0 {
			problems = append(problems, fmt.Errorf("%s: no package provides it", key))
		} else if p := found[want[i]]; len(p) > 1 {
			problems = append(problems, fmt.Errorf("%s: ambiguous, pick one in overrides: %s", want[i], strings.Join(p, ", ")))
		} else {
			deps[key] = p[0]
		}
	}
	if err := errors.Join(problems...); err != nil {
		return nil, fail(err)
	}
	return deps, nil
}

// verifyDeps proves every capability is really present, so a wrong override cannot pass.
func (j *job) verifyDeps(ctx context.Context, img string) error {
	_, err := j.run(ctx, "verify", img, `rc=0
for cap; do
  n=${cap#*(}; n=${n%)}
  case $cap in
    pkgconfig*) pkg-config --exists --print-errors "$n";;
    cmd*) command -v "$n" >/dev/null;;
    header*) echo "#include <$n>" | cc -E - >/dev/null;;
  esac || { echo "installed packages do not provide $cap"; rc=1; }
done
exit $rc`, []string{"--network", "none"}, j.m.BuildRequires)
	return err
}

func (j *job) compile(ctx context.Context, img string) error {
	if err := os.RemoveAll(j.stageDir); err != nil {
		return err
	}
	if err := os.MkdirAll(j.stageDir, 0o755); err != nil {
		return err
	}
	script := `mkdir /tmp/build && cd /tmp/build && tar xf /source --strip-components=1
export HOME=/tmp DESTDIR=/stage
set +u
` + j.t.Builder.Env + "\nset -u\n"
	var args []string
	switch j.m.Build.System {
	case "autotools":
		script += `./configure --prefix=/usr --libdir="$LIBDIR" --sysconfdir=/etc --localstatedir=/var --mandir=/usr/share/man "$@" 2>&1 | tee /tmp/configure.out
if grep 'unrecognized options' /tmp/configure.out; then echo 'configure ignored an option'; exit 1; fi
make -j"$JOBS"
make install
`
		args = j.m.Build.Configure
	case "script":
		script += j.m.Build.Script + "\n"
	}
	script += "mkdir -p /stage/.licenses /stage/.docs\n" +
		copies(j.m.LicenseFiles, ".licenses") + copies(j.m.Docs, ".docs") + `
find /stage -type f -exec sh -c 'for f; do if file -b "$f" | grep -q "^ELF.*\(executable\|shared object\)"; then strip --strip-unneeded "$f"; fi; done' sh {} +`
	_, err := j.run(ctx, "build", img, script, []string{
		"--network", "none", "--user", fmt.Sprintf("%d:%d", os.Getuid(), os.Getgid()),
		"--cap-drop", "ALL", "--security-opt", "no-new-privileges",
		"-v", j.tarball + ":/source:ro", "-v", j.stageDir + ":/stage",
		"-e", "JOBS=" + fmt.Sprint(j.cpus), "-e", "NAME=" + j.m.Name,
		"-e", "VERSION=" + j.m.Version, "-e", "RELEASE=" + j.release(),
	}, args)
	return err
}

func copies(paths []string, dir string) string {
	var b strings.Builder
	for _, p := range paths {
		fmt.Fprintf(&b, "cp -- %s /stage/%s/\n", shellQuote(p), dir)
	}
	return b.String()
}

var libdirRe = regexp.MustCompile(`^/usr/(lib64|lib/[a-z0-9_]+-linux-gnu[a-z0-9]*|lib)/`)

// inspect reads the staged tree on the host: file list plus DT_NEEDED of every ELF file.
func (j *job) inspect() (*Result, error) {
	r := &Result{Target: j.t.ID, Needed: map[string][]string{}}
	err := j.walk(func(full, dest string, d fs.DirEntry) error {
		if strings.HasPrefix(dest, "/.licenses/") || strings.HasPrefix(dest, "/.docs/") {
			return nil
		}
		r.Files = append(r.Files, libdirRe.ReplaceAllString(dest, "$$LIBDIR/"))
		if !d.Type().IsRegular() {
			return nil
		}
		f, err := elf.Open(full)
		if err != nil {
			var fe *elf.FormatError
			if errors.As(err, &fe) || errors.Is(err, io.EOF) || errors.Is(err, io.ErrUnexpectedEOF) {
				return nil // not ELF
			}
			return err
		}
		defer f.Close()
		if f.Type != elf.ET_EXEC && f.Type != elf.ET_DYN {
			return nil
		}
		libs, err := f.ImportedLibraries()
		if err != nil {
			return fmt.Errorf("%s: %w", dest, err)
		}
		if len(libs) > 0 {
			slices.Sort(libs)
			r.Needed[dest] = libs
		}
		return nil
	})
	if err == nil && len(r.Files) == 0 {
		err = errors.New("build installed no files")
	}
	slices.Sort(r.Files)
	return r, err
}

func (j *job) walk(fn func(full, dest string, d fs.DirEntry) error) error {
	return filepath.WalkDir(j.stageDir, func(p string, d fs.DirEntry, err error) error {
		if err != nil || d.IsDir() {
			return err
		}
		rel, err := filepath.Rel(j.stageDir, p)
		if err != nil {
			return err
		}
		return fn(p, "/"+filepath.ToSlash(rel), d)
	})
}

func (j *job) pack(r *Result) (string, error) {
	f := j.t.Builder
	info := &nfpm.Info{
		Name: j.m.Name, Arch: j.t.Arch, Platform: "linux",
		Version: j.m.Version, VersionSchema: "none", Release: j.release(),
		Section: j.m.Section, Priority: "optional",
		Maintainer: j.m.Maintainer, Description: j.m.Summary,
		Homepage: j.m.Homepage, License: j.m.License,
		DisableGlobbing: true,
	}
	// deb and rpm take the summary from the first line; pacman only has room for the summary.
	if j.m.Description != "" && f.LongDescription {
		info.Description += "\n" + strings.TrimSpace(j.m.Description)
	}
	info.Depends, info.Recommends, info.Suggests = r.RuntimeDeps, r.Recommends, r.Suggests
	info.ArchLinux.Packager = j.m.Maintainer
	info.RPM.BuildHost = "packager" // the default leaks the real hostname
	err := j.walk(func(full, dest string, d fs.DirEntry) error {
		st, err := d.Info()
		if err != nil {
			return err
		}
		c := &files.Content{Source: full, Destination: dest,
			FileInfo: &files.ContentFileInfo{Owner: "root", Group: "root", MTime: st.ModTime()}}
		switch {
		case strings.HasPrefix(dest, "/.licenses/"):
			c.Destination = path.Join(f.LicenseDir, j.m.Name, path.Base(dest))
			c.FileInfo.Mode = 0o644
		case strings.HasPrefix(dest, "/.docs/"):
			c.Destination = path.Join("/usr/share/doc", j.m.Name, path.Base(dest))
			c.FileInfo.Mode = 0o644
		case d.Type()&fs.ModeSymlink != 0:
			c.Type = files.TypeSymlink
			if c.Source, err = os.Readlink(full); err != nil {
				return err
			}
		case !d.Type().IsRegular():
			return fmt.Errorf("%s: unsupported file type %s", dest, d.Type())
		case !strings.HasPrefix(dest, "/usr/") && !strings.HasPrefix(dest, "/etc/"):
			return fmt.Errorf("%s: installed outside /usr and /etc", dest)
		default:
			if st.Mode()&(fs.ModeSetuid|fs.ModeSetgid) != 0 {
				return fmt.Errorf("%s: setuid/setgid files are not supported yet", dest)
			}
			c.FileInfo.Mode = st.Mode().Perm()
			if strings.HasPrefix(dest, "/etc/") {
				c.Type = files.TypeConfigNoReplace
			}
		}
		info.Contents = append(info.Contents, c)
		return nil
	})
	if err != nil {
		return "", err
	}
	info = nfpm.WithDefaults(info)
	if err := nfpm.PrepareForPackager(info, f.Format); err != nil {
		return "", err
	}
	p, err := nfpm.Get(f.Format)
	if err != nil {
		return "", err
	}
	dir := filepath.Join(distDir, j.t.ID)
	if err := os.MkdirAll(dir, 0o755); err != nil {
		return "", err
	}
	out := filepath.Join(dir, p.ConventionalFileName(info))
	w, err := os.Create(out)
	if err != nil {
		return "", err
	}
	return out, errors.Join(p.Package(info, w), w.Close())
}

// fetch downloads the source once and refuses anything that does not match the pinned hash.
func fetch(ctx context.Context, m *Manifest) (string, error) {
	dst, err := filepath.Abs(filepath.Join(workDir, "sources", m.Source.SHA256))
	if err != nil {
		return "", err
	}
	if b, err := os.ReadFile(dst); err == nil && hashOf(b) == m.Source.SHA256 {
		return dst, nil
	}
	req, err := http.NewRequestWithContext(ctx, http.MethodGet, m.Source.URL, nil)
	if err != nil {
		return "", err
	}
	resp, err := http.DefaultClient.Do(req)
	if err != nil {
		return "", err
	}
	defer resp.Body.Close()
	if resp.StatusCode != http.StatusOK {
		return "", fmt.Errorf("%s: %s", m.Source.URL, resp.Status)
	}
	b, err := io.ReadAll(resp.Body)
	if err != nil {
		return "", err
	}
	if h := hashOf(b); h != m.Source.SHA256 {
		return "", fmt.Errorf("%s: sha256 is %s, manifest pins %s", m.Source.URL, h, m.Source.SHA256)
	}
	if err := os.MkdirAll(filepath.Dir(dst), 0o755); err != nil {
		return "", err
	}
	return dst, os.WriteFile(dst, b, 0o644)
}

func hashOf(b []byte) string {
	s := sha256.Sum256(b)
	return hex.EncodeToString(s[:])
}

func shellQuote(s string) string { return "'" + strings.ReplaceAll(s, "'", `'\''`) + "'" }

func nonEmptyLines(s string) []string {
	var out []string
	for _, l := range strings.Split(s, "\n") {
		if l = strings.TrimSpace(l); l != "" {
			out = append(out, l)
		}
	}
	return out
}

func sortedValues(m map[string]string) []string {
	var out []string
	for _, v := range m {
		out = append(out, v)
	}
	slices.Sort(out)
	return slices.Compact(out)
}
