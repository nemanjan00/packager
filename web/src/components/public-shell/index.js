import { currentRoute, el } from "@nemanjan00/qrp";
import { Button } from "@nemanjan00/qrp-shadcdn";
import { Icons } from "@/components/icons/index.js";
import { ThemeIcon, toggleTheme } from "@/utils/theme/index.js";

const LINKS = [{ href: "/", label: "Packages", match: /^\/(packages\/.*)?$/ }, { href: "/setup", label: "Setup", match: /^\/setup/ }];

/** The frame of the public pages. */
export const PublicShell = (outlet) => {
	const Entry = (link) => {
		const active = () => link.match.test(currentRoute.path);
		return el("a", {
			href: link.href, "aria-current": () => active() ? "page" : null,
			class: () => "rounded-md px-2.5 py-1 hover:text-foreground " + (active() ? "bg-secondary text-foreground" : "text-fg-tertiary")
		}, link.label);
	};
	return el("div", { class: "public-page flex min-h-svh flex-col" },
		el("header", { class: "flex h-12 shrink-0 items-center gap-6 border-b px-4 md:px-6" },
			el("a", { href: "/", class: "flex items-center gap-2 font-semibold" },
				el("span", { class: "flex size-5 items-center justify-center rounded-[5px] bg-primary text-primary-foreground" }, Icons.Boxes({ class: "size-3.5" })), "packager"),
			el("nav", { class: "flex gap-1", "aria-label": "Main" }, ...LINKS.map(Entry)),
			el("span", { class: "ml-auto flex items-center gap-1" },
				Button({ size: "icon-sm", variant: "ghost", class: "text-fg-tertiary", "aria-label": "Light or dark", onclick: toggleTheme }, ThemeIcon()),
				Button({ as: "a", href: "/admin", size: "sm", variant: "ghost", class: "text-fg-tertiary" }, "Admin"))),
		el("main", { class: "mx-auto w-full max-w-5xl flex-1 px-4 py-10 md:px-6" }, outlet),
		el("footer", { class: "flex h-11 items-center gap-4 border-t px-4 text-xs text-fg-quaternary md:px-6" },
			el("span", {}, "Built, tested and signed for every distro"),
			el("a", { href: "/key.asc", target: "_blank", rel: "noopener noreferrer", class: "ml-auto hover:text-foreground" }, "Signing key")));
};
