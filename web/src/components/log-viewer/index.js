import { el, onDispose, state, when } from "@nemanjan00/qrp";
import { stickToBottom } from "@nemanjan00/qrp/behaviors/stick-to-bottom";
import { Button } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";

const STAGE = /^=== (.+) ===$/;
const PROBLEM = /\b(error|fatal|failed|not found|undefined reference)\b/i;
// Terminal colour codes and other escapes; the log is shown as plain text.
// eslint-disable-next-line no-control-regex
const ESCAPES = /\u001b\[[0-9;?]*[A-Za-z]/g;

const lineClass = (text) => {
	if(STAGE.test(text)) {
		return "mt-2 font-semibold text-info";
	}
	return PROBLEM.test(text) ? "text-destructive" : "";
};

const Line = (raw) => {
	// A carriage return redraws the line in a terminal: keep what ends up visible.
	const text = raw.replace(ESCAPES, "").replace(/\r$/, "").split("\r").pop();
	return el("div", { class: lineClass(text) }, text || "\u00a0");
};

const bytes = (base64) => Uint8Array.from(atob(base64), (char) => char.charCodeAt(0));

/** Follows one target's log until the target is finished. */
export const LogViewer = (build, target) => {
	const status = state({ empty: true, ended: false, broken: false });
	const lines = el("div", { class: "min-w-max p-3" });
	const scroller = el("div", {
		class: "min-h-0 flex-1 overflow-auto rounded-md border bg-muted/30 font-mono text-xs leading-5",
		tabindex: "0", role: "log", "aria-label": "Build log of " + target
	}, lines);
	const follow = stickToBottom(scroller);
	const decoder = new TextDecoder();
	const source = new EventSource(api.logUrl(build, target) + "?follow=1");
	let rest = "";

	source.onmessage = (event) => {
		const parts = (rest + decoder.decode(bytes(event.data), { stream: true })).split("\n");
		rest = parts.pop();
		lines.append(...parts.map(Line));
		status.empty = false;
		status.broken = false;
	};
	source.onerror = () => {
		status.broken = true;
	};
	source.addEventListener("end", () => {
		source.close();
		if(rest) {
			lines.append(Line(rest));
		}
		status.ended = true;
		status.broken = false;
	});
	onDispose(() => source.close());

	return el("div", { class: "relative flex h-[70vh] min-w-0 flex-col gap-2" },
		scroller,
		when(() => status.empty, () => el("p", { class: "absolute inset-x-0 top-10 text-center text-sm text-muted-foreground" },
			() => status.ended ? "This target has no log" : "Waiting for output…")),
		when(() => !follow.pinned.value, () => Button({
			size: "sm", variant: "secondary", class: "absolute right-6 bottom-12", onclick: () => follow.scrollToBottom()
		}, "Jump to end")),
		el("div", { class: "flex items-center justify-between text-xs text-muted-foreground" },
			el("span", { role: "status" }, () => {
				if(status.broken) {
					return "Connection lost, trying again…";
				}
				return status.ended ? "End of log" : "Live";
			}),
			el("a", { class: "underline underline-offset-4", href: api.logUrl(build, target), target: "_blank", rel: "noopener noreferrer" }, "Plain text")));
};
