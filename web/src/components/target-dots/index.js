import { el, list } from "@nemanjan00/qrp";
import { stateLabel } from "@/components/status-icon/index.js";

const COLORS = {
	queued: "bg-level-3",
	running: "bg-state-running animate-state",
	passed: "bg-state-passed",
	failed: "bg-state-failed",
	canceled: "bg-fg-quaternary"
};

/** One small mark per target, so a build's shape is visible in a list. */
export const TargetDots = (targets) => el("span", { class: "hidden w-28 items-center justify-end gap-0.5 sm:flex" }, list(targets, (target) => target.id, (target) => el("span", {
	class: () => "h-3.5 w-1.5 rounded-[2px] " + COLORS[target.status], title: () => target.id + ": " + stateLabel(target.status).toLowerCase()
})));
