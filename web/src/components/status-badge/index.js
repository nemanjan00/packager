import { Badge } from "@nemanjan00/qrp-shadcdn/reui/badge";

const VARIANTS = {
	queued: "outline",
	running: "info-light",
	passed: "success-light",
	failed: "destructive-light",
	inconsistent: "warning-light",
	canceled: "outline",
	published: "success-light",
	review: "warning-light",
	applied: "success-light",
	discarded: "outline"
};

const LABELS = { review: "needs review", applied: "saved" };

/** @param {() => string} status */
export const StatusBadge = (status) => {
	return Badge({ variant: () => VARIANTS[status()] || "outline" }, () => LABELS[status()] || status());
};
