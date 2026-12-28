import { Textarea } from "@nemanjan00/qrp-shadcdn";

const INDENT = "  ";

// YAML does not allow tabs, so Tab inserts spaces. Shift+Tab still leaves the field.
const onkeydown = (event) => {
	if(event.key !== "Tab" || event.shiftKey || event.ctrlKey || event.altKey || event.metaKey) {
		return;
	}
	event.preventDefault();
	const field = event.currentTarget;
	field.setRangeText(INDENT, field.selectionStart, field.selectionEnd, "end");
	field.dispatchEvent(new Event("input", { bubbles: true }));
};

/** @param {{ bind: [object, string], label: string, class?: string }} options */
export const CodeEditor = (options) => {
	return Textarea({
		bind: options.bind,
		onkeydown,
		"aria-label": options.label,
		spellcheck: false,
		autocomplete: "off",
		wrap: "off",
		class: ["min-h-96 resize-y overflow-auto font-mono text-xs leading-5 md:text-xs", options.class || ""].join(" ")
	});
};
