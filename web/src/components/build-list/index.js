import { el, list } from "@nemanjan00/qrp";
import { GroupHeader, Row, Time } from "@/components/list/index.js";
import { StatusIcon, buildState } from "@/components/status-icon/index.js";
import { TargetDots } from "@/components/target-dots/index.js";
import { ago, span } from "@/utils/ago/index.js";
import { groupByDay } from "@/utils/build-groups/index.js";

const took = (build) => build.finished ? span(new Date(build.finished) - new Date(build.created)) : "";

const BuildRow = (build) => Row({
	href: "/admin/builds/" + build.id,
	icon: StatusIcon(() => buildState(build)),
	title: [build.package, el("span", { class: "ml-2 font-mono text-xs font-normal text-fg-tertiary" }, build.version)],
	detail: () => build.session ? "tuning draft" : build.reason,
	trailing: [
		el("span", { class: "hidden tabular-nums text-fg-quaternary md:inline" }, () => took(build)),
		TargetDots(() => build.targets),
		el("span", { class: "w-10 text-right tabular-nums" }, () => build.targets.filter((target) => target.status === "passed").length + "/" + build.targets.length),
		Time(() => ago(build.created))
	]
});

/** Builds by day, with running ones on top. */
export const BuildList = (builds) => el("div", {}, list(() => groupByDay(builds(), new Date()), (group) => group.title, (group) => el("div", {},
	GroupHeader({ title: group.title, count: () => group.items.length }),
	el("div", { class: "py-1" }, list(() => group.items, (build) => build.id, BuildRow)))));
