import { currentRoute, el, mount, router, state, when } from "@nemanjan00/qrp";
import { Button, Toaster } from "@nemanjan00/qrp-shadcdn";
import "./style.css";
import api from "@/services/api/index.js";
import { Nothing } from "@/components/page/index.js";
import { PublicShell } from "@/components/public-shell/index.js";
import { Shell } from "@/components/shell/index.js";
import { BuildPage } from "@/pages/build/index.js";
import { BuildsPage } from "@/pages/builds/index.js";
import { CatalogPage } from "@/pages/catalog/index.js";
import { CatalogPackagePage } from "@/pages/catalog-package/index.js";
import { LoginPage } from "@/pages/login/index.js";
import { NamesPage } from "@/pages/names/index.js";
import { OverridesPage } from "@/pages/overrides/index.js";
import { PackagePage } from "@/pages/package/index.js";
import { PackagesPage } from "@/pages/packages/index.js";
import { ReposPage } from "@/pages/repos/index.js";
import { SessionPage } from "@/pages/session/index.js";
import { SessionsPage } from "@/pages/sessions/index.js";
import { SetupPage } from "@/pages/setup/index.js";
import { isRoute, routeTable, setTitle } from "@/utils/routes/index.js";
import { applyTheme } from "@/utils/theme/index.js";

const PAGES = {
	catalog: CatalogPage,
	catalogPackage: CatalogPackagePage,
	setup: SetupPage,
	packages: PackagesPage,
	package: PackagePage,
	builds: BuildsPage,
	build: BuildPage,
	sessions: SessionsPage,
	session: SessionPage,
	repos: ReposPage,
	names: NamesPage,
	overrides: OverridesPage
};

/** The names titles in routes.json use for a route's parameters, before data arrives. */
const titleData = (params) => ({
	package: { name: params.name || "" },
	build: { package: "", version: "" },
	session: { session: { package: "" } }
});

const access = state({ signedIn: api.signedIn() });

const isAdmin = () => /^\/admin(\/|$)/.test(currentRoute.path);

/** Pages with a parameter are rebuilt when it changes: the router keeps their route mounted. */
const wrap = (name, page) => (outlet) => {
	const parameter = () => Object.values(currentRoute.params)[0] || "";
	// The address changes before the router removes the old page, which must not react to it.
	let last = "";
	const current = () => {
		if(isRoute(name, currentRoute.path)) {
			last = isAdmin() && !access.signedIn ? "login" : "page:" + parameter();
		}
		return last;
	};
	outlet.append(el("div", { class: "contents" }, when(current, (key) => {
		if(key === "login") {
			return LoginPage(() => {
				access.signedIn = true;
			});
		}
		setTitle(name, titleData(currentRoute.params));
		return page(parameter());
	})));
};

const NotFound = (outlet) => {
	outlet.append(el("div", { class: "contents" }, Nothing({
		title: "Page not found", description: "This address does not exist.", action: Button({ as: "a", href: "/" }, "Packages")
	})));
};

const App = () => {
	const outlet = el("div", { class: "min-w-0" });
	router(routeTable(PAGES, wrap), outlet, { notFound: NotFound });
	// The one outlet moves between the frames, so pages do not care which one they are in.
	return el("div", { class: "contents" }, when(() => {
		if(!isAdmin()) {
			return "public";
		}
		return access.signedIn ? "admin" : "bare";
	}, (frame) => {
		if(frame === "admin") {
			return Shell(outlet);
		}
		return frame === "public" ? PublicShell(outlet) : outlet;
	}));
};

applyTheme();

const root = document.getElementById("app");
// The server's plain version has done its job.
root.replaceChildren();
mount(root, App);
mount(document.body.appendChild(el("div")), () => Toaster({ position: "bottom-right" }));
