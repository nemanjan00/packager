const MINUTE = 60 * 1000;
const HOUR = 60 * MINUTE;
const DAY = 24 * HOUR;
const MONTH = 30 * DAY;

/**
 * How long ago, in as few characters as a list row has room for: 5m, 3h, 12d.
 * @param {string} time ISO date
 * @param {Date} [now]
 */
export const ago = (time, now = new Date()) => {
	const passed = now - new Date(time);
	if(passed < MINUTE) {
		return "now";
	}
	if(passed < HOUR) {
		return Math.floor(passed / MINUTE) + "m";
	}
	if(passed < DAY) {
		return Math.floor(passed / HOUR) + "h";
	}
	return passed < MONTH ? Math.floor(passed / DAY) + "d" : new Date(time).toLocaleDateString("en", { month: "short", day: "numeric" });
};

/** A length of time, like 47s, 1m 24s or 2h 5m. */
export const span = (milliseconds) => {
	const seconds = Math.max(0, Math.round(milliseconds / 1000));
	if(seconds < 60) {
		return seconds + "s";
	}
	if(seconds < 3600) {
		return Math.floor(seconds / 60) + "m " + seconds % 60 + "s";
	}
	return Math.floor(seconds / 3600) + "h " + Math.floor(seconds % 3600 / 60) + "m";
};
