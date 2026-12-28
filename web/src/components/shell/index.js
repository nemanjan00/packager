import { currentRoute, el } from "@nemanjan00/qrp";
import {
	Button, Separator, Sidebar, SidebarContent, SidebarFooter, SidebarGroup, SidebarHeader, SidebarInset, SidebarMenu,
	SidebarMenuButton, SidebarMenuItem, SidebarProvider, SidebarTrigger
} from "@nemanjan00/qrp-shadcdn";
import { Boxes, Hammer, Languages, LogOut, Moon, Package, Server, Shuffle, Sparkles } from "lucide";
import api from "@/services/api/index.js";
import { icons } from "@/utils/lucide/index.js";
import { showError } from "@/utils/errors/index.js";
import { toggleTheme } from "@/utils/theme/index.js";

const Icons = icons({ Boxes, Hammer, Languages, LogOut, Moon, Package, Server, Shuffle, Sparkles });

const SECTIONS = [
	{ href: "/admin", label: "Packages", icon: Icons.Package, match: /^\/admin(\/packages.*)?$/ },
	{ href: "/admin/builds", label: "Builds", icon: Icons.Hammer, match: /^\/admin\/builds/ },
	{ href: "/admin/tuning", label: "Tuning", icon: Icons.Sparkles, match: /^\/admin\/tuning/ },
	{ href: "/admin/repos", label: "Repositories", icon: Icons.Server, match: /^\/admin\/repos/ },
	{ href: "/admin/names", label: "Package names", icon: Icons.Languages, match: /^\/admin\/names/ },
	{ href: "/admin/overrides", label: "Overrides", icon: Icons.Shuffle, match: /^\/admin\/overrides/ }
];

const signOut = () => {
	api.logout().then(() => location.assign("/")).catch(showError);
};

/** The frame around every page; `outlet` is where the router puts them. */
export const Shell = (outlet) => {
	const Entry = (section) => {
		const active = () => section.match.test(currentRoute.path);
		return SidebarMenuItem(SidebarMenuButton({
			as: "a", href: section.href, isActive: active, "aria-current": () => active() ? "page" : null, tooltip: section.label
		}, section.icon(), el("span", {}, section.label)));
	};
	return SidebarProvider(
		Sidebar({ collapsible: "icon" },
			SidebarHeader(el("a", { href: "/admin", class: "flex items-center gap-2 p-2 font-semibold" },
				Icons.Boxes({ class: "size-4 shrink-0" }), el("span", { class: "group-data-[collapsible=icon]:hidden" }, "packager"))),
			SidebarContent(SidebarGroup(SidebarMenu(...SECTIONS.map(Entry)))),
			SidebarFooter(SidebarMenu(
				SidebarMenuItem(SidebarMenuButton({ onclick: toggleTheme, tooltip: "Light or dark" }, Icons.Moon(), el("span", {}, "Light or dark"))),
				SidebarMenuItem(SidebarMenuButton({ onclick: signOut, tooltip: "Sign out" }, Icons.LogOut(), el("span", {}, "Sign out")))))),
		SidebarInset({ class: "min-w-0" },
			el("div", { class: "flex items-center gap-2 border-b px-4 py-2" },
				SidebarTrigger(), Separator({ orientation: "vertical", class: "my-auto h-4" }),
				Button({ as: "a", href: "/", variant: "link", size: "sm" }, "Public site")),
			outlet));
};
