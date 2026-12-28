import { el, list, when } from "@nemanjan00/qrp";
import { compact, relTime } from "@nemanjan00/qrp/format";
import { resource } from "@nemanjan00/qrp/resource";
import {
	Button, Card, CardContent, Table, TableBody, TableCell, TableHead, TableHeader, TableRow
} from "@nemanjan00/qrp-shadcdn";
import { Alert, AlertDescription, AlertTitle } from "@nemanjan00/qrp-shadcdn/reui/alert";
import api from "@/services/api/index.js";
import { Loaded, Nothing, Page, live } from "@/components/page/index.js";
import { StatusBadge } from "@/components/status-badge/index.js";

export const SessionsPage = () => {
	const sessions = live(api.getSessions);
	const me = resource(api.me);
	return Page({ title: "Tuning", description: () => me.data ? "An agent repairs or imports recipes, using " + me.data.model : "" },
		when(() => me.data && !me.data.llm, () => Alert({ variant: "warning" },
			AlertTitle("No LLM key"), AlertDescription("Set PACKAGER_LLM_KEY and restart to use tuning."))),
		Loaded(sessions, () => when(() => sessions.data.length > 0, () => Card(CardContent(Table(
			TableHeader(TableRow(TableHead("Package"), TableHead("Status"), TableHead("Goal"), TableHead("Builds"), TableHead("Tokens"), TableHead("Started"))),
			TableBody(list(() => sessions.data, (session) => session.id, (session) => TableRow(
				TableCell(el("a", { class: "font-medium hover:underline", href: "/admin/tuning/" + session.id }, session.package)),
				TableCell(StatusBadge(() => session.status)),
				TableCell({ class: "max-w-80 truncate text-muted-foreground" }, () => session.kind === "import" ? "Import" : session.goal),
				TableCell({ class: "tabular-nums" }, () => session.builds.length),
				TableCell({ class: "tabular-nums" }, () => compact(session.tokens)),
				TableCell({ class: "text-muted-foreground" }, () => relTime(session.created)))))))),
		() => Nothing({
			title: "No sessions yet", description: "Start one from a package or a failed build.", action: Button({ as: "a", href: "/admin" }, "Packages")
		}))));
};
