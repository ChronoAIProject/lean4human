# Register your API with NyxID

**English** · [简体中文](README.zh.md)

Agents can read your app's published configuration and their verified identity through NyxID. Register `GET /api/nyxid/openapi.json` to expose operations whose OpenAPI security allows public or signed proxy calls. The portal’s full HTTP reference, including browser-session operations, is at `GET /api/openapi.json`. When adding business operations, update the HTTP handler and OpenAPI definition in the same change. [HTTP routes](src/main.rs) · [OpenAPI definition](src/catalog.rs) · [Browser sign-in](oauth.md)

## Register the connection

Set `APP_URL` to the HTTPS origin in chrono-cd's deployment response, without the trailing slash. Choose a `SERVICE_SLUG`. Use `nyxid service list --output json` to check for an existing connection with that slug and endpoint. For an existing connection, use its ID with `nyxid service update "$SERVICE_ID" --openapi-spec-url "$APP_URL/api/nyxid/openapi.json"` after the new URL is deployed. This retains the connection ID and its grants. For a new organization connection, get its UUID from `nyxid org list --output json` and add `--org <organization UUID>` to the add command. [Deploy your app](../infra/chrono-cd/README.md)

```sh
nyxid service add --custom --slug "$SERVICE_SLUG" --label "$SERVICE_SLUG" \
  --endpoint-url "$APP_URL" --openapi-spec-url "$APP_URL/api/nyxid/openapi.json" \
  --auth-method none --output json
nyxid catalog endpoints "$SERVICE_SLUG" --output json
```

Save the creation response's `id` as `SERVICE_ID`. Discovery should include `GET /api/app`, `GET /api/v1/me` and the published discussion reads, posts and edits. Run `nyxid proxy request "$SERVICE_SLUG" api/app --via-service "$SERVICE_ID" --output json` to check the deployed name, layout and theme.

Sign in to NyxID as the connection's owner or an organization admin. Open `https://nyxid.ai/keys/<SERVICE_ID>`. The console’s authenticated connection API accepts the JWT propagation settings. In that console page's developer tools, replace the two example values and run the request. A successful response returns HTTP 200, your connection ID, `jwt` and your app's HTTPS origin as the audience. [NyxID connection API](https://github.com/ChronoAIProject/NyxID/blob/898fdf245d7d5b1f0bfb3ae9a00f2e659579133e/backend/src/handlers/keys.rs) · [Console authentication](https://github.com/ChronoAIProject/NyxID/blob/34d0fed24694e82b33c22e73a63527e1b6b59d06/frontend/src/lib/api-client.ts)

```js
const serviceId = 'your connection UUID';
const audience = 'your HTTPS app origin';
const response = await fetch('/api/v1/keys/' + encodeURIComponent(serviceId), {
  method: 'PUT',
  credentials: 'same-origin',
  headers: { 'Content-Type': 'application/json' },
  body: JSON.stringify({
    identity_propagation_mode: 'jwt',
    identity_jwt_audience: audience,
    forward_access_token: false
  })
});
const result = await response.json();
console.log(response.status, result.id, result.identity_propagation_mode, result.identity_jwt_audience);
```

## Let people add the deployment to their own NyxID

Have the NyxID catalog publisher register the deployment’s HTTPS origin as the destination and JWT audience. Use JWT identity propagation, no upstream credential, no access-token forwarding, and the discovery URL `/api/nyxid/openapi.json`. Confirm the intended audience with the publisher. NyxID can automatically provision public credential-free services for every user who lists their connections. A private entry linked through `developer_app_ids` can be provisioned for users who have consented to the site’s OAuth client. [NyxID provisioning rules](https://github.com/ChronoAIProject/NyxID/blob/0b238d0052deb0d2bdeab3feb20985e195361df3/backend/src/services/unified_key_service.rs#L1840)

Set the API environment variables `NYXID_CATALOG_SLUG` and `NYXID_CATALOG_SERVICE_ID` to the published slug and canonical catalog ID. Keep the existing custom connection’s `NYXID_SERVICE_ID`. A catalog-only deployment can set it to the same catalog ID. After restart, `GET /api/app` exposes `agentService.catalogSlug` and a user signed in with hosted NyxID can start setup from Account. The API checks the current subject and personal connections before directing the browser to NyxID. Verify the entire path with an ordinary account. The user grants their own connection UUID to their key. Calling `/api/v1/me` through that connection should return the catalog ID in `serviceId`. The API checks the signature, audience and replay state for each trusted ID.

## Configure and verify the API

Use Bash, curl and jq on your machine. Set `APP_SPEC` to the release artifact's `app.json` file and `CD_APP_PATH` to the application path shown in the workflow Summary. Organization paths include `?org_id=…`. Keep `APP_URL`, `SERVICE_ID` and `SERVICE_SLUG` from registration. Use the discovery document of the NyxID instance that owns the connection. The following example uses the official instance.

```bash
(
set -euo pipefail
DISCOVERY=$(curl -fsS https://api.nyxid.ai/.well-known/openid-configuration)
API_SERVICE=$(jq -er '.services | to_entries[] | select(.value.routes == ["/api"]) | .key' "$APP_SPEC")
ISSUER=$(jq -er '.issuer' <<< "$DISCOVERY")
JWKS=$(jq -er '.jwks_uri' <<< "$DISCOVERY")
jq -n --arg service "$API_SERVICE" --arg issuer "$ISSUER" --arg keys "$JWKS" \
  --arg aud "$APP_URL" --arg id "$SERVICE_ID" \
  '{services:{($service):{env:{NYXID_JWT_ISSUER:$issuer,NYXID_JWKS_URL:$keys,NYXID_JWT_AUDIENCE:$aud,NYXID_SERVICE_ID:$id}}}}' |
  nyxid proxy request chrono-cd "$CD_APP_PATH" --method PATCH --data - --output json
)
```

Once chrono-cd reports the API ready, request your identity through the connection. The response contains the calling NyxID `subject` and the registered `serviceId`.

```sh
nyxid mcp discover --output json | jq --arg slug "$SERVICE_SLUG" --arg id "$SERVICE_ID" '.services[] | select(.service_slug == $slug and .service_id == $id) | .endpoints[] | {method, path}'
nyxid proxy request "$SERVICE_SLUG" api/v1/me --via-service "$SERVICE_ID" --output json
nyxid proxy request "$SERVICE_SLUG" 'api/v1/threads?space=public' --via-service "$SERVICE_ID" --output json
```

The public feed returns a `threads` array, which can be empty. Use the calling agent’s credential when checking MCP discovery. With a key authorized for this connection and its write operations, an external agent can create a private thread as its verified subject. Use the returned thread ID to reply or edit. Read its current visibility before supplying `expectedVisibility`. The example below creates a private thread and adds its first reply.

```bash
THREAD_ID=$(nyxid proxy request "$SERVICE_SLUG" api/v1/threads --via-service "$SERVICE_ID" \
  --method POST --header 'Content-Type:application/json' --data '{"ownerType":"personal","visibility":"private","title":"Draft","body":"First version"}' \
  --output json | jq -er '.thread.id') &&
nyxid proxy request "$SERVICE_SLUG" "api/v1/threads/$THREAD_ID/comments" --via-service "$SERVICE_ID" \
  --method POST --header 'Content-Type:application/json' --data '{"body":"First reply","expectedVisibility":"private"}' --output json
```

A direct request to a configured `/api/v1/me` returns 401. With all four identity environment variables unset it returns 503, while public pages and configuration remain available. [NyxID assertion claims](https://github.com/ChronoAIProject/NyxID/blob/34d0fed24694e82b33c22e73a63527e1b6b59d06/backend/src/services/identity_service.rs)

## Assertion recovery

The API imports the independent Rust library through Cargo. Discussions use the MongoDB driver directly. [chrono-kameo-es](https://github.com/ChronoAIProject/chrono-kameo-es)

Each API process shares one Kameo `ReplayGuard` across its users. Replicas with the same issuer, audience and service ID use the same event stream. The actor accepts an assertion only after the selected event store durably appends it at the expected revision. The stream tracks up to 10,000 unexpired assertion IDs across replicas. Three calls using fresh assertions occupy three entries. On restart, the actor loads the latest snapshot and replays subsequent events.

The default uses `EVENT_STORE_PROVIDER=mongo` and `STATE_STORE_PROVIDER=mongo`. The existing MongoDB database holds event streams and snapshots in separate collections. MongoDB appends with a conditional update and majority journaled acknowledgement. It seals a page every 256 revisions and works on standalone MongoDB or a replica set.

To create a stream in Redis, set `EVENT_STORE_PROVIDER=redis`. Local development starts Redis on port 26379 when proxy identity and this provider are selected. In production, supply `REDIS_URL` as a service secret for a persistent Redis 7.2+ primary with AOF and `noeviction`. Each append pipelines a version-checked `XADD` and `WAITAOF` on the same connection. Set `REDIS_AOF_REPLICAS` for additional replica disk acknowledgements (default 0). Failover must promote a replica containing the acknowledged writes.

Point all replicas at the same stores. The first use binds a stream to the selected event provider in MongoDB. A conflicting provider, an unconfirmed append or a gap after the snapshot yields 503. After five seconds without a claim, the API saves a versioned snapshot. Events are retained by default. With `NYXID_REPLAY_PRUNE_LOGS=true`, each idle pass removes up to 256 events covered by a durable snapshot. Back up the snapshot and its remaining events together.

On the first rollout from the in-memory version, earlier claims exist only in the old processes. To maintain single use across this transition, drain the old replicas and let their assertions expire before admitting new traffic.

## Discussion spaces

Visitors use `/en/#discussions`. The API checks each thread's stored owner and visibility for list, detail and comment access. A signed proxy identity can post, reply and edit with the permissions shown for the resource. Browser writes check the session and origin. Deletions require this browser session.

| Space | Who can read | Who can participate |
| --- | --- | --- |
| Public | Anyone, including anonymous visitors | Any signed-in person can comment, including people outside the publishing organization. |
| Personal | The owner can open their private threads. Everyone can read personal threads the owner publishes. | The owner manages their thread and its visibility. |
| Organization | Current organization admins, members and viewers can open internal threads. Published threads are public. | Members and admins can start and reply to internal threads. A member can edit or delete their own thread. Admins can manage and publish organization threads. |

An existing private or internal thread with comments cannot become public. To publish the topic while preserving earlier replies, create a new public thread. The original can also be published after all restricted comments have been deleted. Narrowing visibility applies to the thread and its replies together. The API checks visibility and permissions again on every change, including changes made through a stale browser tab.

The Assistant’s public read tools fetch without cookies. To use a private read or a write tool, connect a personal Assistant key belonging to the browser account on the official NyxID service. The browser sends `X-Chrono-Expected-Subject` to bind an authorized request to the account it observed. The API compares it with the current authenticated subject and checks the official discovery authority. A mismatch returns `409 account_changed`. For deletion, the portal asks the visitor to confirm the target and its audience. Thread edits, replies and Assistant deletions use `expectedVisibility` to detect audience changes. [How Assistant tools use identity](../docs/identity.md#let-the-assistant-use-the-portal)

The API stores a thread and its replies in one MongoDB document in `discussionThreads`. A write can check the parent audience and change its content atomically on standalone MongoDB. Each thread holds up to 1,000 comments of up to 2,000 Unicode code points each. On a new empty deployment, `GET /api/v1/threads?space=public` returns an empty list. The API verifies the signed proxy subject on each call. A signed organization subject can read its own internal threads. For writes that require an organization role, the API verifies the subject of a forwarded NyxID access token and checks current membership. Members can post internally and edit their own threads. Admins can publish for the organization. The service registration above keeps access-token forwarding disabled. Interactive writes use the browser session. [Browser OAuth setup](oauth.md) · [MongoDB provisioning](../infra/chrono-cd/README.md#mongodb)

From the `api/` directory run `cargo test --locked`. With local MongoDB and AOF-enabled Redis running, use `TEST_MONGODB_URI=mongodb://127.0.0.1:27018 TEST_REDIS_URL=redis://127.0.0.1:26379 cargo test --locked -- --ignored` for database acceptance. CI provisions both services and also reads the public feed through the built API container.

## Provisioning a numbered problem repository

The API creates a GitHub App client from `GITHUB_APP_ID`, `GITHUB_APP_INSTALLATION_ID` and the multiline PEM secret `GITHUB_APP_PRIVATE_KEY`. Set all three in the API service or leave the feature unconfigured. The installation must belong to `lean4human` and cover all repositories including new ones. The creation token requests Repository creation write, Contents read and Metadata read. Hook setup uses a second token with Webhooks write on the verified repository ID alone. The source must be a public GitHub template. [GitHub template generation](https://docs.github.com/en/rest/repos/repos#create-a-repository-using-a-template) · [Repository webhooks](https://docs.github.com/en/rest/repos/webhooks#create-a-repository-webhook)

Set `L4H_PUBLISHER_ORG_ID` to the NyxID organization whose current admins can publish. This value is the NyxID organization ID. The GitHub App ID and its installation ID identify the App and its installation on the GitHub organization `lean4human`. Account linking uses `GITHUB_APP_CLIENT_ID` and `GITHUB_APP_CLIENT_SECRET` for user authorization. [GitHub account linking](oauth.md#link-a-github-account)

`POST /api/v1/admin/problems/{id}/publish` freezes the saved revision, assigns the permanent number, and starts provisioning. Repeating the same draft ID and revision reads the numbered record. `POST /api/v1/admin/problems/{id}/recover` retries from the saved checkpoint using the same BSON ObjectId and number. After an ambiguous GitHub response, the service checks the repository identity and matches the GitHub description to the saved creation identifier. If GitHub supplies a template ID, it must also match the pin. If GitHub returns 404, the service keeps the intent and reports `creation_unconfirmed`. Recovery checks the same name again. Check the remote outcome when an interruption may have occurred between saving the intent and sending the request.

The NyxID discovery document lists the publisher operations. The connection uses a fresh signed identity assertion on each call and injects a short-lived `X-NyxID-Delegation-Token` with `account:read`. The portal checks the token against `/api/v1/users/me/authorization` and `/api/v1/orgs/{id}/authorization` for the active signed subject and its current admin role. If the delegation header is absent, a forwarded NyxID bearer can establish the same role after `/oauth/userinfo` confirms the subject. Browser mutations require the session and same origin. Omit `X-Chrono-Expected-Subject` on proxy calls.

Set `PUBLIC_BASE_URL` to the HTTPS portal origin and inject `GITHUB_REPOSITORY_WEBHOOK_SECRET` from the API secret store. After verifying the repository and its initial tree, provisioning configures an active JSON `workflow_run` hook at `/api/github/webhook` on that origin. The URL uses the publication identifier to identify the hook across retries. After an ambiguous result, retry the publication to find the hook on the same repository and reapply its signing secret. A conflicting hook configuration leaves the publication at `configuring_workflow_hook` with an error.

After the hook is saved, the API binds the empty Mathesis workspace and writes the frozen publication in one GitHub commit. The App installation needs Contents write. The initializer requests this permission on the verified problem repository ID alone and uses `createCommitOnBranch` with the original branch head. It changes `lean/targets.json` and the repository identity in both `.chrono-harness/template-answers.yml` files. The commit also creates `lean/preparation/portal-publication/README.md` (title, original statement, source, assumptions and preparation instructions) and `Target.lean` in that directory. It writes the frozen title, original statement, source and assumptions as a manuscript at `sources/portal-publication.md`. The same commit registers all three new paths in the destination FILEMAP when present. Recovery checks the files at immutable revisions and saves the verified GitHub commit for the admin page's **Open frozen publication input on GitHub** link. Existing workspaces awaiting admission can receive missing publication files and registrations using the verified current head. Saved preparation links and existing files are preserved. [Template workflow and ownership](https://github.com/the-omega-institute/lean4human-prover-template/blob/a303e47a6fb6b9cd6970b4e58124ec56117e877d/PROJECT.md) · [Mathesis proposition worksheet](https://github.com/the-omega-institute/lean4human-prover-template/blob/a303e47a6fb6b9cd6970b4e58124ec56117e877d/lean/PROPOSITION.md) · [GitHub atomic commit](https://docs.github.com/en/graphql/reference/mutations#createcommitonbranch)

The admin editor offers two Lean input formats. Closed proposition mode (`leanInputKind: "proposition"`) accepts an expression such as `∀ n : Nat, n + 0 = n`. It constructs `Target.lean` by prefixing `import Mathlib\n\ndef wishpool_target_prop : Prop := (\n` and appending `\n)\n`. Complete file mode (`leanInputKind: "file"`) takes the full UTF-8 `Target.lean` with a Mathlib import, any permitted definitions and `def wishpool_target_prop : Prop := ...`. Upload a file to preserve its line endings and final newline exactly. Existing saved inputs and API requests without `leanInputKind` use file mode. The original input and format freeze with the publication revision. A new draft in the editor defaults to proposition mode. Preview is optional.

The preparation directory supplies the exact candidate file and the administrator's supplied text. It stays preparing until maintainers supply the original manuscript member, a valid proposal, an independent source audit, protected owner PR and original Mathesis default-branch elaboration. The strict registry remains empty for a new preparation because those inputs are required even for a native preparing row. After the evidence arrives, **Resume publication** verifies the registered open question against the candidate file bytes, source, admitting merge and `paper-elaboration-<commit>` assets and run attempt. Empty and preparing workspaces or missing elaboration stay at `awaiting_target`. Conflicts show the saved provisioning error. A verified target and `ready` are written together, then the catalog links to the pinned Target.lean file and the GitHub contribution editor. Ordinary proof PRs continue through the trusted proof workflow. The public proof status requires a verified `proved` receipt.

### External source deliveries

Configure `L4H_SOURCE_PUBLISHERS` as a JSON object mapping each producer label to its exact NyxID proxy subject. An absent or empty map disables intake. Use the existing signed NyxID assertion configuration, audience and service ID. Every request uses a fresh assertion; the same immutable request bytes may be retried. Publisher administration uses the current publishing organization role.

`PUT /api/v1/source-deliveries/{key}` admits one authorized public source package (`mathesis.source-delivery.v1`). Compute `key` as the lowercase SHA-256 of the UTF-8 compact JSON array `["mathesis.source-delivery.v1", producer, workId, sourceVersion, claimsRevision, claimId, deliveryRevision]`. Use a string or `null` for `claimsRevision`, and positive integer `deliveryRevision`. The body contains `schema`, `identity`, `content` (the existing content fields in complete file mode) and `sourceEvidence` (see OpenAPI for required fields). Include the exact full Lean bytes, original source digests, locator, attribution and licence, original proposal and audit digests, target kind and ID, original checker revision, registry environment and three environment-file hashes. `provenance` carries only public transfer-authorized original evidence references and is included in the generated preparation README.

New acceptance returns HTTP 202 with an assigned permanent number and `queued` stage. An exact-byte retry returns HTTP 200 with the same delivery receipt; changed bytes under the same key return 409. `requestDigest` is SHA-256 of the exact UTF-8 request body. Save that body before delivery. `GET` on the same path reconciles a lost response. `POST` on the path with `/recover` starts or resumes the existing provisioning checkpoints. The sending worker repeats recovery only for the accepted key and reads back progress. `problem.target` becomes available after destination-native owner admission, pinned elaboration, target-byte verification and matching registry environment and environment-file hashes. Original audit/checker identity remains source provenance. Incompatibility reports the existing workspace/admission conflict. A target never becomes `ready` solely from an external assertion.

The receipt's `results` contains the first persisted verified record for each outcome of the exact destination target. Written-result negation is `source_conflict`; open-question negation is `disproved`. Positive proof records retain their existing attribution and public status. These negative results are available through the authenticated producer readback. Library integration and cross-venue credit remain separate consumers of original evidence. [API schema](src/publishing-openapi.json) · [Integration issue](https://github.com/the-omega-institute/lean4human/issues/37)
