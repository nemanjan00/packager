import { el } from "@nemanjan00/qrp";
import { Icons } from "@/components/icons/index.js";

// Spans only: it also goes into a dialog's description, which is a paragraph.
const Row = (target) => el("span", { class: "flex min-h-6 items-center gap-2 text-xs" },
	el("span", { class: "min-w-0 flex-1 truncate text-foreground" }, target.id),
	el("span", { class: "font-mono text-fg-tertiary" }, target.from || "new"),
	Icons.ArrowRight({ class: "size-3 shrink-0 text-fg-quaternary" }),
	el("span", { class: "font-mono text-fg-secondary" }, target.to));

const summary = (review) => {
	if(!review.published) {
		return "This package has not been published before. Everyone who uses the repositories can then install it.";
	}
	return "Everyone who has it installed gets this with their next upgrade.";
};

/**
 * What publishing changes for users.
 * @param {{ published: boolean, targets: { id: string, from?: string, to: string }[], risks: string[] }} review
 */
export const PublishReview = (review) => el("span", { class: "flex min-w-0 flex-col gap-3 text-left" },
	el("span", {}, summary(review)),
	review.targets.length ? el("span", { class: "flex max-h-56 flex-col overflow-auto rounded-lg border px-3 py-1.5" }, ...review.targets.map(Row)) : null,
	review.risks.length ? el("span", { class: "flex flex-col gap-1 rounded-lg border border-state-warning/40 bg-state-warning/5 px-3 py-2" },
		el("span", { class: "font-medium text-foreground" }, review.published ? "Changed in the recipe since the published version" : "Look at these closely"),
		...review.risks.map((risk) => el("span", {}, "• " + risk))) : null,
	review.published && !review.risks.length ? el("span", {}, "Nothing risky changed in the recipe since the published version.") : null);
