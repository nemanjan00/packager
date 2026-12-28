import { currentRoute, el } from "@nemanjan00/qrp";
import { Button } from "@nemanjan00/qrp-shadcdn";
import { Boxes } from "lucide";
import { icons } from "@/utils/lucide/index.js";

const Icons = icons({ Boxes });

const LINKS = [{ href: "/", label: "Packages" }, { href: "/setup", label: "Setup" }];

/** The frame of the public pages. */
export const PublicShell = (outlet) => {
	const Entry = (link) => Button({
		as: "a", href: link.href, size: "sm", variant: () => currentRoute.path === link.href ? "secondary" : "ghost",
		"aria-current": () => currentRoute.path === link.href ? "page" : null
	}, link.label);
	return el("div", { class: "mx-auto flex min-h-svh max-w-5xl flex-col" },
		el("header", { class: "flex items-center justify-between gap-4 border-b px-4 py-3 md:px-6" },
			el("a", { href: "/", class: "flex items-center gap-2 font-semibold" }, Icons.Boxes({ class: "size-4" }), "packager"),
			el("nav", { class: "flex gap-1", "aria-label": "Main" }, ...LINKS.map(Entry))),
		outlet,
		el("footer", { class: "mt-auto flex justify-between border-t px-4 py-4 text-xs text-muted-foreground md:px-6" },
			el("a", { href: "/key.asc", target: "_blank", rel: "noopener noreferrer", class: "hover:underline" }, "Signing key"),
			el("a", { href: "/admin", class: "hover:underline" }, "Admin")));
};
