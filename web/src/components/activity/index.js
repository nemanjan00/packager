import { el, list, state, when } from "@nemanjan00/qrp";
import { Icons } from "@/components/icons/index.js";
import { Prose } from "@/components/prose/index.js";
import { ago } from "@/utils/ago/index.js";
import { pairEvents } from "@/utils/pair-events/index.js";

const LIMIT = 160;

const brief = (text) => {
	const flat = text.replace(/\s+/g, " ").replace(/^\{\s*|\s*\}$/g, "");
	return flat.length > LIMIT ? flat.slice(0, LIMIT) + "…" : flat;
};

const Rail = (icon, ...children) => el("div", { class: "relative flex gap-3 py-1.5" },
	el("div", { class: "relative z-10 flex size-5 shrink-0 items-center justify-center rounded-full border bg-background text-fg-tertiary [&_svg]:size-3" }, icon),
	el("div", { class: "min-w-0 flex-1" }, ...children));

const Speech = (step, who, icon, box) => Rail(icon,
	el("div", { class: "flex h-5 items-center gap-2 text-xs text-fg-tertiary" }, who, el("span", { class: "ml-auto text-fg-quaternary" }, ago(step.time))),
	el("div", { class: "mt-1 rounded-lg border px-3 py-2 break-words " + box }, Prose(step.text)));

const callState = (step) => {
	if(step.output === undefined) {
		return el("span", { class: "text-state-running animate-state" }, "running");
	}
	return step.failed ? el("span", { class: "text-state-failed" }, "refused") : el("span", {}, "ok");
};

const Call = (step) => {
	const view = state({ open: false });
	return Rail(Icons.Wrench(), el("details", {
		class: "group min-w-0",
		ontoggle: (event) => {
			view.open = event.currentTarget.open;
		}
	},
	el("summary", { class: "flex h-5 min-w-0 items-center gap-2 font-mono text-xs" },
		Icons.ChevronRight({ class: "size-3 shrink-0 text-fg-quaternary transition-transform group-open:rotate-90" }),
		el("span", { class: "shrink-0 text-fg-secondary" }, step.name),
		el("span", { class: "min-w-0 truncate text-fg-quaternary" }, brief(step.text)),
		el("span", { class: "ml-auto shrink-0 text-fg-quaternary" }, callState(step))),
	when(() => view.open, () => el("div", { class: "mt-2 flex flex-col gap-2" },
		el("pre", { class: "max-h-60 overflow-auto rounded-lg border bg-level-1 p-3 font-mono text-xs leading-5 whitespace-pre-wrap text-fg-tertiary" }, step.text),
		el("pre", { class: "max-h-96 overflow-auto rounded-lg border bg-level-1 p-3 font-mono text-xs leading-5 text-fg-secondary" }, step.output || "Still running")))));
};

const Step = (step) => {
	if(step.kind === "call") {
		return Call(step);
	}
	if(step.kind === "user") {
		return Speech(step, "You", Icons.MessageSquare(), "bg-level-1");
	}
	if(step.kind === "assistant") {
		return Speech(step, "Agent", Icons.CornerDownRight(), "border-link/30 bg-tint");
	}
	return Rail(Icons.CircleAlert({ class: "text-state-failed" }), el("p", { class: "text-state-failed" }, step.text || step.output));
};

/** What the agent did, as a timeline. A step's key changes when its result arrives. */
export const Activity = (events) => el("div", { class: "relative" },
	el("div", { class: "absolute top-3 bottom-3 left-2.5 w-px bg-border", "aria-hidden": "true" }),
	list(() => pairEvents(events()), (step) => step.index + (step.output === undefined ? "" : "/done"), Step));
