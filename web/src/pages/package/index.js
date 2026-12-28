import { el, list, navigate, onChange, state, when } from "@nemanjan00/qrp";
import { relTime } from "@nemanjan00/qrp/format";
import { resource } from "@nemanjan00/qrp/resource";
import {
	Button, Card, CardAction, CardContent, CardDescription, CardHeader, CardTitle, Checkbox, Label, Table, TableBody, TableCell,
	TableHead, TableHeader, TableRow, Tabs, TabsContent, TabsList, TabsTrigger, promptDialog, toast
} from "@nemanjan00/qrp-shadcdn";
import { Alert, AlertDescription, AlertTitle } from "@nemanjan00/qrp-shadcdn/reui/alert";
import api from "@/services/api/index.js";
import { BuildTable } from "@/components/build-table/index.js";
import { CodeEditor } from "@/components/code-editor/index.js";
import { FileList } from "@/components/file-list/index.js";
import { HistoryList } from "@/components/history-list/index.js";
import { Loaded, Nothing, Page, live } from "@/components/page/index.js";
import { StatusBadge } from "@/components/status-badge/index.js";
import { TargetPicker } from "@/components/target-picker/index.js";
import { showError } from "@/utils/errors/index.js";

const askTune = (name) => {
	promptDialog({
		title: "Tune " + name,
		description: "The agent edits a draft and rebuilds until it passes.",
		fields: { goal: { label: "What should it do?", placeholder: "Make it build everywhere" } },
		submitText: "Start",
		onSubmit: (values) => api.startSession({ kind: "tune", package: name, goal: values.goal || "" })
			.catch((error) => Promise.reject(new Error(error.data ? error.data.error : "The server cannot be reached")))
	}).then((session) => {
		if(session) {
			navigate("/admin/tuning/" + session.id);
		}
	});
};

const Manifest = (name, data) => {
	const draft = state({ base: data.data.manifest, text: data.data.manifest, busy: false });
	const dirty = () => draft.text !== draft.base;
	// Follow outside changes, such as a saved tuning session, unless there are local edits.
	onChange(() => data.data.manifest, (text) => {
		if(!dirty()) {
			draft.base = text;
			draft.text = text;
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
	const revert = () => {
		draft.base = data.data.manifest;
		draft.text = data.data.manifest;
	};
	return Card(
		CardHeader(CardTitle("Manifest"), CardDescription("Checked when you save"),
			CardAction({ class: "flex gap-2" },
				Button({ size: "sm", variant: "ghost", disabled: () => !dirty(), onclick: revert }, "Revert"),
				Button({ size: "sm", disabled: () => !dirty() || draft.busy, onclick: save }, "Save"))),
		CardContent(CodeEditor({ bind: [draft, "text"], label: "Manifest", class: "h-[65vh]" })));
};

const StartBuild = (name) => {
	const targets = resource(() => api.getTargets().then((all) => {
		all.forEach((target) => {
			choice.picked[target.id] = target.native;
		});
		return all;
	}));
	const choice = state({ picked: {}, publish: false, busy: false });
	const picked = () => Object.keys(choice.picked).filter((id) => choice.picked[id]);
	const start = () => {
		choice.busy = true;
		api.startBuild({ package: name, targets: picked(), publish: choice.publish })
			.then((build) => navigate("/admin/builds/" + build.id))
			.catch(showError)
			.finally(() => {
				choice.busy = false;
			});
	};
	return Card(
		CardHeader(CardTitle("New build"), CardDescription("Builds the saved manifest")),
		CardContent({ class: "flex flex-col gap-4" },
			Loaded(targets, () => TargetPicker(() => targets.data, choice)),
			el("div", { class: "flex items-center gap-2" },
				Checkbox({ id: "publish", checked: [choice, "publish"] }),
				Label({ for: "publish", class: "font-normal" }, "Publish if everything passes")),
			Button({ disabled: () => choice.busy || picked().length === 0, onclick: start }, () => "Build " + picked().length + " targets")));
};

const PublishedList = (data) => {
	return Card(CardContent(when(() => data.data.published.length > 0, () => Table(
		TableHeader(TableRow(TableHead("Target"), TableHead("Version"), TableHead("Published"), TableHead("Last check"))),
		TableBody(list(() => data.data.published, (entry) => entry.target, (entry) => TableRow(
			TableCell({ class: "font-medium" }, entry.target),
			TableCell(el("a", { class: "tabular-nums hover:underline", href: () => "/admin/builds/" + entry.build },
				() => entry.version + "-" + entry.release + (entry.rebuild ? " rebuild " + entry.rebuild : ""))),
			TableCell({ class: "text-muted-foreground" }, () => relTime(entry.published_at)),
			TableCell(when(() => entry.checked_at ? (entry.check_error ? "failed" : "passed") : null,
				() => StatusBadge(() => entry.check_error ? "failed" : "passed"),
				() => el("span", { class: "text-muted-foreground" }, "Not yet"))))))),
	() => Nothing({ title: "Nothing published", description: "Publish a passed build to put it in the repositories." }))));
};

const Builds = (name) => {
	const builds = live(() => api.getPackageBuilds(name));
	return Card(CardContent(Loaded(builds, () => when(() => builds.data.length > 0,
		() => BuildTable(() => builds.data),
		() => Nothing({ title: "No builds yet", description: "Pick targets and start one." })))));
};

export const PackagePage = (name) => {
	const data = live(() => api.getPackage(name), 5000);
	return Page({
		title: name,
		description: () => data.data ? data.data.summary : "",
		actions: [Button({ size: "sm", variant: "outline", onclick: () => askTune(name) }, "Tune with AI")]
	}, Loaded(data, () => el("div", { class: "flex min-w-0 flex-col gap-6" },
		when(() => data.data.error, (error) => Alert({ variant: "destructive" }, AlertTitle("The manifest is not valid"), AlertDescription(error))),
		Tabs({ defaultValue: "manifest" },
			TabsList(TabsTrigger({ value: "manifest" }, "Manifest"), TabsTrigger({ value: "files" }, "Files"), TabsTrigger({ value: "history" }, "History"), TabsTrigger({ value: "builds" }, "Builds"),
				TabsTrigger({ value: "published" }, "Published")),
			TabsContent({ value: "manifest" }, el("div", { class: "grid items-start gap-4 lg:grid-cols-[minmax(0,1fr)_22rem]" },
				Manifest(name, data), StartBuild(name))),
			TabsContent({ value: "files" }, FileList(name, data)),
			TabsContent({ value: "history" }, HistoryList(name)),
			TabsContent({ value: "builds" }, Builds(name)),
			TabsContent({ value: "published" }, PublishedList(data))))));
};
