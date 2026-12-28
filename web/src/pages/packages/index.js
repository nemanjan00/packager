import { el, list, navigate, when } from "@nemanjan00/qrp";
import { relTime } from "@nemanjan00/qrp/format";
import {
	Button, Card, CardContent, Table, TableBody, TableCell, TableHead, TableHeader, TableRow, promptDialog
} from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { Loaded, Nothing, Page, live } from "@/components/page/index.js";
import { StatusBadge } from "@/components/status-badge/index.js";

const askImport = () => {
	promptDialog({
		title: "Import a package",
		description: "The agent reads the Arch Linux recipe and the source, then drafts a manifest and test builds it. This can take a while.",
		fields: {
			name: { label: "Package name", placeholder: "jq", required: true },
			notes: { label: "Notes for the agent", placeholder: "Optional" }
		},
		submitText: "Import",
		onSubmit: (values) => api.startSession({ kind: "import", package: values.name.trim(), goal: values.notes || "" })
			.catch((error) => Promise.reject(new Error(error.data ? error.data.error : "The server cannot be reached")))
	}).then((session) => {
		if(session) {
			navigate("/admin/tuning/" + session.id);
		}
	});
};

const lastBuild = (item) => {
	return when(() => item.last_build && item.last_build.id, () => el("a", { class: "flex items-center gap-2", href: () => "/admin/builds/" + item.last_build.id },
		StatusBadge(() => item.last_build.status),
		el("span", { class: "text-muted-foreground" }, () => relTime(item.last_build.created))),
	() => el("span", { class: "text-muted-foreground" }, "Never built"));
};

const published = (item) => {
	const broken = item.published.filter((entry) => entry.check_error).length;
	if(item.published.length === 0) {
		return "Not published";
	}
	return item.published.length + (item.published.length === 1 ? " target" : " targets") + (broken ? ", " + broken + " broken" : "");
};

const PackageTable = (data) => {
	return Card(CardContent(Table(
		TableHeader(TableRow(TableHead("Package"), TableHead("Version"), TableHead("Last build"), TableHead("Published"))),
		TableBody(list(() => data.data, (item) => item.name, (item) => TableRow(
			TableCell(el("a", { class: "font-medium hover:underline", href: "/admin/packages/" + item.name }, item.name),
				el("div", { class: "text-xs text-muted-foreground" }, () => item.error || item.summary)),
			TableCell({ class: "tabular-nums" }, () => item.version + "-" + item.release),
			TableCell(lastBuild(item)),
			TableCell(() => published(item))))))));
};

export const PackagesPage = () => {
	const data = live(api.getPackages);
	return Page({
		title: "Packages",
		description: "One manifest each, built for every distro",
		actions: [Button({ size: "sm", onclick: askImport }, "Import package")]
	}, Loaded(data, () => when(() => data.data.length > 0, () => PackageTable(data), () => Nothing({
		title: "No packages yet", description: "Import one to get started.", action: Button({ onclick: askImport }, "Import package")
	}))));
};
