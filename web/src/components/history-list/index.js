import { el, list, state, when } from "@nemanjan00/qrp";
import { relTime } from "@nemanjan00/qrp/format";
import { resource } from "@nemanjan00/qrp/resource";
import api from "@/services/api/index.js";
import { CommandLine } from "@/components/command-line/index.js";
import { Icons } from "@/components/icons/index.js";
import { Loaded, Section } from "@/components/page/index.js";
import { Chip } from "@/components/properties/index.js";

const lineClass = (line) => {
	if(line.startsWith("+") && !line.startsWith("+++")) {
		return "bg-state-passed/10 text-foreground";
	}
	if(line.startsWith("-") && !line.startsWith("---")) {
		return "bg-state-failed/10 text-foreground";
	}
	return "text-fg-tertiary";
};

const Patch = (id) => {
	const data = resource(() => api.getCommit(id));
	return Loaded(data, () => el("pre", { class: "max-w-full overflow-x-auto border-t bg-level-1 py-2 font-mono text-xs leading-5" },
		...data.data.diff.replace(/\n$/, "").split("\n").map((line) => el("div", { class: "min-w-max px-3 " + lineClass(line) }, line || "\u00a0"))));
};

const CommitRow = (commit) => {
	const view = state({ open: false });
	const ontoggle = (event) => {
		view.open = event.currentTarget.open;
	};
	return el("details", { class: "group min-w-0 border-b last:border-b-0", ontoggle },
		el("summary", { class: "flex h-9 min-w-0 items-center gap-3 px-3 hover:bg-secondary" },
			Icons.ChevronRight({ class: "size-3.5 shrink-0 text-fg-quaternary transition-transform group-open:rotate-90" }),
			el("span", { class: "truncate font-medium text-fg-secondary" }, commit.subject),
			el("span", { class: "truncate text-xs text-fg-quaternary" }, commit.author),
			el("span", { class: "ml-auto flex shrink-0 items-center gap-3 text-xs text-fg-quaternary" }, Chip(commit.id.slice(0, 8)), relTime(commit.time))),
		when(() => view.open, () => Patch(commit.id)));
};

/** Every saved version of a package's recipe, and how to clone them. */
export const HistoryList = (name) => {
	const data = resource(() => api.getHistory(name));
	return el("div", { class: "flex flex-col gap-6" },
		el("div", { class: "overflow-hidden rounded-xl border" }, Loaded(data, () => el("div", {}, list(() => data.data, (commit) => commit.id, CommitRow)))),
		Section("Work on recipes with git. The admin token is the password.", CommandLine("git clone " + location.origin + "/recipes.git")));
};
