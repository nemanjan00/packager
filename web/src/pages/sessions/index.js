import { el, list, when } from "@nemanjan00/qrp";
import { compact } from "@nemanjan00/qrp/format";
import { resource } from "@nemanjan00/qrp/resource";
import { Button } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { Icons } from "@/components/icons/index.js";
import { GroupHeader, Row, Time } from "@/components/list/index.js";
import { Loaded, Nothing, Page, live } from "@/components/page/index.js";
import { Note } from "@/components/properties/index.js";
import { StatusIcon } from "@/components/status-icon/index.js";
import { ago } from "@/utils/ago/index.js";
import { groupByDay } from "@/utils/build-groups/index.js";
import { askImport } from "@/utils/import-package/index.js";

const KINDS = { import: "Import", tune: "Tune", update: "Update" };

const SessionRow = (session) => Row({
	href: "/admin/tuning/" + session.id,
	icon: StatusIcon(() => session.status),
	title: KINDS[session.kind] + " " + session.package,
	detail: () => session.summary || session.goal,
	trailing: [
		el("span", { class: "hidden md:inline" }, () => session.builds.length + (session.builds.length === 1 ? " build" : " builds")),
		el("span", { class: "hidden w-16 text-right tabular-nums md:inline" }, () => compact(session.tokens)),
		Time(() => ago(session.created))
	]
});

export const SessionsPage = () => {
	const sessions = live(api.getSessions);
	const me = resource(api.me);
	return Page({
		icon: Icons.Sparkles,
		crumbs: [{ label: "Tuning" }],
		actions: [
			el("span", { class: "hidden text-xs text-fg-quaternary sm:inline" }, () => me.data ? me.data.model : ""),
			Button({ size: "sm", variant: "outline", onclick: askImport }, Icons.Plus(), "Import")
		]
	},
	when(() => me.data && !me.data.llm, () => el("div", { class: "p-4" }, Note({ tone: "warning", title: "No LLM key" }, "Set PACKAGER_LLM_KEY and restart to use tuning."))),
	Loaded(sessions, () => when(() => sessions.data.length > 0,
		() => el("div", {}, list(() => groupByDay(sessions.data, new Date()), (group) => group.title, (group) => el("div", {},
			GroupHeader({ title: group.title, count: () => group.items.length }),
			el("div", { class: "py-1" }, list(() => group.items, (session) => session.id, SessionRow))))),
		() => Nothing("No sessions yet. Start one from a package or a failed build.", Button({ size: "sm", onclick: askImport }, "Import a package")))));
};
