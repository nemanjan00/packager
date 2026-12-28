/**
 * Joins each tool call of a session with its result, so it shows as one step.
 * @param {{ kind: string, name: string, text: string, time: string }[]} events
 */
export const pairEvents = (events) => events.reduce((steps, event, index) => {
	const last = steps[steps.length - 1];
	const answers = ["result", "error"].includes(event.kind) && event.name;
	if(answers && last && last.kind === "call" && last.name === event.name && last.output === undefined) {
		return steps.slice(0, -1).concat({ ...last, output: event.text, failed: event.kind === "error" });
	}
	return steps.concat({ ...event, index });
}, []);
