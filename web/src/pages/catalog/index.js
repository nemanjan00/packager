import { derive, el, list, state, when } from "@nemanjan00/qrp";
import { resource } from "@nemanjan00/qrp/resource";
import { Card, CardContent, Input, Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { Loaded, Nothing, Page } from "@/components/page/index.js";

export const CatalogPage = () => {
	const data = resource(api.getCatalog);
	const search = state({ text: "" });
	const found = derive(() => {
		const words = search.text.toLowerCase().split(/\s+/).filter(Boolean);
		const all = data.data ? data.data.packages : [];
		return all.filter((item) => words.every((word) => (item.name + " " + item.summary).toLowerCase().includes(word)));
	});
	return Page({
		title: "Linux packages for Debian, Ubuntu, Fedora and Arch",
		description: "One recipe each, built, tested and signed for every distro"
	}, Loaded(data, () => when(() => data.data.count > 0, () => el("div", { class: "flex flex-col gap-4" },
		Input({ type: "search", placeholder: "Search packages", "aria-label": "Search packages", bind: [search, "text"] }),
		when(() => found.value.length > 0, () => Card(CardContent(Table(
			TableHeader(TableRow(TableHead("Package"), TableHead("Version"), TableHead("Available for"))),
			TableBody(list(() => found.value, (item) => item.name, (item) => TableRow(
				TableCell({ class: "whitespace-normal" }, el("a", { class: "font-medium hover:underline", href: "/packages/" + item.name }, item.name),
					el("div", { class: "text-xs text-muted-foreground" }, () => item.summary)),
				TableCell({ class: "tabular-nums" }, () => item.version),
				TableCell({ class: "whitespace-normal text-muted-foreground" }, () => item.platforms))))))),
		() => Nothing({ title: "No match", description: "Try another name." }))),
	() => Nothing({ title: "Nothing published yet", description: "Packages appear here once they are published." }))));
};
