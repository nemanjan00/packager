package main

import (
	"fmt"
	"path"
	"slices"
	"strings"
)

// compareResults reports features present on some distros and silently missing on others.
func compareResults(m *Manifest, rs []*Result) []string {
	canon := map[string]string{}
	for _, group := range m.Compare.EquivalentLibs {
		for _, l := range group {
			canon[l] = strings.Join(group, "|")
		}
	}
	libs, fileSets := map[string][]string{}, map[string][]string{}
	for _, r := range rs {
		for _, needed := range r.Needed {
			for _, so := range needed {
				if strings.HasPrefix(so, "ld-linux") {
					continue
				}
				l, _, _ := strings.Cut(so, ".so")
				if c, ok := canon[l]; ok {
					l = c
				}
				libs[l] = append(libs[l], r.Target)
			}
		}
		for _, f := range r.Files {
			if !ignored(m.Compare.IgnoreFiles, f) {
				f = strings.TrimSuffix(f, ".gz")
				fileSets[f] = append(fileSets[f], r.Target)
			}
		}
	}
	return append(missing("library", libs, rs), missing("file", fileSets, rs)...)
}

func ignored(globs []string, f string) bool {
	return slices.ContainsFunc(globs, func(g string) bool { ok, _ := path.Match(g, f); return ok })
}

func missing(kind string, have map[string][]string, rs []*Result) []string {
	var out []string
	for item, on := range have {
		var not []string
		for _, r := range rs {
			if !slices.Contains(on, r.Target) {
				not = append(not, r.Target)
			}
		}
		if len(not) > 0 {
			slices.Sort(on)
			out = append(out, fmt.Sprintf("%s %s: on %s, missing on %s", kind, item,
				strings.Join(slices.Compact(on), ", "), strings.Join(not, ", ")))
		}
	}
	slices.Sort(out)
	return out
}
