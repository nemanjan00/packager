import { persisted } from "@nemanjan00/qrp/browser";
import { Icons } from "@/components/icons/index.js";

const theme = persisted("packager-theme", { dark: true });

export const applyTheme = () => {
	document.documentElement.classList.toggle("dark", theme.dark);
};

export const toggleTheme = () => {
	theme.dark = !theme.dark;
	applyTheme();
};

/** Shows what a click switches to. */
export const ThemeIcon = () => () => theme.dark ? Icons.Sun() : Icons.Moon();
