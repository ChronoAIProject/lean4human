# Integrate NyxID identity

Use the browser route to sign in a person, the Assistant route to authorize text or voice tools, and the service route to verify an agent calling your API.

## Post using your Agent Key or Nyx Assistant

Sign in to the site, then choose **Account → Agent service access → Add to my NyxID**. If you already have one active personal connection, NyxID opens Agent Key setup with that connection selected. Multiple or disabled connections open the site’s connection list. For a first connection, review the site in NyxID and confirm or decline. After confirming, return to Account and select **Set up Agent Key** to grant proxy access. You can browse and sign in independently. A deployment with only a custom connection offers key setup to people who already have access.

After signing in to the site, select **Use services with Nyx Assistant** and review the permissions in NyxID. For a published catalog entry, the request includes this site, `llm-nyx` and `chrono-llm-public`. For a custom connection, select a personal key authorized for those three services. Service chat inherits the selected key's grants. Try “Create a private thread called Meeting notes on this site, then read its title back.” Text chat discovers and calls the site's operations through NyxID MCP with the same posting permissions as an external agent. Switch back to the page assistant to use voice and page tools.

## Sign in a browser user with OAuth

1. Register a confidential OAuth client for this deployment. Use the exact callback `/api/auth/nyxid/callback` on your app’s origin and keep the client secret and cookie encryption key on the API. If Account says sign-in is unavailable, open its setup guide. [Configure browser sign-in](../api/oauth.md)
2. Open **Account** and choose **Sign in with NyxID**. After a successful callback, **Account ID** shows the verified NyxID subject (`sub`). The OAuth client ID identifies the application.
3. Open **Discussions** and try replying to a public thread with that browser session. Guests can read public threads. [Discussion permissions](../api/README.md#discussion-spaces)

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

- **Signed out · Assistant disconnected**

  Browse public threads. Open Account to sign in and reply, or connect Assistant to look up public information.
- **Signed in · Assistant disconnected**

  Check your Account ID and reply to public threads in Discussions. Connect Assistant to start a text chat or authorize voice.
- **Signed out · Assistant connected**

  Ask Assistant to open the studio or find public threads. To read your private threads through Assistant, sign in with the account that owns your personal key.
- **Signed in · Assistant connected**

  Ask Assistant to find public content. To use private discussion tools or post replies through Assistant, check that your verified personal key belongs to the signed-in account on the official NyxID service. Internal organization threads also require the appropriate current role.

Type a message to try text chat. With an authorized voice connection, empty the composer, select **Voice call** and grant microphone access. Dialling requests the browser’s default microphone immediately and starts a new WebRTC session through the OpenAI connection. If the browser finds no input, the widget returns to the composer. Connect a microphone to try again. Clearing **Enable voice calls** ends the current call and hides the call button. The browser remembers that setting for the site. Reloading ends a live call.

<details>
<summary>Assistant credential lifetime, page tools and identity binding</summary>

### Refresh, switch accounts or disconnect

On supported browsers, the SDK encrypts its child credential with AES-GCM in local storage and keeps its non-exportable key in IndexedDB on this origin. It verifies the credential with NyxID before restoring it. If secure storage is unavailable, the SDK uses page memory. Tab-local session storage holds the panel state, draft and recent text conversation. After verifying the grant, the SDK restores records for the current tab, portal account (or guest) and verified Assistant grant. A different account or key opens a separate conversation. A pending authorization can resume in its original tab before it expires. [SDK session storage](https://github.com/ChronoAIProject/nyx-assistant-sdk/blob/919e98cbe38bfa83a87e306e597743c5c0c362e8/src/widget-session.ts)

After browser sign-out or an account switch, the Assistant connection still belongs to the original key. Reconnect if the child credential expires. **Disconnect** revokes the child credential issued for this connection. The parent key and other children have their own lifetimes. To use a different key, disconnect first and then reconnect. If revocation fails, check the child credential in NyxID. [SDK authorization and revocation](https://github.com/ChronoAIProject/nyx-assistant-sdk/blob/919e98cbe38bfa83a87e306e597743c5c0c362e8/src/widget-auth.ts) · [NyxID child credential lifecycle](https://github.com/ChronoAIProject/NyxID/blob/f1661b635c79e1d08dbf3c483ebae218b2f30338/backend/src/services/auth_agent_key_login_service.rs)

### Let the assistant use the portal

Text chat and temporary voice calls use the same portal tools. The model serving the request receives the tool descriptions and the results of tools it invokes, including any private discussion content returned by an authorized read.

| Ask the assistant to… | What the portal does |
| --- | --- |
| “Open the identity guide in Chinese” | Opens a portal page, reads the identity guide or returns a resource link. The language list comes from the portal registry. |
| “Preview the Gallery layout on mobile” | Changes the studio draft and viewport. Reset restores the deployed defaults. Export downloads the configuration for the developer to adopt. |
| “Which account am I using?” | Checks sign-in status. A matching personal key can read the account details or sign out. For sign-in, Assistant opens Account so the visitor can continue at NyxID. |
| “Show the latest public threads” | Opens a discussion space or thread and reads public threads and replies anonymously, with pagination. Listing personal and organization spaces uses the portal account. |
| “Reply to this thread” | Submits the requested reply to the discussion API. For deletions, the portal asks the visitor to confirm the target and audience. |

For private reads and all Assistant discussion writes, the tools require a verified personal key from the official NyxID service and a matching signed-in browser subject. The API checks the current session against `X-Chrono-Expected-Subject` and checks the current role for organization data. Comment creation and edits, thread edits and Assistant deletions use `expectedVisibility` to detect audience changes. If another tab switches the account or authorization changes, reopen the discussion with the matching account and key. [Discussion permissions](../api/README.md#discussion-spaces) · [Studio configuration](../README.md#choose-a-layout-and-palette)

### Bind identity for another protected tool

1. Verify the browser session server-side. Identify the user by the trusted issuer and `sub`. Verify the Agent Key with NyxID and read the SDK’s `ownerType` and `ownerId` (NyxID fields `owner_type` and `owner_id`), `keyId` for the parent Agent Key and `credentialId` for its child. Check expiry and effective services. Older responses can omit `ownerType`. A binding that requires a typed owner must wait for a verified type. Display names and email addresses are presentation fields. [SDK identity fields](https://github.com/ChronoAIProject/nyx-assistant-sdk/blob/919e98cbe38bfa83a87e306e597743c5c0c362e8/src/agent-identity.ts)
2. For personal binding, require a `personal` owner whose ID equals the verified browser subject in the same NyxID installation. When registering widget tools, read the SDK-verified `widget.access?.ownerType` and `widget.access?.ownerId`. The widget supports `data-owner-id` for a personal binding and `data-catalog-services` for required catalog identities. Configure the expected identity before connecting and re-create the widget on account or workspace switches. The backend must independently authorize protected operations.
3. For an organization-owned key, verify the organization ID and the user’s current membership and role for the requested resource. The person who approved a key, the organization that owns it and the person using the browser can be different principals. Check service and operation scope as well as access to that resource. Deny access when identity, membership or scope cannot be verified.
4. Exercise mismatched personal accounts, an organization member with insufficient permissions, a revoked child, an expired browser session and an account change in another tab. A failed binding must leave the protected action unavailable. Show the person which account or connection to change and which access will be revoked when they disconnect. [Agent Key login in NyxID](https://github.com/ChronoAIProject/NyxID/blob/f1661b635c79e1d08dbf3c483ebae218b2f30338/backend/src/services/auth_agent_key_login_service.rs)

</details>

## Register your API for agent calls

1. Open **OpenAPI specification** on the portal, or request `GET /api/openapi.json` on your deployment. The public catalog lists the app configuration operation (`getAppConfig`), discoverable discussion operations and the protected caller identity operation (`getMyIdentity`).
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
