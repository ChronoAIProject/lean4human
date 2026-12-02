# Lean4Human

**English** · [简体中文](README.zh.md)

Lean4Human is a public catalog for mathematical problems formalized in Lean. Browse without signing in. [English catalog](https://lean4human-chronoai.apps.nyxid.ai/en/problems) · [中文题库](https://lean4human-chronoai.apps.nyxid.ai/zh/problems)

When a problem is published, search by its permanent `L4H-` number or title. Open the result to read the Lean statement, then select **View repository** or **Open proof file**. Follow the problem repository’s instructions to fork it, edit the proof and open a GitHub pull request.

The catalog is live. The first public problem and a verified proof submission are milestones for the initial release. To contribute to the portal itself, open an issue or submit a pull request in this repository. [Release roadmap #4](https://github.com/the-omega-institute/lean4human/issues/4) · [Portal issues](https://github.com/the-omega-institute/lean4human/issues)

## Portal development

Lean4Human builds on the Chrono App Template. React and TypeScript serve the web interface at `/`. A Rust API built with Axum, Kameo, Tokio and MongoDB runs as a separate service on the same origin at `/api`. [Upstream app template](https://github.com/ChronoAIProject/chrono-app-template) · [Template quick start](https://chrono-app-starter-chronoai.apps.nyxid.ai/en/developers/quickstart) · [API, identity and Assistant](https://lean4human-chronoai.apps.nyxid.ai/en/developers/identity) · [Architecture and data](https://lean4human-chronoai.apps.nyxid.ai/en/developers/architecture) · [Deploy and verify](https://lean4human-chronoai.apps.nyxid.ai/en/developers/deployment)

## Runtime architecture

The architecture guide follows requests from the browser through chrono-cd to the API, NyxID and MongoDB. It explains ReplayGuard and compares MongoDB CRUD, ordered actor commands, and indexed MongoDB and Elasticsearch read models. [Request routing and recovery](docs/architecture.md#runtime-architecture) · [Storage and scaling](docs/architecture.md#choosing-storage-and-scaling-the-service)

## Run Lean4Human locally

Clone this repository or your fork. Install rustup, Node.js 24 LTS, npm and mise. Cargo uses the toolchain pinned in `api/rust-toolchain.toml`. Run the following commands at the repository root.

```sh
mise trust
mise run app-dev
```

Open <http://localhost:5173>. The first start installs both packages. Vite forwards same-origin API requests to port 3001. The same task installs and runs MongoDB 7.0.34 on loopback port 27018. Data persists under `.local/mongodb/`. Press Ctrl+C to stop the local services. [Use an existing database](infra/chrono-cd/README.md#mongodb)

## Connect identity

Choose **API, identity and Assistant** in the developer center to follow a request from a browser or an agent and see which identity reaches the app. Open **Account** to try NyxID sign-in. Use your deployment's own OAuth client for browser sessions and register its `/api/nyxid/openapi.json` document so authorized agents can invoke `getAppConfig` and `getMyIdentity`. [Identity guide](docs/identity.md) · [中文身份指南](docs/identity.zh.md) · [Browser OAuth setup](api/oauth.md) · [Register your API](api/README.md)

## Use Nyx Assistant

Open **Nyx Assistant**, choose **Text only** or **Text and voice calls**, then approve the requested services in NyxID. Try “Show me the Gallery layout in the CMA palette on mobile” in text chat. To talk, leave the composer empty and select **Voice call**. The Assistant requests the browser’s default microphone. If there is no microphone, you can keep typing and call again after connecting one. Open **Settings** and clear **Enable voice calls** to turn voice off. Your browser remembers this choice for the site. Text and temporary voice calls can use the same portal tools. For private discussions, sign in to the portal with the personal account that owns the Assistant key. [Assistant identity, permissions and storage](docs/identity.md)

The API enables the widget by default. Set `NYX_ASSISTANT_ENABLED=false` to turn it off. The browser loads the SDK from the app’s own bundle and uses the official SDK relay. Dependabot checks SDK release tags, web npm packages, Rust crates and GitHub Actions daily. The web lockfile pins the SDK commit. [Web dependencies](web/package.json) · [SDK releases](https://github.com/ChronoAIProject/nyx-assistant-sdk/releases)

## Try the discussion spaces

Open **Discussions** to browse public threads without signing in. Sign in on the **Account** page to start a personal discussion, change its visibility or reply to a public thread, including one published by another organization. In the organization space, members can start internal threads. An administrator controls publication. Comments added to a restricted thread keep their original audience until they are removed. The API enforces that rule on every write. [Live discussions](https://lean4human-chronoai.apps.nyxid.ai/en/discussions) · [Permissions and storage](api/README.md#discussion-spaces)

## Choose a layout and palette

| Layout | Use it for |
| --- | --- |
| Workspace | A dashboard with actions alongside the current configuration |
| Gallery | A card grid for projects, resources or tools |
| Focus | A single task or reading column |
| ChronoAI editorial (`corporate`) | A split masthead and a resource index for a company or team |

Open **Interface studio** and combine a layout with **NyxID** (violet on obsidian), **Metaverse CMA** (lime on graphite) or **ChronoAI** (brand blue, black and white). Preview desktop and mobile sizes. The browser keeps the draft. Use **Export config** to replace the repository's `app.config.json`, set `name` to your app's name and commit. The next API image publishes these defaults for all visitors. [Try the studio](https://lean4human-chronoai.apps.nyxid.ai/en/studio)

New pages inherit the active palette, text color and font. Use the same CSS variables in your components, for example `background: var(--panel)` and `color: var(--fg)`. To apply your brand across the app, add a rule after the preset layer in [theme.css](web/src/theme.css).

```css
:root {
  --accent: #087e78;
  --on-accent: white;
  --text-accent: #68d9d0;
}
```

![Interface studio showing a responsive layout preview](docs/studio.webp)

## Deploy through chrono-cd

Lean4Human production deploys from `dev` to `chronoai/apps/lean4human`. Use the steps below for a separate deployment. [Production deployment #13](https://github.com/the-omega-institute/lean4human/issues/13)

1. Open **Actions → Publish Nyx app** in the repository for that deployment. Enter a project and app name. Leave the organization empty for a personal app, or enter your organization's NyxID UUID.
2. In the successful run's **Summary**, follow the commands to sign in, download the manifests and create the app. Private GHCR packages require pull access.
3. Open the `url` in the response. Check the status command in the Summary for `phase: ready`, ready service replicas and a serving route.

To deploy on merge, configure your repository's default branch, destination variables and production credential. Actions checks the app, publishes both images and verifies the running image digests before reporting the deployment URL. [Deployment, updates and rollback](infra/chrono-cd/README.md) · [Production credential setup](infra/chrono-cd/credentials.md)

## Extend the portal

| Change | Starting point |
| --- | --- |
| Name, default layout or palette | [App configuration](app.config.json) |
| Navigation, overview or studio | [Web entry point](web/src/main.tsx), [overview](web/src/AppPage.tsx), [interface studio](web/src/Studio.tsx) |
| HTTP routes and agent discovery | [API implementation](api/src/main.rs), [OpenAPI definition](api/src/catalog.rs) |
| Documentation and interface language | [Locale registry](locales.json), [message catalogs](web/src/messages), [identity guide](docs/identity.md) |

### Add another language

Add the language code and native label to `locales.json`. English (`en`) is the default. Use the same code for the URL, catalogs and translations, for example `fr`, `/fr/developers/identity` and `README.fr.md`. Copy each feature catalog from `web/src/messages/en/` into `web/src/messages/fr/` and translate values while preserving keys and placeholders. The language selector reads the registry and the UI falls back to default messages for missing keys.

The assistant reads the document language. The bundled SDK supplies English and Chinese widget labels. For another language, the SDK tries its supported browser preferences and then its own default. To translate the widget itself, use an SDK release that includes that catalog.

Keep the English edition at each unsuffixed Markdown path. For each new language add a sibling such as `api/oauth.fr.md` and `docs/identity.fr.md`, translate the text and point its links to the corresponding editions. Include the new language in the selectors of related documents. Open the localized portal, switch languages within a page, follow its setup links and check both sign-in and return navigation. Run the registered web checks after editing the catalogs. [Web checks](.github/workflows/web.yml)

For work on this repository, run `mise run harness-setup` to bind the installed development tools to the current origin and default branch. [Engineering tools](.chrono-harness/USAGE.md) · [Working rules in English](CLAUDE.en.md) · [Product requirements](spec/catalog.json)

The [machine file registry](.chrono-harness/FILEMAP.json) records the files in this host.
