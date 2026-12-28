import { derive, el, list, state, when } from "@nemanjan00/qrp";
import { resource } from "@nemanjan00/qrp/resource";
import { Input, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { Icons } from "@/components/icons/index.js";
import { Loaded, Nothing, Page } from "@/components/page/index.js";

const matches = (row, text) => {
	const names = Object.values(row.distros).flat().flatMap((entry) => [entry.package, ...(entry.others || [])]);
	return [row.capability, ...names].some((name) => name.toLowerCase().includes(text));
};

// "debian-13" under the Debian column only needs the "13".
const versions = (distro, releases) => releases.map((release) => release.replace(distro + "-", "")).join(", ");

const Name = (distro, entry, total) => el("div", { class: entry.proven ? "text-fg-secondary" : "text-fg-quaternary", title: entry.proven ? "Used by a build that passed" : "Looked up only" },
	entry.package || "none", total > 1 ? el("span", { class: "ml-1.5 text-xs text-fg-quaternary" }, versions(distro, entry.releases)) : null);

const NameTable = (distros, rows) => Table(
	TableHeader(TableRow(TableHead({ class: "h-9 pl-6 text-xs text-fg-tertiary" }, "Capability"),
		...distros.map((distro) => TableHead({ class: "h-9 text-xs text-fg-tertiary capitalize" }, distro)))),
	TableBody(list(rows, (row) => row.capability, (row) => TableRow({ class: "border-0" },
		TableCell({ class: "h-9 py-1 pl-6 font-mono text-xs" }, row.capability),
		...distros.map((distro) => TableCell({ class: "py-1" }, ...(row.distros[distro] || []).map((entry, _, all) => Name(distro, entry, all.length))))))));

export const NamesPage = () => {
	const data = resource(api.getKnownNames);
	const view = state({ text: "" });
	const found = derive(() => data.data ? data.data.rows.filter((row) => matches(row, view.text.trim().toLowerCase())) : []);
	return Page({
		icon: Icons.Languages,
		crumbs: [{ label: "Package names" }],
		filters: el("div", { class: "flex w-full items-center gap-3" },
			Input({ type: "search", placeholder: "Filter by any name", "aria-label": "Filter", class: "w-64", bind: [view, "text"] }),
			el("span", { class: "ml-auto hidden text-xs text-fg-quaternary sm:inline" }, "What each distro calls the same thing. Faint names were only looked up."))
	}, Loaded(data, () => when(() => found.value.length > 0, () => NameTable(data.data.distros, () => found.value),
		() => Nothing("No names here. They are learned as packages are built."))));
};
