const ITEM = /^\s*(?:[-*•]|\d+[.)])\s+(.*)$/;
const HEADING = /^#{1,6}\s+(.*)$/;
const INLINE = /(`[^`\n]+`|\*\*[^*\n]+\*\*)/;

/** @returns {{ kind: "text"|"code"|"strong", text: string }[]} */
export const parseInline = (text) => text.split(INLINE).filter(Boolean).map((part) => {
	if(part.length > 2 && part.startsWith("`") && part.endsWith("`")) {
		return { kind: "code", text: part.slice(1, -1) };
	}
	if(part.length > 4 && part.startsWith("**") && part.endsWith("**")) {
		return { kind: "strong", text: part.slice(2, -2) };
	}
	return { kind: "text", text: part };
});

const blockOf = (line) => {
	const item = ITEM.exec(line);
	if(item) {
		return { kind: "list", lines: [item[1]] };
	}
	const heading = HEADING.exec(line);
	return heading ? { kind: "heading", lines: [heading[1]] } : { kind: "text", lines: [line] };
};

/**
 * The little Markdown that language models use in prose: lists, headings, code and bold.
 * Anything else stays as it was written.
 * @returns {{ kind: "text"|"list"|"heading", lines: string[] }[]}
 */
export const parseBlocks = (text) => text.split("\n").reduce((state, line) => {
	if(!line.trim()) {
		return { blocks: state.blocks, open: false };
	}
	const next = blockOf(line);
	const last = state.blocks[state.blocks.length - 1];
	if(state.open && last.kind === next.kind && next.kind !== "heading") {
		return { blocks: [...state.blocks.slice(0, -1), { kind: last.kind, lines: [...last.lines, ...next.lines] }], open: true };
	}
	return { blocks: [...state.blocks, next], open: true };
}, { blocks: [], open: false }).blocks;
