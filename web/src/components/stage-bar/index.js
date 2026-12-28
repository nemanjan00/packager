import { el } from "@nemanjan00/qrp";
import { Icons } from "@/components/icons/index.js";
import { StatusIcon } from "@/components/status-icon/index.js";

const STAGES = ["toolchain", "resolve", "install", "build", "scan", "pack", "test"];

const stageState = (target, stage) => {
	const at = STAGES.indexOf(target.stage);
	const own = STAGES.indexOf(stage);
	if(target.status === "passed" || own < at) {
		return "passed";
	}
	return own === at ? target.status : "none";
};

/**
 * The steps of one target's build. Clicking one goes to its place in the log.
 * @param {() => object} target
 * @param {(stage: string) => void} jump
 */
export const StageBar = (target, jump) => el("div", { class: "flex min-w-0 items-center gap-1 overflow-x-auto", "aria-label": "Stages" },
	...STAGES.flatMap((stage, at) => [
		at > 0 ? Icons.ChevronRight({ class: "size-3 shrink-0 text-fg-quaternary" }) : null,
		el("button", {
			type: "button", onclick: () => jump(stage),
			class: () => "flex h-6 shrink-0 items-center gap-1.5 rounded-md px-1.5 text-xs hover:bg-secondary "
				+ (stageState(target(), stage) === "none" ? "text-fg-quaternary" : "text-fg-secondary")
		}, StatusIcon(() => stageState(target(), stage)), stage)
	]));
