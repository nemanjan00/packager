import { el, list, state, when } from "@nemanjan00/qrp";
import { relTime } from "@nemanjan00/qrp/format";
import {
	Button, Card, CardContent, CardDescription, CardHeader, CardTitle, Table, TableBody, TableCell, TableHead, TableHeader,
	TableRow, Tabs, TabsContent, TabsList, TabsTrigger, toast
} from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { DependencyTree } from "@/components/dependency-tree/index.js";
import { Loaded, Nothing, Page, live } from "@/components/page/index.js";
import { RepoSetup } from "@/components/repo-setup/index.js";
import { StatusBadge } from "@/components/status-badge/index.js";
import { showError } from "@/utils/errors/index.js";

const REFRESH = 5000;

const recheck = () => {
	api.recheck()
		.then(() => toast.success("Check started", { description: "Broken packages are rebuilt automatically." }))
		.catch(showError);
};

const Contents = (repo) => {
	return when(() => repo().packages.length > 0, () => Table(
		TableHeader(TableRow(TableHead("Package"), TableHead("Version"), TableHead("Target"), TableHead("Last check"))),
		TableBody(list(() => repo().packages, (entry) => entry.package + "@" + entry.target, (entry) => TableRow(
			TableCell(el("a", { class: "font-medium hover:underline", href: "/admin/packages/" + entry.package }, entry.package)),
			TableCell({ class: "tabular-nums" }, () => entry.version + "-" + entry.release + (entry.rebuild ? " rebuild " + entry.rebuild : "")),
			TableCell(entry.target),
			TableCell(when(() => entry.checked_at, () => el("span", { class: "flex items-center gap-2" },
				StatusBadge(() => entry.check_error ? "failed" : "passed"),
				el("span", { class: "text-muted-foreground" }, () => relTime(entry.checked_at))),
			() => el("span", { class: "text-muted-foreground" }, "Not yet"))))))),
	() => Nothing({ title: "Empty repository", description: "Publish a build for this release." }));
};

const RepoPanel = (data, release, view) => {
	const repo = () => data.data.repos.find((candidate) => candidate.release === release);
	const names = () => repo().packages.map((entry) => entry.package).filter((name, at, all) => all.indexOf(name) === at);
	return TabsContent({ value: release }, el("div", { class: "grid items-start gap-4 xl:grid-cols-2" },
		Card(CardHeader(CardTitle("Contents"), CardDescription(() => repo().arches.join(", "))), CardContent(Contents(repo))),
		Card(CardHeader(CardTitle("Use it"), CardDescription("Adds the signing key and the repository")),
			CardContent({ class: "flex flex-col gap-3" }, RepoSetup(repo().setup.trim()),
				when(() => names()[0], (name) => RepoSetup(repo().install.replace("{package}", name))))),
		// Hidden tabs are built too, so load this only for the open one.
		when(() => view.release === release && names().length > 0, () => DependencyTree(release))));
};

export const ReposPage = () => {
	const data = live(api.getRepos, REFRESH);
	return Page({
		title: "Repositories",
		description: () => data.data ? "Signed with " + data.data.fingerprint : "",
		actions: [Button({ size: "sm", variant: "outline", onclick: recheck }, "Check packages")]
	}, Loaded(data, () => {
		// The set of releases only changes when the service restarts.
		const releases = data.data.repos.map((repo) => repo.release);
		const view = state({ release: releases[0] });
		return Tabs({ value: [view, "release"] },
			TabsList({ class: "h-auto flex-wrap" }, ...releases.map((release) => TabsTrigger({ value: release }, release))),
			...releases.map((release) => RepoPanel(data, release, view)));
	}));
};
