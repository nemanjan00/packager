import { el, when } from "@nemanjan00/qrp";
import { resource } from "@nemanjan00/qrp/resource";
import api from "@/services/api/index.js";
import { InstallGuide } from "@/components/install-guide/index.js";
import { Heading, Loaded, Nothing, Section } from "@/components/page/index.js";

export const SetupPage = () => {
	const data = resource(api.getSetup);
	return el("div", { class: "mx-auto flex max-w-3xl flex-col gap-8" },
		Heading({ title: "Add the repository", subtitle: "Once per machine. After that, packages install and update like any other." }),
		Loaded(data, () => when(() => data.data.repos.length > 0, () => el("div", { class: "flex min-w-0 flex-col gap-8" },
			InstallGuide(data.data.repos),
			Section("Signing key", el("p", { class: "font-mono text-xs break-all text-fg-secondary" }, data.data.fingerprint))),
		() => Nothing("Nothing published yet"))));
};
