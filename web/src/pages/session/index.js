import { el, list, state, when } from "@nemanjan00/qrp";
import { compact, relTime } from "@nemanjan00/qrp/format";
import { Button, Tabs, TabsContent, TabsList, TabsTrigger, Textarea, confirmDialog, toast } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { Activity } from "@/components/activity/index.js";
import { DiffView } from "@/components/diff-view/index.js";
import { Icons } from "@/components/icons/index.js";
import { Column, Heading, Loaded, Page, live } from "@/components/page/index.js";
import { Note, Properties, Property } from "@/components/properties/index.js";
import { Prose } from "@/components/prose/index.js";
import { StatusLabel } from "@/components/status-icon/index.js";
import { decodeText } from "@/utils/base64/index.js";
import { showError } from "@/utils/errors/index.js";

const KINDS = { import: "Import", tune: "Tune", update: "Update" };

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

const FileDiff = (name, before, after) => el("div", { class: "overflow-hidden rounded-xl border bg-level-1" },
	el("div", { class: "flex h-9 items-center border-b px-3 font-mono text-xs text-fg-tertiary" }, name), DiffView(before, after));

const Changes = (session) => el("div", { class: "flex flex-col gap-3" },
	FileDiff("package.yaml", () => session().original_manifest, () => session().manifest),
	when(() => session().original_overrides !== session().overrides,
		() => FileDiff("overrides.yaml", () => session().original_overrides, () => session().overrides)),
	list(() => changedFiles(session()), (name) => name,
		(name) => FileDiff("files/" + name, () => fileText(session().original_files[name]), () => fileText(session().files[name]))));

const Composer = (id, data) => {
	const form = state({ text: "", busy: false });
	const waiting = () => ["review", "applied"].includes(data.data.session.status);
	const send = () => {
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
	const onsubmit = (event) => {
		event.preventDefault();
		send();
	};
	const onkeydown = (event) => {
		if(event.key === "Enter" && (event.ctrlKey || event.metaKey) && form.text.trim() && waiting()) {
			event.preventDefault();
			send();
		}
	};
	return el("form", { class: "sticky bottom-4 z-20 flex items-end gap-2 rounded-xl border bg-popover p-2 shadow-lg", onsubmit },
		Textarea({
			bind: [form, "text"], rows: 1, onkeydown, "aria-label": "Message to the agent", disabled: () => !waiting(),
			placeholder: () => waiting() ? "Tell the agent what to do next" : "The agent is working",
			class: "min-h-8 border-0 bg-transparent shadow-none focus-visible:ring-0 dark:bg-transparent"
		}),
		Button({ type: "submit", size: "sm", disabled: () => !waiting() || form.busy || !form.text.trim() }, "Send"));
};

const Dependency = (session) => el("a", {
	href: "/admin/tuning/" + session.id, class: "flex h-7 items-center gap-2 rounded-md px-2 text-fg-secondary hover:bg-secondary"
},
StatusLabel(() => session.status),
el("span", { class: "min-w-0 flex-1 truncate font-mono text-xs" }, session.package),
el("span", { class: "text-xs text-fg-tertiary" }, session.published ? "published" : ""));

/** The recipes of packages this one needs, which have to be published before it. */
const Dependencies = (data) => el("section", { class: "flex flex-col px-2 py-3" },
	el("h2", { class: "px-2 pb-1 text-xs font-medium text-fg-tertiary" }, "Needs these packages"),
	list(() => data.data.needs, (session) => session.id + session.status + session.published, Dependency));

const Risks = (risks) => el("ul", { class: "list-disc pl-4" }, ...risks.map((risk) => el("li", {}, risk)));

/** What a person has to know before anything else on the page, also on a phone. */
const Attention = (data) => el("div", { class: "flex flex-col gap-2 empty:hidden" },
	when(() => data.data.session.needs_human, (text) => Note({ tone: "warning", title: "Needs your decision" }, Prose(text))),
	when(() => data.data.risks.join("\n"), (risks) => Note({ tone: "warning", title: "Look at these closely" }, Risks(risks.split("\n")))));

const Panel = (data) => {
	const session = () => data.data.session;
	return el("div", { class: "divide-y" },
		Properties("Session",
			Property("Status", StatusLabel(() => session().status)),
			Property("Package", el("a", { class: "text-link hover:underline", href: "/admin/packages/" + session().package }, session().package)),
			Property("Started", () => relTime(session().created)),
			Property("Model", el("span", { class: "font-mono text-xs" }, session().model)),
			Property("Tokens", () => compact(session().tokens))),
		el("section", { class: "flex flex-col px-2 py-3" },
			el("h2", { class: "px-2 pb-1 text-xs font-medium text-fg-tertiary" }, "Test builds"),
			list(() => session().builds, (build) => build, (build) => el("a", {
				href: "/admin/builds/" + build, class: "flex h-7 items-center gap-2 rounded-md px-2 font-mono text-xs text-fg-secondary hover:bg-secondary"
			}, Icons.Hammer({ class: "size-3.5 text-fg-quaternary" }), build)),
			when(() => session().builds.length === 0, () => el("p", { class: "px-2 text-fg-quaternary" }, "None yet"))),
		when(() => data.data.needs.length > 0, () => Dependencies(data)));
};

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
		title: "Discard this draft?", description: "The package keeps its current recipe.", confirmText: "Discard", destructive: true
	}).then((yes) => yes ? act("discard", "Discarded") : null);
	const apply = () => {
		const risks = data.data.risks;
		const publishes = session().publish;
		return confirmDialog({
			title: publishes ? "Apply and publish this draft?" : "Apply this draft?",
			description: el("span", { class: "flex flex-col gap-2 text-left" },
				el("span", {}, publishes
					? "It becomes the recipe, and is published if every target passes."
					: "It becomes the package's recipe. Nothing is published until you build it."),
				risks.length ? el("span", { class: "font-medium text-foreground" }, "Look at these closely") : null,
				...risks.map((risk) => el("span", {}, "• " + risk))),
			confirmText: publishes ? "Apply and publish" : "Apply"
		}).then((yes) => yes ? act("apply", "Draft applied") : null);
	};
	const publish = () => {
		const names = data.data.unpublished;
		const recipes = data.data.needs.concat({ package: session().package, risks: data.data.risks }).filter((one) => names.includes(one.package));
		return confirmDialog({
			title: "Publish " + names.length + " packages?",
			description: el("span", { class: "flex flex-col gap-3 text-left" },
				el("span", {}, "They are built again from their saved recipes and published in this order. It stops at the first one that fails."),
				...recipes.map((one) => el("span", { class: "flex flex-col gap-1 rounded-lg border px-3 py-2" },
					el("span", { class: "font-medium text-foreground" }, one.package),
					...one.risks.map((risk) => el("span", {}, "• " + risk))))),
			confirmText: "Publish"
		}).then((yes) => yes ? act("publish", "Publishing started") : null);
	};
	const publishable = () => is("applied") && data.data.needs.length > 0 && data.data.unpublished.length > 0 && data.data.needs.every((one) => one.saved);
	return Page({
		icon: Icons.Sparkles,
		crumbs: [{ label: "Tuning", href: "/admin/tuning" }, { label: () => data.data ? session().package : "Session" }],
		actions: [
			when(() => is("running"), () => Button({ size: "sm", variant: "outline", onclick: () => act("stop", "Stopping") }, Icons.Square(), "Stop")),
			when(() => is("review"), () => Button({ size: "sm", variant: "ghost", onclick: discard }, "Discard")),
			when(() => is("review") && changed(), () => Button({ size: "sm", onclick: apply }, Icons.Check(), () => session().publish ? "Apply and publish" : "Apply draft")),
			when(publishable, () => Button({ size: "sm", onclick: publish }, "Publish all")),
			when(() => is("applied"), () => Button({ size: "sm", variant: "outline", as: "a", href: "/admin/packages/" + session().package }, "Open package"))
		],
		panel: when(() => Boolean(data.data), () => Panel(data))
	}, Loaded(data, () => Column(
		Heading({ title: KINDS[session().kind] + " " + session().package, subtitle: () => session().goal }),
		Attention(data),
		when(() => session().summary, (text) => Note({ tone: "info", title: "Summary" }, Prose(text))),
		Tabs({ defaultValue: "activity" },
			TabsList({ variant: "line", class: "w-full justify-start border-b" },
				TabsTrigger({ value: "activity", class: "flex-none" }, "Activity"), TabsTrigger({ value: "changes", class: "flex-none" }, "Changes")),
			TabsContent({ value: "activity", class: "pt-3" }, Activity(() => session().events)),
			TabsContent({ value: "changes", class: "pt-3" }, Changes(session))),
		Composer(id, data))));
};
