import { el } from "@nemanjan00/qrp";
import { copy } from "@nemanjan00/qrp/export";
import { Button, toast } from "@nemanjan00/qrp-shadcdn";
import { showError } from "@/utils/errors/index.js";

/** Shell commands with a copy button. */
export const RepoSetup = (text) => {
	const onclick = () => copy(text).then(() => toast.success("Copied")).catch(showError);
	return el("div", { class: "relative min-w-0" },
		el("pre", { class: "overflow-x-auto rounded-md border bg-muted/30 p-3 pr-20 font-mono text-xs leading-5" }, text),
		Button({ size: "xs", variant: "secondary", class: "absolute top-2 right-2", onclick }, "Copy"));
};
