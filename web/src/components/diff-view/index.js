import { el } from "@nemanjan00/qrp";
import { textDiff } from "@/utils/text-diff/index.js";

const STYLES = {
	same: "text-fg-tertiary",
	add: "bg-state-passed/10 text-foreground",
	remove: "bg-state-failed/10 text-foreground",
	skip: "text-fg-quaternary"
};

const SIGNS = { same: "  ", add: "+ ", remove: "- ", skip: "  " };

/**
 * @param {() => string} before
 * @param {() => string} after
 */
export const DiffView = (before, after) => {
	return el("pre", { class: "max-w-full overflow-x-auto py-2 font-mono text-xs leading-5" }, () => {
		if(before() === after()) {
			return el("div", { class: "px-3 text-fg-quaternary" }, "No changes");
		}
		return textDiff(before(), after()).map((line) => {
			return el("div", { class: "min-w-max px-3 " + STYLES[line.kind] }, SIGNS[line.kind] + line.text);
		});
	});
};
