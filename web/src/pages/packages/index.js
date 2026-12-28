import { derive, el, list, state, when } from "@nemanjan00/qrp";
import { Button, Input } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { Icons } from "@/components/icons/index.js";
import { Row, Time } from "@/components/list/index.js";
import { Loaded, Nothing, Page, live } from "@/components/page/index.js";
import { Segments } from "@/components/segments/index.js";
import { StatusIcon, buildState } from "@/components/status-icon/index.js";
import { TargetDots } from "@/components/target-dots/index.js";
import { ago } from "@/utils/ago/index.js";
import { askImport } from "@/utils/import-package/index.js";

const SHOWS = {
	all: () => true,
	published: (item) => item.published.length > 0,
	failing: (item) => Boolean(item.error) || ["failed", "inconsistent"].includes(buildState(item.last_build)) || item.published.some((entry) => entry.check_error)
};

const releases = (item) => new Set(item.published.map((entry) => entry.target)).size;

const PackageRow = (item) => Row({
	href: "/admin/packages/" + item.name,
	icon: StatusIcon(() => item.error ? "failed" : buildState(item.last_build)),
	title: item.name,
	detail: () => item.error || item.summary,
	trailing: [
		el("span", { class: "hidden w-20 text-right md:inline" }, () => releases(item) ? releases(item) + " published" : ""),
		TargetDots(() => item.last_build ? item.last_build.targets : []),
		el("span", { class: "w-14 truncate text-right font-mono" }, () => item.version),
		Time(() => item.last_build ? ago(item.last_build.created) : "")
	]
});

export const PackagesPage = () => {
	const data = live(api.getPackages);
	const view = state({ show: "all", text: "" });
	const found = derive(() => (data.data || []).filter((item) => {
		return SHOWS[view.show](item) && (item.name + " " + item.summary).toLowerCase().includes(view.text.trim().toLowerCase());
	}));
	return Page({
		icon: Icons.Package,
		crumbs: [{ label: "Packages" }],
		actions: [Button({ size: "sm", variant: "outline", onclick: askImport }, Icons.Plus(), "Import")],
		filters: el("div", { class: "flex w-full flex-wrap items-center gap-2" },
			Segments([view, "show"], [{ value: "all", label: "All" }, { value: "published", label: "Published" }, { value: "failing", label: "Failing" }]),
			Input({ type: "search", placeholder: "Filter by name", "aria-label": "Filter", class: "w-56", bind: [view, "text"] }),
			el("span", { class: "ml-auto text-xs text-fg-quaternary" }, () => data.data ? found.value.length + " of " + data.data.length : ""))
	}, Loaded(data, () => when(() => found.value.length > 0,
		() => el("div", { class: "py-1" }, list(() => found.value, (item) => item.name, PackageRow)),
		() => Nothing("No packages here", Button({ size: "sm", onclick: askImport }, "Import a package")))));
};
