import { el } from "@nemanjan00/qrp";

/** A titled group in the right-hand panel. */
export const Properties = (title, ...rows) => el("section", { class: "flex flex-col gap-0.5 px-4 py-3" },
	el("h2", { class: "pb-1 text-xs font-medium text-fg-tertiary" }, title), ...rows);

export const Property = (label, value) => el("div", { class: "grid min-h-7 grid-cols-[6rem_minmax(0,1fr)] items-start gap-2 py-1" },
	el("span", { class: "text-fg-tertiary" }, label), el("span", { class: "min-w-0 break-words text-fg-secondary" }, value));

/** A small box for names and codes. */
export const Chip = (...children) => el("span", {
	class: "inline-flex max-w-full items-center gap-1 truncate rounded-sm border px-1.5 font-mono text-xs leading-5 text-fg-secondary"
}, ...children);

export const Chips = (texts) => el("span", { class: "flex flex-wrap gap-1" }, ...texts.map((text) => Chip(text)));

const TONES = {
	warning: "border-state-warning/40 bg-state-warning/5",
	danger: "border-state-failed/40 bg-state-failed/5",
	info: "border-link/40 bg-tint",
	quiet: "bg-level-1"
};

/**
 * A bordered note.
 * @param {{ tone: "warning"|"danger"|"info"|"quiet", title: string }} options
 */
export const Note = (options, ...children) => el("div", { class: "flex min-w-0 flex-col gap-1 rounded-lg border px-3 py-2.5 " + TONES[options.tone], role: "status" },
	el("span", { class: "font-medium" }, options.title), el("div", { class: "text-fg-secondary break-words" }, ...children));
