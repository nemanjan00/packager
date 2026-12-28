import { el, onDispose, state, when } from "@nemanjan00/qrp";
import { stickToBottom } from "@nemanjan00/qrp/behaviors/stick-to-bottom";
import { Button } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { decodeBytes } from "@/utils/base64/index.js";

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
	const status = state({ empty: true, ended: false, broken: false });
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

	const Line = (raw) => {
		// A carriage return redraws the line in a terminal: keep what ends up visible.
		const text = raw.replace(ESCAPES, "").replace(/\r$/, "").split("\r").pop();
		const stage = STAGE.exec(text);
		const node = el("div", { class: lineClass(text) }, stage ? stage[1] : text || "\u00a0");
		if(stage) {
			stages[stage[1]] = node;
		}
		return node;
	};
	const show = (texts) => {
		// Blank lines around stage headers only make room in the plain file.
		lines.append(...texts.filter((text, at) => text !== "" || !STAGE.test(texts[at + 1] || "")).map(Line));
	};

	source.onmessage = (event) => {
		const parts = (rest + decoder.decode(decodeBytes(event.data), { stream: true })).split("\n");
		rest = parts.pop();
		show(parts);
		status.empty = false;
		status.broken = false;
	};
	source.onerror = () => {
		status.broken = true;
	};
	source.addEventListener("end", () => {
		source.close();
		if(rest) {
			show([rest]);
		}
		status.ended = true;
		status.broken = false;
	});
	onDispose(() => source.close());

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
			el("span", { role: "status" }, footer),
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
