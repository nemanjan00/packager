import { derive, el, list, state, when } from "@nemanjan00/qrp";
import { resource } from "@nemanjan00/qrp/resource";
import {
	Card, CardContent, Input, Table, TableBody, TableCell, TableHead, TableHeader, TableRow
} from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { Loaded, Nothing, Page } from "@/components/page/index.js";

const matches = (row, text) => {
	const names = Object.values(row.distros).flat().flatMap((entry) => [entry.package, ...(entry.others || [])]);
	return [row.capability, ...names].some((name) => name.toLowerCase().includes(text));
};

// "debian-13" under the Debian column only needs the "13".
const versions = (distro, releases) => releases.map((release) => release.replace(distro + "-", "")).join(", ");

const Name = (distro, entry, total) => el("div", { class: entry.proven ? "" : "text-muted-foreground" },
	entry.package || "none",
	total > 1 ? el("span", { class: "ml-1 text-xs text-muted-foreground" }, versions(distro, entry.releases)) : null);

const NameTable = (distros, rows) => Table(
	TableHeader(TableRow(TableHead("Capability"), ...distros.map((distro) => TableHead({ class: "capitalize" }, distro)))),
	TableBody(list(rows, (row) => row.capability, (row) => TableRow(
		TableCell({ class: "font-mono text-xs" }, row.capability),
		...distros.map((distro) => TableCell(...(row.distros[distro] || []).map((entry, _, all) => Name(distro, entry, all.length))))))));

export const NamesPage = () => {
	const data = resource(api.getKnownNames);
	const search = state({ text: "" });
	const found = derive(() => data.data ? data.data.rows.filter((row) => matches(row, search.text.trim().toLowerCase())) : []);
	return Page({
		title: "Package names",
		description: "What each distro calls the same thing. Grey names were looked up, but no build has used them yet."
	}, Loaded(data, () => when(() => data.data.rows.length > 0, () => el("div", { class: "flex flex-col gap-4" },
		Input({ type: "search", placeholder: "Search capabilities and package names", "aria-label": "Search", bind: [search, "text"] }),
		when(() => found.value.length > 0, () => Card(CardContent(NameTable(data.data.distros, () => found.value))),
			() => Nothing({ title: "No match", description: "Names are learned as packages are built." }))),
	() => Nothing({ title: "Nothing learned yet", description: "Names appear here once a build has passed." }))));
};
