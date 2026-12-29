import { el, onDispose, state, when } from "@nemanjan00/qrp";
import { stickToBottom } from "@nemanjan00/qrp/behaviors/stick-to-bottom";
import { Button } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { decodeBytes } from "@/utils/base64/index.js";

const CHUNK_LINES = 200;
const LINE_HEIGHT = 20;
// Older output of a huge log is only in the plain text.
const MAX_CHUNKS = 500;
const STAGE = /^=== (.+) ===$/;
const PROBLEM = /\b(error|fatal|failed|undefined reference)\b/i;
const HARMLESS = /-Werror|error\.[a-z]+\b|errors?=0/;
// Terminal colour codes and other escapes; the log is shown as plain text.
// eslint-disable-next-line no-control-regex
const ESCAPES = /\u001b\[[0-9;?]*[A-Za-z]/g;

const lineClass = (text) => {
	if(STAGE.test(text)) {
		return "sticky top-0 z-10 bg-level-1 py-1 font-medium text-foreground";
	}
	return PROBLEM.test(text) && !HARMLESS.test(text) ? "bg-state-failed/10 text-state-failed" : "";
};

/**
 * Follows one target's log until the target is finished.
 * @returns {{ node: Node, jump: (stage: string) => void }}
 */
export const LogViewer = (build, target) => {
	const status = state({ empty: true, ended: false, broken: false, cut: 0 });
	const stages = {};
	const lines = el("div", { class: "log min-w-max pb-3" });
	const scroller = el("div", {
		class: "min-h-0 flex-1 overflow-auto bg-level-1 font-mono text-xs leading-5 text-fg-secondary",
		tabindex: "0", role: "log", "aria-label": "Build log of " + target
	}, lines);
	const follow = stickToBottom(scroller);
	const decoder = new TextDecoder();
	const source = new EventSource(api.logUrl(build, target) + "?follow=1");
	let rest = "";
	let chunk = null;
	let count = 0;
	let queue = [];
	let frame = 0;
	const chunks = [];
	const touched = new Set();

	const Line = (raw) => {
		// A carriage return redraws the line in a terminal: keep what ends up visible.
		const text = raw.replace(ESCAPES, "").replace(/\r$/, "").split("\r").pop();
		const stage = STAGE.exec(text);
		const node = el("div", { class: "log-line " + lineClass(text) }, stage ? stage[1] : text || "\u00a0");
		if(stage) {
			stages[stage[1]] = node;
		}
		return { node, stage: Boolean(stage), width: text.length };
	};
	const startChunk = () => {
		chunk = { node: el("div", { class: "log-chunk" }), lines: 0, width: 0 };
		chunks.push(chunk);
		lines.append(chunk.node);
		if(chunks.length > MAX_CHUNKS) {
			const oldest = chunks.shift();
			oldest.node.remove();
			status.cut += oldest.lines;
		}
	};
	// Stage headers stay outside of chunks, or they could not stick to the top beyond theirs.
	const place = (line) => {
		if(line.stage || !chunk || chunk.lines === CHUNK_LINES) {
			line.node.style.counterSet = "line " + (count + 1);
		}
		if(line.stage) {
			lines.append(line.node);
			chunk = null;
		} else {
			if(!chunk || chunk.lines === CHUNK_LINES) {
				startChunk();
			}
			chunk.node.append(line.node);
			touched.add(chunk);
			chunk.lines += 1;
			chunk.width = Math.max(chunk.width, line.width);
		}
		count += 1;
	};
	const measure = (item) => {
		item.node.style.containIntrinsicSize = "calc(" + item.width + "ch + 3.75rem) " + item.lines * LINE_HEIGHT + "px";
	};
	const show = (texts) => {
		// Blank lines around stage headers only make room in the plain file.
		const kept = texts.filter((text, at) => text !== "" || !STAGE.test(texts[at + 1] || ""));
		const skip = Math.max(0, kept.length - CHUNK_LINES * MAX_CHUNKS);
		kept.forEach((text, at) => {
			if(at >= skip || STAGE.test(text)) {
				place(Line(text));
			} else {
				count += 1;
				status.cut += 1;
			}
		});
		touched.forEach(measure);
		touched.clear();
	};

	const flush = () => {
		cancelAnimationFrame(frame);
		frame = 0;
		const texts = queue;
		queue = [];
		if(texts.length) {
			show(texts);
			status.empty = false;
		}
	};
	// A finished log arrives faster than it can be drawn, so once per frame is enough.
	const add = (texts) => {
		queue = queue.concat(texts);
		frame = frame || requestAnimationFrame(flush);
	};

	source.onmessage = (event) => {
		const parts = (rest + decoder.decode(decodeBytes(event.data), { stream: true })).split("\n");
		rest = parts.pop();
		add(parts);
		status.broken = false;
	};
	source.onerror = () => {
		status.broken = true;
	};
	source.addEventListener("end", () => {
		source.close();
		add(rest ? [rest] : []);
		flush();
		status.ended = true;
		status.broken = false;
	});
	onDispose(() => {
		source.close();
		cancelAnimationFrame(frame);
	});

	const footer = () => {
		if(status.broken) {
			return "Connection lost, trying again…";
		}
		return status.ended ? "End of log" : "Live";
	};
	const node = el("div", { class: "relative flex min-h-0 min-w-0 flex-1 flex-col" },
		scroller,
		when(() => status.empty, () => el("p", { class: "absolute inset-x-0 top-16 text-center text-fg-tertiary" },
			() => status.ended ? "This target has no log" : "Waiting for output…")),
		when(() => !follow.pinned.value, () => Button({
			size: "sm", variant: "secondary", class: "absolute right-5 bottom-11 border shadow-md", onclick: () => follow.scrollToBottom()
		}, "Jump to end")),
		el("div", { class: "flex h-8 shrink-0 items-center justify-between border-t px-4 text-xs text-fg-tertiary" },
			el("span", { role: "status" }, footer, () => status.cut ? " · the first " + status.cut + " lines are only in the plain text" : ""),
			el("a", { class: "hover:text-foreground", href: api.logUrl(build, target), target: "_blank", rel: "noopener noreferrer" }, "Plain text")));
	return {
		node,
		jump: (stage) => {
			if(stages[stage]) {
				// offsetTop of a sticky line is where it sticks, so measure the line after it.
				const next = stages[stage].nextElementSibling || stages[stage];
				scroller.scrollTop = next.offsetTop - stages[stage].offsetHeight;
			}
		}
	};
};
