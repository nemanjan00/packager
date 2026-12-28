import { el, when } from "@nemanjan00/qrp";
import { resource } from "@nemanjan00/qrp/resource";
import { Card, CardContent, CardDescription, CardHeader, CardTitle, Tabs, TabsContent, TabsList, TabsTrigger } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { Loaded, Nothing, Page } from "@/components/page/index.js";
import { RepoSetup } from "@/components/repo-setup/index.js";

const Panels = (repos) => Tabs({ defaultValue: repos[0].release },
	TabsList({ class: "h-auto flex-wrap" }, ...repos.map((repo) => TabsTrigger({ value: repo.release }, repo.label))),
	...repos.map((repo) => TabsContent({ value: repo.release }, Card(
		CardHeader(CardTitle(repo.label), CardDescription(repo.arches.join(", "))),
		CardContent(RepoSetup(repo.setup.trim()))))));

export const SetupPage = () => {
	const data = resource(api.getSetup);
	return Page({ title: "Add the package repository", description: "Run this once per machine" },
		Loaded(data, () => when(() => data.data.repos.length > 0, () => el("div", { class: "flex flex-col gap-4" },
			Panels(data.data.repos),
			el("p", { class: "text-xs break-all text-muted-foreground" }, "Signing key " + data.data.fingerprint)),
		() => Nothing({ title: "Nothing published yet", description: "Repositories appear here with their first package." }))));
};
