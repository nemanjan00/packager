import { el } from "@nemanjan00/qrp";

/**
 * A 36px row: a state icon, the title, quiet details, and facts on the right.
 * @param {{ href: string, icon: any, title: any, detail?: any, trailing?: any[] }} row
 */
export const Row = (row) => el("a", {
	href: row.href, class: "group flex h-9 min-w-0 items-center gap-3 px-4 outline-offset-[-2px] hover:bg-secondary md:px-6"
},
row.icon,
el("span", { class: "max-w-[60%] shrink-0 truncate font-medium text-fg-secondary group-hover:text-foreground" }, row.title),
el("span", { class: "min-w-0 truncate text-fg-quaternary" }, row.detail || null),
el("span", { class: "ml-auto flex shrink-0 items-center gap-4 pl-2 text-xs text-fg-tertiary" }, ...(row.trailing || [])));

/** @param {{ icon?: any, title: any, count?: any }} group */
export const GroupHeader = (group) => el("div", { class: "flex h-9 items-center gap-3 border-y bg-level-1 px-4 first:border-t-0 md:px-6" },
	group.icon || null, el("span", { class: "font-medium" }, group.title), el("span", { class: "text-fg-quaternary" }, group.count));

export const Time = (text) => el("span", { class: "w-10 text-right whitespace-nowrap tabular-nums text-fg-quaternary" }, text);
