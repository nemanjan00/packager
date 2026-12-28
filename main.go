// Command packager builds native packages for several distros from one manifest.
package main

import (
	"context"
	"encoding/json"
	"errors"
	"flag"
	"fmt"
	"os"
	"os/signal"
	"path/filepath"
	"runtime"
	"strings"
	"sync"
)

func main() {
	ctx, stop := signal.NotifyContext(context.Background(), os.Interrupt)
	defer stop()
	if err := cli(ctx, os.Args[1:]); err != nil {
		fmt.Fprintln(os.Stderr, "packager:", err)
		os.Exit(1)
	}
}

func cli(ctx context.Context, args []string) error {
	fl := flag.NewFlagSet("packager", flag.ExitOnError)
	only := fl.String("targets", "", "comma-separated distros, releases or targets: debian, debian-13, debian-13-arm64 (default all)")
	arches := fl.String("arch", runtime.GOARCH, "comma-separated architectures; foreign ones run under QEMU")
	builders := fl.String("builders", "", "builder definitions (default: built-in builders.yaml)")
	list := fl.Bool("list", false, "list all known targets")
	overrides := fl.String("overrides", "overrides.yaml", "shared overrides file")
	fix := fl.Int("fix", 0, "let the agent patch the recipe and retry up to N times")
	cpus := fl.Int("cpus", runtime.NumCPU(), "CPUs to share between the parallel builds")
	fl.Usage = func() {
		fmt.Fprintln(fl.Output(), "usage: packager [flags] path/to/package.yaml")
		fl.PrintDefaults()
	}
	fl.Parse(args)
	ts, err := loadBuilders(*builders)
	if err != nil {
		return err
	}
	if *list {
		for _, t := range ts {
			fmt.Println(t.ID)
		}
		return nil
	}
	if fl.NArg() != 1 {
		fl.Usage()
		return errors.New("want exactly one manifest")
	}
	sel, err := selectTargets(ts, *only, *arches)
	if err != nil {
		return err
	}
	done := map[string]*Result{} // targets whose inputs have not changed since they passed
	for attempt := 0; ; attempt++ {
		m, fails, err := buildAll(ctx, fl.Arg(0), *overrides, sel, *cpus, done)
		if err == nil || attempt >= *fix || len(fails) == 0 || ctx.Err() != nil {
			return err
		}
		fmt.Printf("\n%v\n\nasking the agent (attempt %d/%d)\n", err, attempt+1, *fix)
		p, perr := proposePatch(ctx, fl.Arg(0), *overrides, ts, fails)
		if perr != nil {
			return errors.Join(err, perr)
		}
		fmt.Println("agent:", p.Explanation)
		if p.NeedsHuman != "" {
			return fmt.Errorf("%w\nneeds a human: %s", err, p.NeedsHuman)
		}
		if perr := p.validate(m, ts); perr != nil {
			return fmt.Errorf("%w\nrejected agent patch: %w", err, perr)
		}
		if perr := p.apply(fl.Arg(0), *overrides); perr != nil {
			return perr
		}
		for _, t := range sel {
			if p.affects(t) {
				delete(done, t.ID)
			}
		}
		fmt.Printf("applied: requires %v, overrides %v\n\n", p.AddBuildRequires, p.Overrides)
	}
}

func buildAll(ctx context.Context, manifestPath, overridesPath string, sel []Target, cpus int, done map[string]*Result) (*Manifest, []*StageError, error) {
	m, err := loadManifest(manifestPath)
	if err != nil {
		return nil, nil, err
	}
	o, err := loadOverrides(overridesPath)
	if err != nil {
		return nil, nil, err
	}
	if err := os.MkdirAll(filepath.Join(workDir, "logs", m.Name), 0o755); err != nil {
		return nil, nil, err
	}
	tarball, err := fetch(ctx, m)
	if err != nil {
		return nil, nil, err
	}

	results, errs := make([]*Result, len(sel)), make([]error, len(sel))
	var wg sync.WaitGroup
	for i, t := range sel {
		if r := done[t.ID]; r != nil {
			fmt.Printf("%-19s unchanged, keeping %s\n", t.ID, r.Package)
			results[i] = r
			continue
		}
		stage, err := filepath.Abs(filepath.Join(workDir, "stage", m.Name, t.ID))
		if err != nil {
			return nil, nil, err
		}
		j := &job{m: m, o: o, t: t, tarball: tarball, stageDir: stage, cpus: max(1, cpus/len(sel))}
		wg.Go(func() { results[i], errs[i] = j.build(ctx) })
	}
	wg.Wait()
	for i, r := range results {
		if errs[i] == nil {
			done[sel[i].ID] = r
		}
	}

	var fails []*StageError
	for _, err := range errs {
		var se *StageError
		if errors.As(err, &se) {
			fails = append(fails, se)
		}
	}
	if err := errors.Join(errs...); err != nil {
		return m, fails, fmt.Errorf("%w\nlogs: %s", err, filepath.Join(workDir, "logs", m.Name))
	}
	b, err := json.MarshalIndent(results, "", "  ")
	if err != nil {
		return m, nil, err
	}
	report := filepath.Join(distDir, m.Name+".report.json")
	if err := os.WriteFile(report, append(b, '\n'), 0o644); err != nil {
		return m, nil, err
	}
	if diffs := compareResults(m, results); len(diffs) > 0 {
		return m, nil, fmt.Errorf("packages differ between distros:\n  %s", strings.Join(diffs, "\n  "))
	}
	fmt.Printf("\n%d packages built, tested and consistent; report in %s\n", len(results), report)
	return m, nil, nil
}
