import { persisted } from "@nemanjan00/qrp/browser";

const theme = persisted("packager-theme", { dark: true });

export const applyTheme = () => {
	document.documentElement.classList.toggle("dark", theme.dark);
};

export const toggleTheme = () => {
	theme.dark = !theme.dark;
	applyTheme();
};
