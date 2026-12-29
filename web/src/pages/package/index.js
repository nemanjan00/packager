import { el, list, navigate, onChange, state, when } from "@nemanjan00/qrp";
import { relTime } from "@nemanjan00/qrp/format";
import { Button, Tabs, TabsContent, TabsList, TabsTrigger, toast } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { BuildList } from "@/components/build-list/index.js";
import { CodeEditor } from "@/components/code-editor/index.js";
import { FileList } from "@/components/file-list/index.js";
import { HistoryList } from "@/components/history-list/index.js";
import { Icons } from "@/components/icons/index.js";
import { Column, Heading, Loaded, Nothing, Page, live } from "@/components/page/index.js";
import { Chips, Note, Properties, Property } from "@/components/properties/index.js";
import { StartBuild } from "@/components/start-build/index.js";
import { StatusIcon, StatusLabel, buildState } from "@/components/status-icon/index.js";
import { showError } from "@/utils/errors/index.js";
import { askTune } from "@/utils/import-package/index.js";

const REFRESH = 5000;

const Recipe = (name, data) => {
	const draft = state({ base: data.data.manifest, text: data.data.manifest, busy: false });
	const dirty = () => draft.text !== draft.base;
	const reset = (text) => {
		draft.base = text;
		draft.text = text;
	};
	// Follow outside changes, such as a push or a saved tuning session, unless there are local edits.
	onChange(() => data.data.manifest, (text) => {
		if(!dirty()) {
			reset(text);
		}
	});
	const save = () => {
		const text = draft.text;
		draft.busy = true;
		api.savePackage(name, draft.base, text)
			.then(() => {
				draft.base = text;
				toast.success("Saved");
				return data.reload();
			})
			.catch(showError)
			.finally(() => {
				draft.busy = false;
			});
	};
	return el("div", { class: "overflow-hidden rounded-xl border bg-level-1" },
		el("div", { class: "flex h-10 items-center gap-2 border-b px-3" },
			el("span", { class: "font-mono text-xs text-fg-tertiary" }, "package.yaml"),
			when(dirty, () => el("span", { class: "size-1.5 rounded-full bg-state-warning", title: "Unsaved changes" })),
			el("span", { class: "ml-auto flex gap-1" },
				Button({ size: "sm", variant: "ghost", disabled: () => !dirty(), onclick: () => reset(data.data.manifest) }, "Revert"),
				Button({ size: "sm", variant: "secondary", disabled: () => !dirty() || draft.busy, onclick: save }, "Save"))),
		CodeEditor({ bind: [draft, "text"], label: "Recipe", class: "h-[62vh] rounded-none border-0 bg-transparent shadow-none focus-visible:ring-0 dark:bg-transparent" }));
};

const Builds = (name) => {
	const builds = live(() => api.getPackageBuilds(name));
	return el("div", { class: "overflow-hidden rounded-xl border" }, Loaded(builds, () => when(() => builds.data.length > 0,
		() => BuildList(() => builds.data), () => Nothing("No builds yet"))));
};

const Update = (name, data) => {
	const view = state({ busy: false });
	const start = () => {
		view.busy = true;
		api.updatePackage(name)
			.then((session) => navigate("/admin/tuning/" + session.id))
			.catch(showError)
			.finally(() => {
				view.busy = false;
			});
	};
	return when(() => data.data.newer, (newer) => el("div", { class: "flex items-center gap-4 rounded-lg border border-link/40 bg-tint px-3 py-2.5" },
		el("div", { class: "min-w-0" },
			el("p", { class: "font-medium" }, /^[0-9a-f]{7}$/.test(newer) ? "The branch moved to " + newer : "Version " + newer + " is out"),
			el("p", { class: "text-fg-secondary" }, "It is built and tested as an upgrade first. If that passes, it is published. If not, the agent repairs the recipe and you approve its changes.")),
		Button({ size: "sm", class: "ml-auto shrink-0", disabled: () => view.busy, onclick: start }, Icons.ArrowUpRight(), "Update")));
};

/** One entry per target, with all the packages it got. */
const byTarget = (published) => published.reduce((rows, entry) => {
	const row = rows.find((candidate) => candidate.target === entry.target);
	return row ? rows : rows.concat(entry);
}, []);

const PublishedRow = (entry) => el("a", { href: () => "/admin/builds/" + entry.build, class: "flex h-7 items-center gap-2 rounded-md px-2 hover:bg-secondary" },
	StatusIcon(() => entry.check_error ? "failed" : "published"),
	el("span", { class: "min-w-0 truncate text-fg-secondary" }, entry.target),
	el("span", { class: "ml-auto shrink-0 font-mono text-xs text-fg-quaternary" }, () => entry.version + (entry.rebuild ? "+" + entry.rebuild : "")));

const MAKES = [["packages", "Splits off"], ["services", "Services"], ["users", "Users"], ["setuid", "Setuid"], ["scripts", "Scripts"]];

const Panel = (data) => {
	const item = () => data.data;
	return el("div", { class: "divide-y" },
		Properties("Properties",
			Property("Status", StatusLabel(() => buildState(item().last_build))),
			Property("Version", el("span", { class: "font-mono text-xs" }, () => item().version + "-" + item().release)),
			Property("License", () => item().license),
			when(() => item().homepage, (homepage) => Property("Homepage", el("a", {
				class: "break-all text-link hover:underline", href: homepage, target: "_blank", rel: "noopener noreferrer"
			}, homepage.replace(/^https?:\/\/|\/$/g, "")))),
			when(() => item().update && item().update.error, (error) => Property("Updates", el("span", { class: "text-fg-tertiary" }, error))),
			when(() => item().last_build && item().last_build.created, (created) => Property("Last build", () => relTime(created))),
			...MAKES.map(([key, label]) => when(() => item().makes[key].join("\n"), (names) => Property(label, Chips(names.split("\n")))))),
		el("section", { class: "flex flex-col px-2 py-3" },
			el("h2", { class: "px-2 pb-1 text-xs font-medium text-fg-tertiary" }, "Published"),
			when(() => item().published.length > 0, () => list(() => byTarget(item().published), (entry) => entry.target, PublishedRow),
				() => el("p", { class: "px-2 text-fg-quaternary" }, "Not in any repository yet"))));
};

export const PackagePage = (name) => {
	const data = live(() => api.getPackage(name), REFRESH);
	const count = (number) => el("span", { class: "text-fg-quaternary" }, number);
	return Page({
		icon: Icons.Package,
		crumbs: [{ label: "Packages", href: "/admin" }, { label: name }],
		actions: [Button({ size: "sm", variant: "outline", onclick: () => askTune(name) }, Icons.Sparkles(), "Tune"), StartBuild(name)],
		panel: when(() => Boolean(data.data), () => Panel(data))
	}, Loaded(data, () => Column(
		Heading({ title: name, subtitle: () => data.data.summary }),
		when(() => data.data.error, (error) => Note({ tone: "danger", title: "The recipe is not valid" }, error)),
		Update(name, data),
		Tabs({ defaultValue: "recipe" },
			TabsList({ variant: "line", class: "w-full justify-start border-b" },
				...[["recipe", "Recipe"], ["files", ["Files ", count(() => Object.keys(data.data.files).length)]], ["builds", "Builds"], ["history", "History"]]
					.map(([value, label]) => TabsTrigger({ value, class: "flex-none" }, label))),
			TabsContent({ value: "recipe", class: "pt-3" }, Recipe(name, data)),
			TabsContent({ value: "files", class: "pt-3" }, FileList(name, data)),
			TabsContent({ value: "builds", class: "pt-3" }, Builds(name)),
			TabsContent({ value: "history", class: "pt-3" }, HistoryList(name))))));
};
