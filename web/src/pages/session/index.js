import { el, list, state, when } from "@nemanjan00/qrp";
import { stickToBottom } from "@nemanjan00/qrp/behaviors/stick-to-bottom";
import { compact } from "@nemanjan00/qrp/format";
import {
	Button, Card, CardContent, CardDescription, CardHeader, CardTitle, Textarea, confirmDialog, toast
} from "@nemanjan00/qrp-shadcdn";
import { Alert, AlertDescription, AlertTitle } from "@nemanjan00/qrp-shadcdn/reui/alert";
import api from "@/services/api/index.js";
import { DiffView } from "@/components/diff-view/index.js";
import { Loaded, Page, live } from "@/components/page/index.js";
import { StatusBadge } from "@/components/status-badge/index.js";
import { showError } from "@/utils/errors/index.js";
import { decodeText } from "@/utils/base64/index.js";

const SPEECH = { user: "You", assistant: "Agent" };

const shortArguments = (text) => {
	const flat = text.replace(/\s+/g, " ");
	return flat.length > 140 ? flat.slice(0, 140) + "…" : flat;
};

const EventRow = (event) => {
	if(SPEECH[event.kind]) {
		return el("div", { class: "flex shrink-0 flex-col gap-0.5 rounded-md bg-muted/50 p-3 text-sm" },
			el("span", { class: "text-xs font-medium text-muted-foreground" }, SPEECH[event.kind]),
			el("p", { class: "break-words whitespace-pre-wrap" }, event.text));
	}
	if(event.kind === "error" && !event.name) {
		return el("p", { class: "shrink-0 text-sm text-destructive", role: "status" }, event.text);
	}
	if(event.kind === "call") {
		return el("p", { class: "shrink-0 truncate font-mono text-xs text-muted-foreground" },
			el("span", { class: "font-semibold text-foreground" }, event.name), " ", shortArguments(event.text));
	}
	return el("details", { class: "min-w-0 shrink-0 pl-3 text-xs" },
		el("summary", { class: "cursor-pointer " + (event.kind === "error" ? "text-destructive" : "text-muted-foreground") },
			event.kind === "error" ? "refused or failed" : "result"),
		el("pre", { class: "mt-1 max-h-80 overflow-auto rounded-md border p-2 font-mono leading-5" }, event.text));
};

const Transcript = (session) => {
	const scroller = el("div", { class: "flex h-[60vh] flex-col gap-2 overflow-y-auto pr-1", tabindex: "0", role: "log", "aria-label": "Transcript" },
		list(() => session().events.map((event, index) => ({ ...event, index })), (event) => event.index, EventRow));
	stickToBottom(scroller);
	return scroller;
};

const changedFiles = (session) => {
	const names = Object.keys({ ...session.original_files, ...session.files });
	return names.filter((name) => session.original_files[name] !== session.files[name]).sort();
};

const fileText = (content) => {
	if(content === undefined) {
		return "";
	}
	const text = decodeText(content);
	return text === null ? "(binary file)" : text;
};

const FileDiffs = (session) => list(() => changedFiles(session()), (name) => name, (name) => el("div", { class: "flex flex-col gap-3" },
	el("p", { class: "font-mono text-xs text-muted-foreground" }, "files/" + name),
	DiffView(() => fileText(session().original_files[name]), () => fileText(session().files[name]))));

const Composer = (id, data) => {
	const form = state({ text: "", busy: false });
	const onsubmit = (event) => {
		event.preventDefault();
		form.busy = true;
		api.sendMessage(id, form.text)
			.then(() => {
				form.text = "";
				return data.reload();
			})
			.catch(showError)
			.finally(() => {
				form.busy = false;
			});
	};
	const waiting = () => ["review", "applied"].includes(data.data.session.status);
	return el("form", { class: "flex items-end gap-2", onsubmit },
		Textarea({ bind: [form, "text"], rows: 2, "aria-label": "Message to the agent", placeholder: "Tell the agent what to do next", disabled: () => !waiting() }),
		Button({ type: "submit", disabled: () => !waiting() || form.busy || !form.text.trim() }, "Send"));
};

const Outcome = (session, data) => el("div", { class: "flex flex-col gap-3 empty:hidden" },
	when(() => session().needs_human, (text) => Alert({ variant: "warning" }, AlertTitle("Needs your decision"), AlertDescription(text))),
	when(() => session().summary, (text) => Alert({ variant: "default" }, AlertTitle("Summary"),
		AlertDescription(el("p", { class: "whitespace-pre-wrap" }, text)))),
	when(() => data.data.risks.join("\n"), (risks) => Alert({ variant: "warning" }, AlertTitle("Look at these closely"),
		AlertDescription(el("ul", { class: "list-disc pl-4" }, ...risks.split("\n").map((risk) => el("li", {}, risk)))))));

export const SessionPage = (id) => {
	const data = live(() => api.getSession(id));
	const session = () => data.data.session;
	const is = (status) => Boolean(data.data) && session().status === status;
	const changed = () => session().manifest !== session().base_manifest || session().overrides !== session().base_overrides
		|| JSON.stringify(session().files) !== JSON.stringify(session().base_files);
	const act = (action, message) => api.sessionAction(id, action)
		.then(() => {
			toast.success(message);
			return data.reload();
		})
		.catch(showError);
	const discard = () => confirmDialog({
		title: "Discard this draft?", description: "The package keeps its current manifest.", confirmText: "Discard", destructive: true
	}).then((yes) => yes ? act("discard", "Discarded") : null);
	return Page({
		title: [() => data.data ? session().package : "Session", when(() => Boolean(data.data), () => StatusBadge(() => session().status))],
		description: () => data.data ? session().model + ", " + compact(session().tokens) + " tokens" : "",
		actions: [
			when(() => is("running"), () => Button({ size: "sm", variant: "outline", onclick: () => act("stop", "Stopping") }, "Stop")),
			when(() => is("review"), () => Button({ size: "sm", variant: "outline", onclick: discard }, "Discard")),
			when(() => is("review") && changed(), () => Button({ size: "sm", onclick: () => act("apply", "Draft applied") }, "Apply draft")),
			when(() => is("applied"), () => Button({ size: "sm", as: "a", href: "/admin/packages/" + session().package }, "Open package"))
		]
	}, Loaded(data, () => el("div", { class: "grid items-start gap-4 xl:grid-cols-2" },
		Card(CardHeader(CardTitle("Agent"), CardDescription(() => session().goal || "Import")),
			CardContent({ class: "flex flex-col gap-4" }, Transcript(session), Composer(id, data))),
		el("div", { class: "flex min-w-0 flex-col gap-4" },
			Outcome(session, data),
			Card(CardHeader(CardTitle("Changes"), CardDescription("Compared with the start of the session")),
				CardContent({ class: "flex flex-col gap-3" },
					el("p", { class: "font-mono text-xs text-muted-foreground" }, "package.yaml"),
					DiffView(() => session().original_manifest, () => session().manifest),
					el("p", { class: "font-mono text-xs text-muted-foreground" }, "overrides.yaml"),
					DiffView(() => session().original_overrides, () => session().overrides),
					FileDiffs(session))),
			Card(CardHeader(CardTitle("Test builds")),
				CardContent({ class: "flex flex-col gap-1 text-sm" }, list(() => session().builds, (build) => build,
					(build) => el("a", { class: "font-mono text-xs hover:underline", href: "/admin/builds/" + build }, build)),
				when(() => session().builds.length === 0, () => el("p", { class: "text-muted-foreground" }, "None yet"))))))));
};
