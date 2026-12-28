const DAY = 24 * 60 * 60 * 1000;

const midnight = (now) => new Date(now.getFullYear(), now.getMonth(), now.getDate()).getTime();

/**
 * Groups builds or sessions by when they started, with what still runs on top.
 * @param {{ status: string, created: string }[]} items newest first
 * @param {Date} now
 */
export const groupByDay = (items, now) => {
	const today = midnight(now);
	const groupOf = (item) => {
		if(["queued", "running"].includes(item.status)) {
			return "In progress";
		}
		const created = new Date(item.created).getTime();
		if(created >= today) {
			return "Today";
		}
		return created >= today - DAY ? "Yesterday" : "Earlier";
	};
	return ["In progress", "Today", "Yesterday", "Earlier"]
		.map((title) => ({ title, items: items.filter((item) => groupOf(item) === title) }))
		.filter((group) => group.items.length > 0);
};
