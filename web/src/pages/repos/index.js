import { derive, el, list, state, when } from "@nemanjan00/qrp";
import { Button, toast } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { CommandLine } from "@/components/command-line/index.js";
import { DependencyTree } from "@/components/dependency-tree/index.js";
import { Icons } from "@/components/icons/index.js";
import { Column, Loaded, Page, Section, live } from "@/components/page/index.js";
import { Chips, Properties, Property } from "@/components/properties/index.js";
import { Segments } from "@/components/segments/index.js";
import { StatusIcon } from "@/components/status-icon/index.js";
import { ago } from "@/utils/ago/index.js";
import { showError } from "@/utils/errors/index.js";

const REFRESH = 5000;

const recheck = () => {
	api.recheck()
		.then(() => toast.success("Checking", { description: "Broken packages are rebuilt by themselves." }))
		.catch(showError);
};

const checked = (entry) => entry.checked_at ? ago(entry.checked_at) === "now" ? "just checked" : "checked " + ago(entry.checked_at) + " ago" : "not checked yet";

const Entry = (entry) => el("a", {
	href: "/admin/packages/" + (entry.recipe || entry.package), class: "flex h-9 min-w-0 items-center gap-3 border-b px-3 last:border-b-0 hover:bg-secondary"
},
StatusIcon(() => entry.check_error ? "failed" : "published"),
el("span", { class: "truncate font-medium text-fg-secondary" }, entry.package),
el("span", { class: "truncate text-xs text-fg-quaternary" }, entry.target.split("-").pop()),
el("span", { class: "ml-auto shrink-0 font-mono text-xs text-fg-tertiary" }, () => entry.version + "-" + entry.release + (entry.rebuild ? "+" + entry.rebuild : "")),
el("span", { class: "hidden w-32 shrink-0 text-right text-xs text-fg-quaternary sm:inline" }, () => checked(entry)));

const Panel = (data, repo) => el("div", { class: "divide-y" },
	Properties("Repository",
		Property("Release", () => repo.value.release),
		Property("CPUs", () => Chips(repo.value.arches)),
		Property("Packages", () => repo.value.packages.length)),
	Properties("Signing key",
		Property("Fingerprint", el("span", { class: "font-mono text-xs break-all" }, () => data.data.fingerprint)),
		Property("Public key", el("a", { class: "text-link hover:underline", href: "/key.asc", target: "_blank", rel: "noopener noreferrer" }, "key.asc"))));

export const ReposPage = () => {
	const data = live(api.getRepos, REFRESH);
	const view = state({ release: "" });
	const repo = derive(() => {
		const repos = data.data ? data.data.repos : [];
		return repos.find((candidate) => candidate.release === view.release) || repos[0];
	});
	const Body = () => {
		const first = () => repo.value.packages[0];
		return Column(
			Section("Add it to a machine", () => CommandLine(repo.value.setup.trim()),
				when(() => first() && repo.value.install.replace("{package}", first().recipe || first().package), CommandLine)),
			Section("Packages", el("div", { class: "overflow-hidden rounded-xl border" },
				list(() => repo.value.packages, (entry) => entry.package + "@" + entry.target, Entry),
				when(() => repo.value.packages.length === 0, () => el("p", { class: "px-3 py-6 text-center text-fg-tertiary" }, "Empty. Publish a build for this release.")))),
			when(() => repo.value.packages.length > 0 ? repo.value.release : null, (release) => Section("Dependencies", DependencyTree(release))));
	};
	return Page({
		icon: Icons.Server,
		crumbs: [{ label: "Repositories" }],
		actions: [Button({ size: "sm", variant: "outline", onclick: recheck }, Icons.RotateCw(), "Check packages")],
		// The set of releases only changes when the service restarts.
		filters: when(() => Boolean(data.data), () => {
			view.release = data.data.repos[0].release;
			return Segments([view, "release"], data.data.repos.map((item) => ({ value: item.release, label: item.release })));
		}),
		panel: when(() => Boolean(data.data), () => Panel(data, repo))
	}, Loaded(data, Body));
};
