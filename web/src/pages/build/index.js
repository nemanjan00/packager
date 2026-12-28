import { el, list, navigate, state, when } from "@nemanjan00/qrp";
import { duration, relTime } from "@nemanjan00/qrp/format";
import { Button, Card, CardContent, CardHeader, CardTitle, confirmDialog, toast } from "@nemanjan00/qrp-shadcdn";
import { Alert, AlertDescription, AlertTitle } from "@nemanjan00/qrp-shadcdn/reui/alert";
import api from "@/services/api/index.js";
import { LogViewer } from "@/components/log-viewer/index.js";
import { Loaded, Page, live } from "@/components/page/index.js";
import { StatusBadge } from "@/components/status-badge/index.js";
import { showError } from "@/utils/errors/index.js";

const ACTIVE = ["queued", "running"];

const took = (target) => {
	if(target.kept_from) {
		return "kept from an earlier build";
	}
	if(!target.started) {
		return "";
	}
	const end = target.finished ? new Date(target.finished) : new Date();
	return duration(end - new Date(target.started));
};

const TargetRow = (view) => (target) => {
	const active = () => view.target === target.id;
	return el("button", {
		type: "button",
		class: () => "flex w-full items-center justify-between gap-2 rounded-md px-2 py-1.5 text-left text-sm outline-none hover:bg-muted focus-visible:ring-2 focus-visible:ring-ring "
			+ (active() ? "bg-muted dark:bg-muted/50" : ""),
		"aria-current": () => active() ? "true" : null,
		onclick: () => {
			view.target = target.id;
		}
	},
	el("span", { class: "flex min-w-0 flex-col" },
		el("span", { class: "truncate font-medium" }, target.id),
		el("span", { class: "text-xs text-muted-foreground" }, () => [target.status === "running" ? target.stage : "", took(target)].filter(Boolean).join(", "))),
	StatusBadge(() => target.status));
};

// Open the log people most likely want: a failure, else something running.
const interesting = (build) => {
	const first = (status) => build.targets.find((target) => target.status === status);
	return (first("failed") || first("running") || build.targets[0]).id;
};

const Actions = (id, data) => {
	const view = state({ busy: false });
	const act = (work) => () => {
		view.busy = true;
		return work().catch(showError).finally(() => {
			view.busy = false;
			data.reload();
		});
	};
	const open = (build) => navigate("/admin/builds/" + build.id);
	const publish = act(() => confirmDialog({
		title: "Publish this build?", description: "The packages go into the public repositories.", confirmText: "Publish"
	}).then((yes) => {
		return yes ? api.publishBuild(id).then(() => toast.success("Published")) : null;
	}));
	const tune = act(() => api.startSession({ kind: "tune", package: data.data.package, build: id })
		.then((session) => navigate("/admin/tuning/" + session.id)));
	const is = (...statuses) => data.data && statuses.includes(data.data.status);
	const action = (shown, props, label) => when(shown, () => Button({ size: "sm", disabled: () => view.busy, ...props }, label));
	const official = () => data.data && !data.data.session;
	return [
		action(() => is(...ACTIVE), { variant: "outline", onclick: act(() => api.cancelBuild(id)) }, "Cancel"),
		action(() => is("failed", "canceled"), { variant: "outline", onclick: act(() => api.rerunBuild(id, true).then(open)) }, "Rerun failed"),
		action(() => data.data && !is(...ACTIVE), { variant: "outline", onclick: act(() => api.rerunBuild(id, false).then(open)) }, "Rerun all"),
		action(() => is("failed", "inconsistent") && official(), { onclick: tune }, "Fix with AI"),
		action(() => is("passed") && official() && !data.data.published_at, { onclick: publish }, "Publish")
	];
};

const Notices = (data) => el("div", { class: "flex flex-col gap-3 empty:hidden" },
	when(() => data.data.session, (session) => Alert({ variant: "info" },
		AlertTitle("Tuning draft"),
		AlertDescription("Draft builds cannot be published. ", el("a", { class: "underline underline-offset-4", href: "/admin/tuning/" + session }, "Open the session")))),
	when(() => data.data.error && data.data.status === "passed" ? data.data.error : null,
		(error) => Alert({ variant: "warning" }, AlertTitle("Passed, with a problem"), AlertDescription(error))),
	when(() => data.data.differences.join("\n"), (differences) => Alert({ variant: "warning" },
		AlertTitle("The packages differ between targets"),
		AlertDescription(el("ul", { class: "list-disc pl-4" }, ...differences.split("\n").map((line) => el("li", {}, line)))))),
	null);

export const BuildPage = (id) => {
	const data = live(() => api.getBuild(id));
	return Page({
		title: [() => data.data ? data.data.package + " " + data.data.version : "Build",
			when(() => Boolean(data.data), () => StatusBadge(() => data.data.published_at ? "published" : data.data.status))],
		description: () => data.data ? "Started " + relTime(data.data.created) + ", " + data.data.reason : "",
		actions: Actions(id, data)
	}, Loaded(data, () => {
		const view = state({ target: interesting(data.data) });
		return el("div", { class: "flex min-w-0 flex-col gap-4" },
			Notices(data),
			el("div", { class: "grid items-start gap-4 lg:grid-cols-[20rem_minmax(0,1fr)]" },
				Card(CardHeader(CardTitle("Targets")),
					CardContent({ class: "flex flex-col gap-1" }, list(() => data.data.targets, (target) => target.id, TargetRow(view)))),
				Card(CardHeader(CardTitle(() => view.target)),
					CardContent(when(() => view.target, (target) => LogViewer(id, target))))));
	}));
};
