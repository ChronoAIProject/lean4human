# 让访客使用 NyxID 登录

[English](oauth.md) · **简体中文**

示例站的 **Account → Sign in with NyxID** 使用 OpenID Connect 授权码流程。登录成功后，页面显示 NyxID 确认的用户身份。部署自己的应用时，使用自己的 OAuth 客户端；Agent 经代理调用 API 的连接另按[服务注册指南](README.zh.md)登记。

## 注册 OAuth 客户端

将 `APP_URL` 设为 chrono-cd 返回的 HTTPS 站点根地址，末尾去掉斜杠。组织应用在下面的注册命令加入 `--org <自己的组织 UUID>`。已登录 NyxID 的终端可以使用以下命令。请在同一个 Bash 会话中执行本页命令，以便临时目录及变量继续有效。

```bash
set +x
umask 077
oauth_dir=$(mktemp -d)
nyxid developer-app create --name 'My Nyx app' --client-type confidential \
  --redirect-uri "$APP_URL/api/auth/nyxid/callback" --allowed-scopes 'openid profile' \
  --delegation-scopes '' --broker-capability false --terminal --output json > "$oauth_dir/client.json"
```

`id` 是公开的客户端 ID，`client_secret` 只交给 API。官方 NyxID 提供 S256 PKCE、RS256 签名和 `client_secret_post`。自托管 NyxID 可通过 API 环境变量 `NYXID_OAUTH_DISCOVERY_URL` 指向其 HTTPS OIDC 发现文档。

## 配置 chrono-cd

设好自己的 `CD_PROJECT`、`CD_APP`、`API_SERVICE`（创建工件中路由为 `/api` 的服务名），组织应用再设置 `CD_ORG`。在 API 服务存入两项密钥，然后将公开配置和密钥名称加入规格。下例读取当前 generation 和完整密钥名称，保留已有配置。

```bash
(
  set -euo pipefail
  app_path="api/v1/projects/$CD_PROJECT/apps/$CD_APP"
  scope=""
  if [[ -n "${CD_ORG:-}" ]]; then scope="?org_id=$CD_ORG"; fi
  openssl rand -base64 32 > "$oauth_dir/cookie-key"
  jq --rawfile key "$oauth_dir/cookie-key" \
    '{NYXID_OAUTH_CLIENT_SECRET:.client_secret,NYXID_OAUTH_ENCRYPTION_KEY:($key|rtrimstr("\n"))}' \
    "$oauth_dir/client.json" |
    nyxid proxy request chrono-cd "$app_path/services/$API_SERVICE/secrets$scope" \
      --method PUT --data - --output json
  nyxid proxy request chrono-cd "$app_path$scope" --output json > "$oauth_dir/app.json"
  jq --arg svc "$API_SERVICE" --arg origin "$APP_URL" --slurpfile client "$oauth_dir/client.json" \
    '{services:{($svc):{env:{PUBLIC_BASE_URL:$origin,NYXID_OAUTH_CLIENT_ID:$client[0].id},
      secret_keys:(((.spec.services[$svc].secret_keys // []) +
        ["NYXID_OAUTH_CLIENT_SECRET","NYXID_OAUTH_ENCRYPTION_KEY"]) | unique)}}}' "$oauth_dir/app.json" |
    nyxid proxy request chrono-cd "$app_path$scope" --method PATCH \
      --header "If-Match:$(jq -r .generation "$oauth_dir/app.json")" --data - --output json
)
```

将需要留存的密钥移入自己的密钥管理器，然后删除本次临时文件。更换 Cookie 密钥会使既有网页会话失效。若仓库已启用自动部署，按[更新部署 Key 权限](../infra/chrono-cd/credentials.zh.md)从新规格刷新受限权限。

打开 `/zh/#account` 完成登录，账户页会显示已核验的账号。本地开发可以使用 `PUBLIC_BASE_URL=http://localhost:5173`，并在测试客户端登记完全相同的回调地址。

## 使用组织讨论区

打开**讨论区**并选择自己所属的组织。登录时 API 申请 `openid profile`。加密的 HttpOnly Cookie 保存已验证的主体、可用的显示名称和指向服务端授权记录的随机标识。浏览器会话最长一小时，ID token 提前到期时会话随之结束。

API 将 OAuth 访问令牌加密存入 MongoDB 的 `discussionOAuthGrants` 集合。授权绑定主体、客户端和当前部署，有效期取会话与访问令牌中较早到期者。MongoDB 通过 TTL 索引清理过期记录。API 在使用前检查到期时间，向 `/oauth/userinfo` 核对令牌主体，再向 NyxID 读取当前组织列表或角色。仅含个人资料的旧会话可重新登录以打开组织讨论区。NyxID 无法核验角色时，依赖该角色的操作暂停。[讨论区权限](README.zh.md#讨论空间)

你在账户页点击「添加到我的 NyxID」时，API 也使用这份授权核对个人连接，并按需申请托管确认链接。[服务目录登记](README.zh.md#为个人用户开放添加入口)

在账户页选择**退出登录**，会删除服务端授权记录并清除本站浏览器会话。若删除授权时 MongoDB 临时不可用，退出操作会返回 503，待数据库恢复后可重新退出。

## 绑定 GitHub 账户

将 GitHub App 的用户授权回调配置为 `PUBLIC_BASE_URL/api/auth/github/callback`。这里的站点来源与 NyxID 登录相同。在 API 服务上设置 `GITHUB_APP_CLIENT_ID`，并从部署密钥存储注入 `GITHUB_APP_CLIENT_SECRET`。两个变量都设置后即可发起绑定。API 仅用用户访问令牌调用一次 GitHub 的 `GET /user`，随后丢弃所有返回的令牌。[GitHub App 用户授权](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-user-access-token-for-a-github-app)

登录 NyxID，打开**账户**页并选择**绑定 GitHub**，使用同一浏览器授权。重新打开账户页会读取当前绑定。选择**解绑 GitHub**即可移除绑定。切换 GitHub 账户时先解绑，再授权所需账户。选择**更新 GitHub 用户名**并重新授权同一 GitHub 账户即可更新展示用户名。如果仍在使用此功能上线前建立的 NyxID 会话，重新登录即可取得包含已验证签发方的会话。

证明贡献查询先通过 `auth::verified_browser_session` 核验当前浏览器会话，再用 `app.github.identity(&session)` 查当前绑定。MongoDB 的 `githubIdentities` 保存四个字符串字段。 `issuer` 和 `subject` 是已验证的 NyxID OIDC 签发方和主体，`githubId` 是 GitHub 正整数账号 ID 的十进制字符串，`login` 用于展示。唯一索引分别覆盖 `(issuer, subject)` 和 `githubId`。按 `githubId` 关联证明作者。解绑删除映射，因此查询 NyxID 用户的贡献时读取当前绑定。

`GET /api/auth/github/identity` 为当前 NyxID 浏览器会话返回 `{enabled, identity}`，其中 `identity` 为 `{githubId, login}` 或 `null`。`POST /api/auth/github/start?lang=zh` 返回 `{authorizeUrl}`。`DELETE /api/auth/github/identity` 在绑定已移除时返回 HTTP 204。两项写操作都要求来源与站点匹配。回调核对发起授权的有效浏览器会话，并在交换授权码前原子消费十分钟有效的 state，交换使用 S256 PKCE。登录后的账户页加载 `web/src/GitHubAccount.tsx`。[HTTP 参考](src/github.rs)
