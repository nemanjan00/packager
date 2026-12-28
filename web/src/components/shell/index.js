import { currentRoute, el } from "@nemanjan00/qrp";
import {
	Button, Sidebar, SidebarContent, SidebarFooter, SidebarGroup, SidebarGroupLabel, SidebarHeader, SidebarInset, SidebarMenu,
	SidebarMenuButton, SidebarMenuItem, SidebarProvider
} from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { CommandMenu } from "@/components/command-menu/index.js";
import { Icons } from "@/components/icons/index.js";
import { live } from "@/components/page/index.js";
import { askImport } from "@/utils/import-package/index.js";
import { showError } from "@/utils/errors/index.js";
import { ThemeIcon, toggleTheme } from "@/utils/theme/index.js";

const REFRESH = 4000;

const GROUPS = [
	{ sections: [
		{ href: "/admin", label: "Packages", icon: Icons.Package, match: /^\/admin(\/packages.*)?$/ },
		{ href: "/admin/builds", label: "Builds", icon: Icons.Hammer, match: /^\/admin\/builds/ },
		{ href: "/admin/tuning", label: "Tuning", icon: Icons.Sparkles, match: /^\/admin\/tuning/ }
	] },
	{ label: "Distribution", sections: [
		{ href: "/admin/repos", label: "Repositories", icon: Icons.Server, match: /^\/admin\/repos/ }
	] },
	{ label: "Resolution", sections: [
		{ href: "/admin/names", label: "Package names", icon: Icons.Languages, match: /^\/admin\/names/ },
		{ href: "/admin/overrides", label: "Overrides", icon: Icons.Shuffle, match: /^\/admin\/overrides/ }
	] }
];

const signOut = () => {
	api.logout().then(() => location.assign("/")).catch(showError);
};

const ACTIONS = [
	{ label: "Import a package", icon: Icons.Plus, run: askImport },
	{ label: "Switch between light and dark", icon: Icons.Moon, run: toggleTheme },
	{ label: "Open the public site", icon: Icons.Globe, run: () => location.assign("/") },
	{ label: "Sign out", icon: Icons.LogOut, run: signOut }
];

const Pulse = () => {
	const builds = live(api.getBuilds, REFRESH);
	const running = () => (builds.data || []).filter((build) => ["queued", "running"].includes(build.status)).length;
	return el("a", { href: "/admin/builds", class: "flex items-center gap-2 px-2 text-xs text-fg-tertiary hover:text-foreground", role: "status" },
		el("span", { class: () => "size-1.5 rounded-full " + (running() ? "bg-state-running animate-state" : "bg-state-passed") }),
		() => running() ? running() + " building" : "Idle");
};

/** The frame around every admin page; `outlet` is where the router puts them. */
export const Shell = (outlet) => {
	const Entry = (section) => {
		const active = () => section.match.test(currentRoute.path);
		return SidebarMenuItem(SidebarMenuButton({
			as: "a", href: section.href, isActive: active, size: "sm", class: "gap-2.5 text-sm [&>svg]:text-fg-tertiary", "aria-current": () => active() ? "page" : null
		}, section.icon(), section.label));
	};
	return SidebarProvider({ style: { "--sidebar-width": "15rem" } },
		Sidebar({ collapsible: "offcanvas" },
			SidebarHeader({ class: "gap-1.5 p-2" },
				el("a", { href: "/admin", class: "flex h-9 items-center gap-2 px-2 font-semibold" },
					el("span", { class: "flex size-5 items-center justify-center rounded-[5px] bg-primary text-primary-foreground" }, Icons.Boxes({ class: "size-3.5" })), "packager"),
				CommandMenu(GROUPS.flatMap((group) => group.sections), ACTIONS)),
			SidebarContent({ class: "gap-0" }, ...GROUPS.map((group) => SidebarGroup({ class: "py-1" },
				group.label ? SidebarGroupLabel({ class: "h-7 text-fg-tertiary" }, group.label) : null,
				SidebarMenu({ class: "gap-px" }, ...group.sections.map(Entry))))),
			SidebarFooter({ class: "flex-row items-center justify-between p-2" }, Pulse(),
				el("span", { class: "flex" },
					Button({ size: "icon-sm", variant: "ghost", class: "text-fg-tertiary", "aria-label": "Light or dark", onclick: toggleTheme }, ThemeIcon()),
					Button({ size: "icon-sm", variant: "ghost", class: "text-fg-tertiary", "aria-label": "Sign out", onclick: signOut }, Icons.LogOut())))),
		SidebarInset({ class: "min-w-0" }, outlet));
};
