import { el, when } from "@nemanjan00/qrp";
import { date } from "@nemanjan00/qrp/format";
import { resource } from "@nemanjan00/qrp/resource";
import api from "@/services/api/index.js";
import { Icons } from "@/components/icons/index.js";
import { InstallGuide } from "@/components/install-guide/index.js";
import { Heading, Loaded, Section } from "@/components/page/index.js";
import { Chips, Property } from "@/components/properties/index.js";
import { setTitle } from "@/utils/routes/index.js";

const load = (name) => Promise.all([api.getCatalogPackage(name), api.getSetup()]).then(([item, setup]) => {
	setTitle("catalogPackage", { package: item });
	const releases = item.releases.map((release) => {
		return { ...release, setup: setup.repos.find((repo) => repo.release === release.release).setup };
	});
	const extras = item.releases.flatMap((release) => release.extras).filter((extra, at, all) => all.indexOf(extra) === at);
	const arches = item.releases.flatMap((release) => release.arches).filter((arch, at, all) => all.indexOf(arch) === at);
	return { ...item, releases, extras, arches };
});

const Facts = (item) => el("aside", { class: "h-fit shrink-0 rounded-xl border bg-level-1 px-4 py-3 md:w-72" },
	Property("Version", el("span", { class: "font-mono text-xs" }, item.version)),
	Property("License", item.license),
	Property("Updated", date(item.updated)),
	Property("CPUs", Chips(item.arches)),
	item.homepage ? Property("Homepage", el("a", { class: "break-all text-link hover:underline", href: item.homepage, target: "_blank", rel: "noopener noreferrer" },
		item.homepage.replace(/^https?:\/\/|\/$/g, ""))) : null,
	item.extras.length > 0 ? Property("Also", Chips(item.extras)) : null);

export const CatalogPackagePage = (name) => {
	const data = resource(() => load(name));
	return Loaded(data, () => el("div", { class: "flex min-w-0 flex-col gap-8" },
		el("nav", { class: "flex items-center gap-2 text-fg-tertiary", "aria-label": "Path" },
			el("a", { href: "/", class: "hover:text-foreground" }, "Packages"), Icons.ChevronRight({ class: "size-3.5 text-fg-quaternary" }), el("span", { class: "text-foreground" }, name)),
		el("div", { class: "flex min-w-0 flex-col gap-8 md:flex-row" },
			el("div", { class: "flex min-w-0 flex-1 flex-col gap-8" },
				Heading({ title: name, subtitle: () => data.data.summary }),
				Section("Install", InstallGuide(data.data.releases)),
				when(() => data.data.description, (text) => Section("About", el("p", { class: "max-w-prose text-base whitespace-pre-line text-fg-secondary" }, text)))),
			Facts(data.data))));
};
