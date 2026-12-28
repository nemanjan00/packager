import { el, list, when } from "@nemanjan00/qrp";
import { date } from "@nemanjan00/qrp/format";
import { resource } from "@nemanjan00/qrp/resource";
import { Button, Card, CardContent, CardDescription, CardHeader, CardTitle } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { Loaded, Page } from "@/components/page/index.js";
import { RepoSetup } from "@/components/repo-setup/index.js";
import { setTitle } from "@/utils/routes/index.js";

const Fact = (label, value) => el("div", { class: "flex flex-col gap-0.5" },
	el("dt", { class: "text-xs text-muted-foreground" }, label), el("dd", { class: "text-sm" }, value));

export const CatalogPackagePage = (name) => {
	const data = resource(() => api.getCatalogPackage(name).then((item) => {
		setTitle("catalogPackage", { package: item });
		return item;
	}));
	return Page({
		title: name,
		description: () => data.data ? data.data.summary : "",
		actions: [when(() => data.data && data.data.homepage, (homepage) => Button({
			as: "a", href: homepage, size: "sm", variant: "outline", target: "_blank", rel: "noopener noreferrer"
		}, "Homepage"))]
	}, Loaded(data, () => el("div", { class: "flex flex-col gap-6" },
		when(() => data.data.description, (text) => el("p", { class: "max-w-prose text-sm whitespace-pre-line" }, text)),
		el("dl", { class: "flex flex-wrap gap-x-10 gap-y-3" },
			Fact("Version", () => data.data.version), Fact("License", () => data.data.license), Fact("Updated", () => date(data.data.updated))),
		el("p", { class: "text-sm text-muted-foreground" }, "First time here? ",
			el("a", { class: "text-foreground underline underline-offset-4", href: "/setup" }, "Add the repository"), ", then run:"),
		el("div", { class: "grid gap-4 md:grid-cols-2" }, list(() => data.data.releases, (release) => release.release, (release) => Card(
			CardHeader(CardTitle(release.label), CardDescription(() => release.version + " for " + release.arches.join(", "))),
			CardContent(RepoSetup(release.install))))))));
};
