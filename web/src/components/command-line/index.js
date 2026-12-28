import { el, state } from "@nemanjan00/qrp";
import { copy } from "@nemanjan00/qrp/export";
import { Button } from "@nemanjan00/qrp-shadcdn";
import { Icons } from "@/components/icons/index.js";
import { showError } from "@/utils/errors/index.js";

const SHOWN = 1500;

/** Shell commands in a box, with a copy button. */
export const CommandLine = (text) => {
	const view = state({ copied: false });
	const onclick = () => copy(text).then(() => {
		view.copied = true;
		setTimeout(() => {
			view.copied = false;
		}, SHOWN);
	}).catch(showError);
	return el("div", { class: "group relative min-w-0 rounded-lg border bg-level-1" },
		el("pre", { class: "overflow-x-auto px-3 py-2.5 pr-12 font-mono text-xs leading-5 text-fg-secondary" }, text),
		Button({ size: "icon-sm", variant: "ghost", class: "absolute top-1.5 right-1.5 bg-level-1 text-fg-tertiary", "aria-label": "Copy", onclick },
			() => view.copied ? Icons.Check({ class: "text-state-passed" }) : Icons.Copy()));
};
