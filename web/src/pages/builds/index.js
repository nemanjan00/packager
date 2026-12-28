import { derive, el, state, when } from "@nemanjan00/qrp";
import { Button } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { BuildList } from "@/components/build-list/index.js";
import { Icons } from "@/components/icons/index.js";
import { Loaded, Nothing, Page, live } from "@/components/page/index.js";
import { Segments } from "@/components/segments/index.js";

const SHOWS = {
	all: () => true,
	official: (build) => !build.session,
	failed: (build) => ["failed", "inconsistent"].includes(build.status),
	drafts: (build) => Boolean(build.session)
};

export const BuildsPage = () => {
	const builds = live(api.getBuilds);
	const view = state({ show: "all" });
	const found = derive(() => (builds.data || []).filter(SHOWS[view.show]));
	return Page({
		icon: Icons.Hammer,
		crumbs: [{ label: "Builds" }],
		filters: el("div", { class: "flex w-full items-center" },
			Segments([view, "show"], [
				{ value: "all", label: "All" }, { value: "official", label: "Releases" }, { value: "failed", label: "Failed" }, { value: "drafts", label: "Tuning drafts" }
			]),
			el("span", { class: "ml-auto text-xs text-fg-quaternary" }, () => builds.data ? found.value.length + " builds" : ""))
	}, Loaded(builds, () => when(() => found.value.length > 0, () => BuildList(() => found.value),
		() => Nothing("No builds here", Button({ size: "sm", as: "a", href: "/admin" }, "Open a package")))));
};
