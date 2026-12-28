import { ToggleGroup, ToggleGroupItem } from "@nemanjan00/qrp-shadcdn";

/**
 * Views of a list, like Linear's filter tabs.
 * @param {[object, string]} value state and key
 * @param {{ value: string, label: any }[]} options
 */
export const Segments = (value, options) => {
	const [store, key] = value;
	return ToggleGroup({
		type: "single", size: "sm", spacing: 1, value: () => store[key],
		onValueChange: (next) => {
			// Clicking the active one would clear it; a view is always chosen.
			if(next) {
				store[key] = next;
			}
		}
	}, ...options.map((option) => ToggleGroupItem({ value: option.value, class: "h-7 px-2.5 text-fg-tertiary" }, option.label)));
};
