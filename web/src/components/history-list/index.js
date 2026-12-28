import { el, list, state, when } from "@nemanjan00/qrp";
import { relTime } from "@nemanjan00/qrp/format";
import { resource } from "@nemanjan00/qrp/resource";
import { Card, CardContent, CardDescription, CardHeader, CardTitle } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { Loaded } from "@/components/page/index.js";
import { RepoSetup } from "@/components/repo-setup/index.js";

const lineClass = (line) => {
	if(line.startsWith("+") && !line.startsWith("+++")) {
		return "bg-success/15";
	}
	if(line.startsWith("-") && !line.startsWith("---")) {
		return "bg-destructive/15";
	}
	return "text-muted-foreground";
};

const Patch = (id) => {
	const data = resource(() => api.getCommit(id));
	return Loaded(data, () => el("pre", { class: "max-w-full overflow-x-auto rounded-md border py-2 font-mono text-xs leading-5" },
		...data.data.diff.replace(/\n$/, "").split("\n").map((line) => el("div", { class: "min-w-max px-3 " + lineClass(line) }, line || "\u00a0"))));
};

const CommitRow = (commit) => {
	const view = state({ open: false });
	const ontoggle = (event) => {
		view.open = event.currentTarget.open;
	};
	return el("details", { class: "min-w-0 border-b py-2 last:border-b-0", ontoggle },
		el("summary", { class: "cursor-pointer text-sm" },
			el("span", { class: "font-medium" }, commit.subject), " ",
			el("span", { class: "text-xs text-muted-foreground" }, commit.author + ", " + relTime(commit.time) + ", " + commit.id.slice(0, 8))),
		el("div", { class: "pt-2" }, when(() => view.open, () => Patch(commit.id))));
};

/** Every saved version of a package's recipe, and how to clone them. */
export const HistoryList = (name) => {
	const data = resource(() => api.getHistory(name));
	return Card(
		CardHeader(CardTitle("History"), CardDescription("Every save is a commit. Push with the admin token as password.")),
		CardContent({ class: "flex flex-col gap-4" },
			RepoSetup("git clone " + location.origin + "/recipes.git"),
			Loaded(data, () => el("div", {}, list(() => data.data, (commit) => commit.id, CommitRow)))));
};
