import { el } from "@nemanjan00/qrp";
import { parseBlocks, parseInline } from "@/utils/markdown/index.js";

const Inline = (part) => {
	if(part.kind === "code") {
		return el("code", { class: "rounded-sm bg-level-3 px-1 font-mono text-xs" }, part.text);
	}
	return part.kind === "strong" ? el("strong", { class: "font-medium text-foreground" }, part.text) : part.text;
};

const inline = (text) => parseInline(text).map(Inline);

const Block = (block) => {
	if(block.kind === "list") {
		return el("ul", { class: "list-disc pl-4" }, ...block.lines.map((line) => el("li", {}, ...inline(line))));
	}
	if(block.kind === "heading") {
		return el("p", { class: "font-medium text-foreground" }, ...inline(block.lines[0]));
	}
	return el("p", { class: "whitespace-pre-wrap" }, ...inline(block.lines.join("\n")));
};

/** Text from an agent or a person, with light Markdown. It never becomes HTML. */
export const Prose = (text) => el("div", { class: "flex min-w-0 flex-col gap-2 break-words" }, ...parseBlocks(text).map(Block));
