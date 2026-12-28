import { el } from "@nemanjan00/qrp";
import { Icons } from "@/components/icons/index.js";

const STATES = {
	none: { label: "Never built", icon: Icons.Circle, color: "text-fg-quaternary" },
	queued: { label: "Queued", icon: Icons.CircleDashed, color: "text-fg-quaternary" },
	running: { label: "Running", icon: Icons.CircleDot, color: "text-state-running animate-state" },
	passed: { label: "Passed", icon: Icons.CircleCheck, color: "text-state-passed" },
	published: { label: "Published", icon: Icons.CircleCheck, color: "text-link" },
	failed: { label: "Failed", icon: Icons.CircleX, color: "text-state-failed" },
	inconsistent: { label: "Differs between targets", icon: Icons.CircleAlert, color: "text-state-warning" },
	canceled: { label: "Canceled", icon: Icons.CircleSlash, color: "text-fg-tertiary" },
	review: { label: "Needs review", icon: Icons.CircleAlert, color: "text-state-warning" },
	applied: { label: "Saved", icon: Icons.CircleCheck, color: "text-state-passed" },
	discarded: { label: "Discarded", icon: Icons.CircleSlash, color: "text-fg-tertiary" }
};

const known = (status) => STATES[status] || STATES.none;

/** The state of a build as people think of it: published beats passed. */
export const buildState = (build) => {
	if(!build) {
		return "none";
	}
	return build.published_at ? "published" : build.status;
};

export const stateLabel = (status) => known(status).label;

/** @param {() => string} status */
export const StatusIcon = (status) => el("span", { class: "inline-flex shrink-0", role: "img", "aria-label": () => stateLabel(status()), title: () => stateLabel(status()) },
	() => known(status()).icon({ class: "size-4 " + known(status()).color }));

/** @param {() => string} status */
export const StatusLabel = (status) => el("span", { class: "inline-flex items-center gap-1.5" }, StatusIcon(status), () => stateLabel(status()));
