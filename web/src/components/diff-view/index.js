import { el } from "@nemanjan00/qrp";
import { textDiff } from "@/utils/text-diff/index.js";

const STYLES = {
	same: "text-muted-foreground",
	add: "bg-success/15 text-foreground",
	remove: "bg-destructive/15 text-foreground",
	skip: "text-muted-foreground/60"
};

const SIGNS = { same: "  ", add: "+ ", remove: "- ", skip: "  " };

/**
 * @param {() => string} before
 * @param {() => string} after
 */
export const DiffView = (before, after) => {
	return el("pre", { class: "max-w-full overflow-x-auto rounded-md border py-2 font-mono text-xs leading-5" }, () => {
		if(before() === after()) {
			return el("div", { class: "px-3 text-muted-foreground" }, "No changes");
		}
		return textDiff(before(), after()).map((line) => {
			return el("div", { class: "min-w-max px-3 " + STYLES[line.kind] }, SIGNS[line.kind] + line.text);
		});
	});
};
