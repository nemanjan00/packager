import { el, list, navigate, state, when } from "@nemanjan00/qrp";
import { relTime } from "@nemanjan00/qrp/format";
import { Button, confirmDialog, toast } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { Icons } from "@/components/icons/index.js";
import { LogViewer } from "@/components/log-viewer/index.js";
import { Loaded, Page, live } from "@/components/page/index.js";
import { Chip, Note, Properties, Property } from "@/components/properties/index.js";
import { PublishReview } from "@/components/publish-review/index.js";
import { StageBar } from "@/components/stage-bar/index.js";
import { StatusIcon, StatusLabel, buildState } from "@/components/status-icon/index.js";
import { span } from "@/utils/ago/index.js";
import { showError } from "@/utils/errors/index.js";

const ACTIVE = ["queued", "running"];
const TICK = 1000;

const took = (item, now) => {
	if(!item.started) {
		return "";
	}
	return span((item.finished ? new Date(item.finished) : now) - new Date(item.started));
};

// Open the log people most likely want: a failure, else something running.
const interesting = (build) => {
	const first = (status) => build.targets.find((target) => target.status === status);
	return (first("failed") || first("running") || build.targets[0]).id;
};

const TargetRow = (view, clock) => (target) => {
	const active = () => view.target === target.id;
	const fact = () => {
		if(target.kept_from) {
			return "kept";
		}
		return target.status === "running" ? target.stage : took(target, clock.now);
	};
	return el("button", {
		type: "button", "aria-current": () => active() ? "true" : null,
		class: () => "flex h-8 w-full items-center gap-2 rounded-md px-2 text-left hover:bg-secondary " + (active() ? "bg-tint" : ""),
		onclick: () => {
			view.target = target.id;
		}
	},
	StatusIcon(() => target.status),
	el("span", { class: () => "min-w-0 truncate " + (active() ? "text-foreground" : "text-fg-secondary") }, target.id),
	el("span", { class: "ml-auto shrink-0 text-xs text-fg-quaternary" }, fact));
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
	const publish = act(() => api.getReview(data.data.package, id).then((review) => confirmDialog({
		title: "Publish " + data.data.package + " " + data.data.version + "?", description: PublishReview(review), confirmText: "Publish"
	})).then((yes) => yes ? api.publishBuild(id).then(() => toast.success("Published")) : null));
	const tune = act(() => api.startSession({ kind: "tune", package: data.data.package, build: id })
		.then((session) => navigate("/admin/tuning/" + session.id)));
	const is = (...statuses) => Boolean(data.data) && statuses.includes(data.data.status);
	const official = () => Boolean(data.data) && !data.data.session;
	const action = (shown, props, ...label) => when(shown, () => Button({ size: "sm", disabled: () => view.busy, ...props }, ...label));
	return [
		action(() => is(...ACTIVE), { variant: "outline", onclick: act(() => api.cancelBuild(id)) }, Icons.Square(), "Cancel"),
		action(() => is("failed", "canceled"), { variant: "outline", onclick: act(() => api.rerunBuild(id, true).then(open)) }, Icons.RotateCw(), "Rerun failed"),
		action(() => Boolean(data.data) && !is(...ACTIVE), { variant: "ghost", onclick: act(() => api.rerunBuild(id, false).then(open)) }, Icons.RotateCw(), "Rerun all"),
		action(() => is("failed", "inconsistent") && official(), { onclick: tune }, Icons.Sparkles(), "Fix with AI"),
		action(() => is("passed") && official() && !data.data.published_at, { onclick: publish }, Icons.Upload(), "Publish")
	];
};

const Problems = (build) => el("div", { class: "flex shrink-0 flex-col gap-2 border-b p-3 empty:hidden" },
	when(() => build().error && build().status === "passed" ? build().error : null, (error) => Note({ tone: "warning", title: "Passed, with a problem" }, error)),
	when(() => build().differences.join("\n"), (text) => Note({ tone: "warning", title: "The packages differ between targets" },
		el("ul", { class: "list-disc pl-4" }, ...text.split("\n").map((line) => el("li", {}, line))))));

const Panel = (data, view, clock) => {
	const build = () => data.data;
	return el("div", { class: "divide-y" },
		Properties("Build",
			Property("Status", StatusLabel(() => buildState(build()))),
			Property("Package", el("a", { class: "text-link hover:underline", href: "/admin/packages/" + build().package }, build().package + " " + build().version)),
			Property("Why", () => build().reason),
			Property("Started", () => relTime(build().created)),
			Property("Took", () => took({ started: build().created, finished: build().finished }, clock.now)),
			when(() => build().commit, (commit) => Property("Recipe", Chip(Icons.GitCommitHorizontal({ class: "size-3" }), commit.slice(0, 8)))),
			when(() => build().source_commit, (commit) => Property("Commit", Chip(Icons.GitCommitHorizontal({ class: "size-3" }), commit.slice(0, 8)))),
			when(() => build().session, (session) => Property("Draft of", el("a", { class: "text-link hover:underline", href: "/admin/tuning/" + session }, "a tuning session")))),
		el("section", { class: "flex flex-col px-2 py-3" },
			el("h2", { class: "flex justify-between px-2 pb-1 text-xs font-medium text-fg-tertiary" }, "Targets",
				el("span", { class: "tabular-nums" }, () => build().targets.filter((target) => target.status === "passed").length + "/" + build().targets.length)),
			list(() => build().targets, (target) => target.id, TargetRow(view, clock))));
};

export const BuildPage = (id) => {
	const clock = state({ now: new Date() });
	const view = state({ target: "" });
	const data = live(() => api.getBuild(id).then((build) => {
		if(!view.target) {
			view.target = interesting(build);
		}
		clock.now = new Date();
		return build;
	}), TICK);
	const target = () => data.data.targets.find((item) => item.id === view.target) || data.data.targets[0];
	return Page({
		icon: Icons.Hammer,
		crumbs: [{ label: "Builds", href: "/admin/builds" }, { label: () => data.data ? data.data.package + " " + data.data.version : "Build" }],
		actions: Actions(id, data),
		panel: when(() => Boolean(data.data), () => Panel(data, view, clock))
	}, Loaded(data, () => el("div", { class: "flex h-[80svh] min-h-0 flex-col lg:h-full" },
		Problems(() => data.data),
		when(() => view.target, (name) => {
			const log = LogViewer(id, name);
			return el("div", { class: "flex min-h-0 flex-1 flex-col" },
				el("div", { class: "flex h-10 shrink-0 items-center gap-3 border-b px-4" },
					el("span", { class: "shrink-0 font-medium" }, name), StageBar(target, log.jump)),
				log.node);
		}))));
};
