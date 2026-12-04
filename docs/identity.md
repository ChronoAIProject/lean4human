# Integrate NyxID identity

Use the browser route to sign in a person, the Assistant route to authorize text or voice tools, and the service route to verify an agent calling your API.

## Post using your Agent Key or Nyx Assistant

In **Account → Agent service access → Connect with a CLI assistant**, copy the prompt into your terminal assistant. It checks for the NyxID CLI, guides you through sign-in and connects the site using its published catalog entry or your existing shared connection. For a signed connection it verifies access with a read-only call to `/api/v1/me`. Without access to a shared connection, the prompt can add your own credential-free connection to the public API, including on a new HTTPS deployment. It verifies that connection against `/api/app` and checks operation discovery.

Sign in to the site, then choose **Account → Agent service access → Add to my NyxID**. If you already have one active personal connection, NyxID opens Agent Key setup with that connection selected. Multiple or disabled connections open the site’s connection list. For a first connection, review the site in NyxID and confirm or decline. After confirming, return to Account and select **Set up Agent Key** to grant proxy access. You can browse and sign in independently. A deployment with only a custom connection offers key setup to people who already have access.

After signing in to the site, select **Use services with Nyx Assistant** and review the permissions in NyxID. For a published catalog entry, the request includes this site, `llm-nyx` and `chrono-llm-public`. For a custom connection, select a personal key authorized for those three services. Service chat inherits the selected key's grants. Try “Create a private thread called Meeting notes on this site, then read its title back.” Text chat discovers and calls the site's operations through NyxID MCP with the same posting permissions as an external agent. Switch back to the page assistant to use voice and page tools.

## Manage Agent Key permissions on this site

Sign in and choose **Manage Key access to this site** on the account page. Use the target Key to call `getMyIdentity` through this site's NyxID connection and refresh. The first business call that carries signed parent Key attribution also links the Key. The list shows the public ID of each linked parent Key. Its child credentials share the same settings.

NyxID manages the lifecycle of specialist, per-thread and scheduled credentials. When NyxID signs the stable parent Key ID for one of these calls, the site applies the parent’s limits. A protected call requires signed credential attribution. If rotation gives a replacement Key a new parent ID, link it through `getMyIdentity`, set and verify both applicable limits, then give the replacement to the agent or scheduler.

Choose your personal keys or an organization you currently administer to edit its owner limit. A current deployment organization administrator can choose site management and independently limit a linked Key. Save a selection to apply it and reload its saved settings. An empty selection blocks all registered operations. Restoring inheritance clears the selected layer's restriction.

Every business request must pass both layers and the existing service, membership and resource checks. Reload after an account change or a concurrent edit. Before deploying to an existing site, verify that every serving NyxID signer supplies credential attribution on the REST and MCP paths used by the site. Missing or unrecognized attribution returns HTTP 401 with `credential_attribution_required` on protected proxy calls. After the issuer upgrade, use the Key to call `getMyIdentity` to link it.

## Sign in a browser user with OAuth

1. Register a confidential OAuth client for this deployment. Use the exact callback `/api/auth/nyxid/callback` on your app’s origin and keep the client secret and cookie encryption key on the API. [Configure browser sign-in](../api/oauth.md)
2. Open **Account** and choose **Sign in with NyxID**. After a successful callback, **Account ID** shows the verified NyxID subject (`sub`). The OAuth client ID identifies the application.

<details>
<summary>Browser sessions and discussion permissions</summary>

### Follow the session from callback to sign-out

The API exchanges the authorization code using PKCE S256, checks state and nonce, and verifies the ID token signature, issuer, audience and expiry. It takes the subject and optional display name from the verified claims, sets an encrypted HttpOnly session cookie and serves the profile through `GET /api/auth/nyxid/session`. The session lasts at most one hour and expires earlier if the ID token does.

The API keeps an encrypted OAuth access grant in MongoDB for organization lookups. It expires when the browser session or access token expires, whichever comes first. **Sign out** deletes the grant and clears this site's session. If grant deletion fails, sign-out returns 503 and can be retried after recovery. Rotating the cookie key invalidates existing browser sessions. [Browser OAuth setup and grant lifetime](../api/oauth.md)

### Check discussion access

Browser writes require a signed-in session on the app’s origin. An external agent can also use its NyxID connection to post, reply and edit under the same resource permissions. A private personal thread is visible to its owner. For internal organization threads, the API verifies the access-token subject and checks the current NyxID role. Viewers can read, members can start and reply to internal threads, and admins can also publish on behalf of the organization. An internal thread with restricted replies stays protected when an admin tries to publish it. [Discussion permissions](../api/README.md#discussion-spaces)

</details>

## Connect Nyx Assistant for text or voice

On a deployment with Nyx Assistant enabled, open the panel and choose **Connect**. In NyxID, check the authorization code, the key owner and the services. The widget preselects a dedicated key. **Text only** requests `proxy` access to `llm-nyx` and `chrono-llm-public`. **Text and voice calls** also requests `llm-openai`. The SDK verifies the approved services and receives a separately revocable child credential. The parent secret stays in NyxID.

Type a message to try text chat. With an authorized voice connection, empty the composer, select **Voice call** and grant microphone access. Dialling requests the browser’s default microphone immediately and starts a new WebRTC session through the OpenAI connection. If the browser finds no input, the widget returns to the composer. Connect a microphone to try again. Clearing **Enable voice calls** ends the current call and hides the call button. The browser remembers that setting for the site. Reloading ends a live call.

<details>
<summary>Assistant credential lifetime, page tools and identity binding</summary>

### Refresh, switch accounts or disconnect

On supported browsers, the SDK encrypts its child credential with AES-GCM in local storage and keeps its non-exportable key in IndexedDB on this origin. It verifies the credential with NyxID before restoring it. If secure storage is unavailable, the SDK uses page memory. Tab-local session storage holds the panel state, draft and recent text conversation. After verifying the grant, the SDK restores records for the current tab, portal account (or guest) and verified Assistant grant. A different account or key opens a separate conversation. A pending authorization can resume in its original tab before it expires. [SDK session storage](https://github.com/ChronoAIProject/nyx-assistant-sdk/blob/919e98cbe38bfa83a87e306e597743c5c0c362e8/src/widget-session.ts)

After browser sign-out or an account switch, the Assistant connection still belongs to the original key. Reconnect if the child credential expires. **Disconnect** revokes the child credential issued for this connection. The parent key and other children have their own lifetimes. To use a different key, disconnect first and then reconnect. If revocation fails, check the child credential in NyxID. [SDK authorization and revocation](https://github.com/ChronoAIProject/nyx-assistant-sdk/blob/919e98cbe38bfa83a87e306e597743c5c0c362e8/src/widget-auth.ts) · [NyxID child credential lifecycle](https://github.com/ChronoAIProject/NyxID/blob/f1661b635c79e1d08dbf3c483ebae218b2f30338/backend/src/services/auth_agent_key_login_service.rs)

### Let the assistant use the portal

Text and temporary voice can switch between the catalog and Account, change the site language, and open the sign-in entry. Reading account details or signing out through the Assistant requires a personal key matching the signed-in browser account.

### Bind identity for another protected tool

1. Verify the browser session server-side. Identify the user by the trusted issuer and `sub`. Verify the Agent Key with NyxID and read the SDK’s `ownerType` and `ownerId` (NyxID fields `owner_type` and `owner_id`), `keyId` for the parent Agent Key and `credentialId` for its child. Check expiry and effective services. Older responses can omit `ownerType`. A binding that requires a typed owner must wait for a verified type. Display names and email addresses are presentation fields. [SDK identity fields](https://github.com/ChronoAIProject/nyx-assistant-sdk/blob/919e98cbe38bfa83a87e306e597743c5c0c362e8/src/agent-identity.ts)
2. For personal binding, require a `personal` owner whose ID equals the verified browser subject in the same NyxID installation. When registering widget tools, read the SDK-verified `widget.access?.ownerType` and `widget.access?.ownerId`. The widget supports `data-owner-id` for a personal binding and `data-catalog-services` for required catalog identities. Configure the expected identity before connecting and re-create the widget on account or workspace switches. The backend must independently authorize protected operations.
3. For an organization-owned key, verify the organization ID and the user’s current membership and role for the requested resource. The person who approved a key, the organization that owns it and the person using the browser can be different principals. Check service and operation scope as well as access to that resource. Deny access when identity, membership or scope cannot be verified.
4. Exercise mismatched personal accounts, an organization member with insufficient permissions, a revoked child, an expired browser session and an account change in another tab. A failed binding must leave the protected action unavailable. Show the person which account or connection to change and which access will be revoked when they disconnect. [Agent Key login in NyxID](https://github.com/ChronoAIProject/NyxID/blob/f1661b635c79e1d08dbf3c483ebae218b2f30338/backend/src/services/auth_agent_key_login_service.rs)

</details>

## Register your API for agent calls

1. Request `GET /api/openapi.json` on your deployment. The public catalog lists the app configuration operation (`getAppConfig`), discoverable discussion operations and the protected caller identity operation (`getMyIdentity`).
2. Register the deployment’s HTTPS origin and its agent-facing `/api/nyxid/openapi.json` URL as a NyxID custom service. Set `SERVICE_SLUG` to its slug and `SERVICE_ID` to the returned connection ID. Run `nyxid catalog endpoints "$SERVICE_SLUG" --output json` to check discovery. Enable signed identity propagation on the connection and configure the API with the issuer, JWKS URL, audience and service connection ID. [Register and configure the connection](../api/README.md)
3. Once the API is ready, use a NyxID CLI session authorized for the connection to invoke `GET /api/v1/me` through the proxy.

   ```sh
   nyxid proxy request "$SERVICE_SLUG" api/v1/me --via-service "$SERVICE_ID" --output json
   ```

   In a successful response, check that `subject` identifies the caller and `serviceId` matches `SERVICE_ID`. A direct browser request without a proxy assertion returns 401 when identity verification is configured. With verification disabled, the endpoint returns 503.

<details>
<summary>Proxy assertions and deployment credentials</summary>

NyxID injects a fresh `X-NyxID-Identity-Token` on each proxy call. The API checks the RS256 signature, issuer, audience, service ID and lifetime, which is capped at 60 seconds. ReplayGuard claims the one-use token ID in the shared event stream before the API accepts it. [NyxID identity signer](https://github.com/ChronoAIProject/NyxID/blob/f1661b635c79e1d08dbf3c483ebae218b2f30338/backend/src/services/identity_service.rs) · [ReplayGuard persistence and recovery](architecture.md)

A person or organization owns the chrono-cd application. GitHub Actions uses a separate expiring Agent Key, stored as `CHRONO_CD_API_KEY` in the GitHub `production` environment. Its scope lets Actions read one app and its status and update its images. Refresh the scope from the live spec after first creation and after spec changes. To rotate, replace the secret with a new scoped key, verify a deployment and revoke the old key. The OAuth client ID, Assistant Agent Key ID, service connection ID and deployment owner ID each identify a different object. [Deploy your app](../infra/chrono-cd/README.md) · [Scope and rotate the deployment key](../infra/chrono-cd/credentials.md)

</details>

[简体中文](identity.zh.md) · [Template quick start](../README.md)
