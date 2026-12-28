const CONTEXT = 3;

// Longest common subsequence lengths, from every pair of positions to the end.
const lengths = (a, b) => {
	const table = Array.from({ length: a.length + 1 }, () => new Uint16Array(b.length + 1));
	a.forEach((_, ai) => {
		const i = a.length - 1 - ai;
		b.forEach((_line, bj) => {
			const j = b.length - 1 - bj;
			if(a[i] === b[j]) {
				table[i][j] = table[i + 1][j + 1] + 1;
			} else {
				table[i][j] = Math.max(table[i + 1][j], table[i][j + 1]);
			}
		});
	});
	return table;
};

const split = (text) => {
	return text === "" ? [] : text.replace(/\n$/, "").split("\n");
};

/**
 * Line diff of two small texts.
 * @returns {{ kind: "same"|"add"|"remove"|"skip", text: string }[]}
 */
export const textDiff = (before, after) => {
	const a = split(before);
	const b = split(after);
	const table = lengths(a, b);
	const lines = [];
	let i = 0;
	let j = 0;
	while(i < a.length || j < b.length) {
		if(i < a.length && j < b.length && a[i] === b[j]) {
			lines.push({ kind: "same", text: a[i] });
			i += 1;
			j += 1;
		} else if(j >= b.length || (i < a.length && table[i + 1][j] >= table[i][j + 1])) {
			lines.push({ kind: "remove", text: a[i] });
			i += 1;
		} else {
			lines.push({ kind: "add", text: b[j] });
			j += 1;
		}
	}
	const near = lines.map((_, at) => {
		return lines.slice(Math.max(0, at - CONTEXT), at + CONTEXT + 1).some((line) => line.kind !== "same");
	});
	return lines.reduce((out, line, at) => {
		if(near[at]) {
			return out.concat(line);
		}
		if(out.length > 0 && out[out.length - 1].kind === "skip") {
			return out;
		}
		return out.concat({ kind: "skip", text: "…" });
	}, []);
};
