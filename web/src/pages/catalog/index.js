import { derive, el, list, state, when } from "@nemanjan00/qrp";
import { resource } from "@nemanjan00/qrp/resource";
import { Input } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { Icons } from "@/components/icons/index.js";
import { Loaded, Nothing } from "@/components/page/index.js";

const PackageRow = (item) => el("a", { href: "/packages/" + item.name, class: "group flex min-w-0 items-center gap-3 border-b px-4 py-3 last:border-b-0 hover:bg-secondary" },
	el("span", { class: "flex size-8 shrink-0 items-center justify-center rounded-lg border bg-level-2 text-fg-tertiary" }, Icons.Package({ class: "size-4" })),
	el("span", { class: "flex min-w-0 flex-col" },
		el("span", { class: "truncate font-medium" }, item.name),
		el("span", { class: "truncate text-fg-tertiary" }, item.summary)),
	el("span", { class: "ml-auto flex shrink-0 flex-col items-end gap-0.5" },
		el("span", { class: "font-mono text-xs text-fg-secondary" }, item.version),
		el("span", { class: "hidden text-xs text-fg-quaternary sm:inline" }, item.distros)));

export const CatalogPage = () => {
	const data = resource(api.getCatalog);
	const view = state({ text: "" });
	const found = derive(() => {
		const words = view.text.toLowerCase().split(/\s+/).filter(Boolean);
		const all = data.data ? data.data.packages : [];
		return all.filter((item) => words.every((word) => (item.name + " " + item.summary).toLowerCase().includes(word)));
	});
	return el("div", { class: "mx-auto flex max-w-3xl flex-col gap-8" },
		el("div", { class: "flex flex-col gap-2" },
			el("h1", { class: "text-3xl font-semibold tracking-tight text-balance" }, "Linux packages, the same everywhere"),
			el("p", { class: "text-base text-fg-tertiary" }, "One recipe each, built, tested and signed for Debian, Ubuntu, Fedora and Arch.")),
		Loaded(data, () => when(() => data.data.count > 0, () => el("div", { class: "flex flex-col gap-3" },
			Input({ type: "search", placeholder: () => "Search " + data.data.count + " packages", "aria-label": "Search packages", bind: [view, "text"] }),
			when(() => found.value.length > 0,
				() => el("div", { class: "overflow-hidden rounded-xl border bg-level-1" }, list(() => found.value, (item) => item.name, PackageRow)),
				() => Nothing("Nothing matches"))),
		() => Nothing("Nothing published yet"))));
};
