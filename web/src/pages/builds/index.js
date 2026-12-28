import { when } from "@nemanjan00/qrp";
import { Button, Card, CardContent } from "@nemanjan00/qrp-shadcdn";
import api from "@/services/api/index.js";
import { BuildTable } from "@/components/build-table/index.js";
import { Loaded, Nothing, Page, live } from "@/components/page/index.js";

export const BuildsPage = () => {
	const builds = live(api.getBuilds);
	return Page({ title: "Builds", description: "Newest first, tuning drafts included" },
		Loaded(builds, () => when(() => builds.data.length > 0,
			() => Card(CardContent(BuildTable(() => builds.data))),
			() => Nothing({
				title: "No builds yet", description: "Open a package to start one.", action: Button({ as: "a", href: "/admin" }, "Packages")
			}))));
};
