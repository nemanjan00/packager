import { el, list } from "@nemanjan00/qrp";
import { relTime } from "@nemanjan00/qrp/format";
import { Table, TableBody, TableCell, TableHead, TableHeader, TableRow } from "@nemanjan00/qrp-shadcdn";
import { StatusBadge } from "@/components/status-badge/index.js";

const count = (build, status) => build.targets.filter((target) => target.status === status).length;

/** @param {() => object[]} builds */
export const BuildTable = (builds) => {
	return Table(
		TableHeader(TableRow(TableHead("Build"), TableHead("Status"), TableHead("Targets"), TableHead("Started"), TableHead("Why"))),
		TableBody(list(builds, (build) => build.id, (build) => TableRow(
			TableCell(el("a", { class: "font-medium hover:underline", href: "/admin/builds/" + build.id }, build.package + " " + build.version)),
			TableCell(el("div", { class: "flex gap-1" },
				StatusBadge(() => build.published_at ? "published" : build.status))),
			TableCell({ class: "tabular-nums" }, () => count(build, "passed") + " of " + build.targets.length + " passed"),
			TableCell({ class: "text-muted-foreground" }, () => relTime(build.created)),
			TableCell({ class: "text-muted-foreground" }, () => build.reason)))));
};
