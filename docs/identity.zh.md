# 接入 NyxID 身份

浏览器用户通过 OAuth 登录，助手用 Agent Key 获得文字或语音权限，API 通过 NyxID 服务连接核验智能体调用者的身份。

## 让自己的 Agent 或 Nyx Assistant 发帖

登录本站后，打开「账户 → Agent 服务访问 → 添加到我的 NyxID」。已有一条启用的个人连接时，NyxID 会在 Agent Key 配置中选中它。已有多条连接或连接已停用时，会打开本站的连接列表。首次添加时，在 NyxID 确认或拒绝。确认后返回账户页，选择「配置 Agent Key」并授予代理权限。浏览和网页登录可独立使用。只配置了自定义连接的部署会向已能访问该连接的用户提供 Key 配置入口。

登录本站后，选择「用 Nyx Assistant 访问服务」。NyxID 会显示所需权限。本站已发布目录条目时，申请包含本站、`llm-nyx` 和 `chrono-llm-public`。只有自定义连接时，选择一把已授权这三个服务的个人 Key，服务聊天会继承所选 Key 的权限。授权后输入「在本站创建一条仅自己可见的话题，标题为会议笔记，然后读回标题」。文字助手通过 NyxID MCP 查找并调用本站，与外部 Agent 使用相同的发帖权限。切回页面助手可继续使用语音和界面工具。

## 用 OAuth 接入浏览器登录

1. 为当前部署注册保密 OAuth 客户端。回调地址使用应用的访问源和精确路径 `/api/auth/nyxid/callback`，客户端秘密和 Cookie 加密密钥保存在 API 服务端。如果「账户」页提示未启用登录，可从该页打开配置说明。[配置浏览器登录](../api/oauth.zh.md)
2. 打开「账户」，选择「使用 NyxID 登录」。登录回调成功后，「账户 ID」显示经 NyxID 核验的主体（`sub`）。OAuth 客户端 ID 标识应用。
3. 打开「讨论区」，用这个浏览器会话试着回复一条公开话题。访客无需登录即可阅读公开话题。[讨论区权限](../api/README.zh.md#讨论空间)

<details>
<summary>浏览器会话与讨论权限</summary>

### 从登录回调到退出登录

API 用 PKCE S256 交换授权码，核对 state 和 nonce，验证 ID token 的签名、签发方、受众及有效期。API 从已核验的声明读取主体和可选的显示名称，设置加密的 HttpOnly 会话 Cookie，并通过 `GET /api/auth/nyxid/session` 提供个人资料。会话最长一小时，ID token 提前到期时，会话随之到期。

API 在 MongoDB 中加密保存用于查询组织信息的 OAuth 授权。浏览器会话和访问令牌中任一项到期，授权即到期。「退出登录」会删除授权并清除本站会话。如果删除授权失败，退出操作返回 503，服务恢复后可以重试。轮换 Cookie 密钥会使现有浏览器会话失效。[OAuth 配置与授权有效期](../api/oauth.zh.md)

### 核对讨论区访问权限

在网页上写入讨论需要本站的已登录会话。外部 Agent 也可以通过 NyxID 连接，在资源权限范围内发帖、回复和编辑。私有个人话题仅所有者可见。访问组织内部话题时，API 核验访问令牌的主体，并查询用户在 NyxID 中的当前角色。观察者可以阅读，成员可以发起和回复内部话题，管理员还可以代表组织公开话题。如果内部话题下已有受限回复，管理员尝试公开该话题时，话题仍受保护。[讨论区权限](../api/README.zh.md#讨论空间)

</details>

## 连接 Nyx Assistant 使用文字或语音

在启用了 Nyx Assistant 的部署上，打开面板并选择「连接」，前往 NyxID 核对授权码、Key 所有者和服务列表。挂件预选创建专用 Key。「仅文字聊天」申请 `llm-nyx` 和 `chrono-llm-public` 的 `proxy` 权限。「文字＋语音通话」还会申请 `llm-openai`。SDK 核对获准的服务，并取得可单独撤销的子凭据。父 Key 的秘密保存在 NyxID。

- **未登录 · 助手未连接**

  可以浏览公开话题。要回复，前往「账户」登录。也可以连接助手来查找公开内容。
- **已登录 · 助手未连接**

  可以核对账户 ID，并在讨论区回复公开话题。连接助手后可开始文字聊天，或申请语音权限。
- **未登录 · 助手已连接**

  可以让助手打开工作室或查找公开话题。要让助手读取自己的私有话题，请用拥有这把个人 Key 的账户登录。
- **已登录 · 助手已连接**

  可以让助手查找公开内容。要使用私有讨论工具或让助手代发回复，请确认助手使用的是官方 NyxID 核验的个人 Key，且 Key 属于当前网页登录的账户。访问组织内部话题还需要相应的当前角色。

在输入框发送消息即可试用文字聊天。取得语音授权后，清空输入框，点击「语音通话」并允许使用麦克风。拨号会立即请求浏览器的默认麦克风，并通过 OpenAI 连接建立新的 WebRTC 会话。找不到输入设备时会回到文字输入框，接入麦克风后可以重拨。关闭「启用语音通话」会挂断当前通话并隐藏拨号按钮，浏览器会记住本站的选择。刷新页面会结束正在进行的通话。

<details>
<summary>助手凭据有效期、页面工具与身份绑定</summary>

### 刷新页面、切换账户或断开连接

在支持的浏览器中，SDK 用 AES-GCM 加密子凭据，密文保存在本站 localStorage，不可导出的密钥保存在本站 IndexedDB。恢复前，SDK 会向 NyxID 核验凭据。无法使用安全存储时，子凭据仅放在当前页面内存中。标签页的 sessionStorage 保存面板开合状态、输入草稿和最近的文字对话。核验授权后，挂件恢复当前标签页、门户账户（或访客）与已验证助手授权对应的记录。切换账户或 Key 后会进入各自的对话。尚未完成的授权可在到期前回到原标签页继续。[SDK 会话存储](https://github.com/ChronoAIProject/nyx-assistant-sdk/blob/919e98cbe38bfa83a87e306e597743c5c0c362e8/src/widget-session.ts)

在浏览器退出登录或切换账户后，助手连接仍属于原来的 Key。子凭据到期后需要重新连接。「断开连接」会撤销本次连接取得的子凭据。父 Key 和其他子凭据各有自己的有效期。要换用另一把 Key，先断开再连接。如果撤销失败，请到 NyxID 核对子凭据状态。[SDK 授权与撤销](https://github.com/ChronoAIProject/nyx-assistant-sdk/blob/919e98cbe38bfa83a87e306e597743c5c0c362e8/src/widget-auth.ts) · [NyxID 子凭据生命周期](https://github.com/ChronoAIProject/NyxID/blob/f1661b635c79e1d08dbf3c483ebae218b2f30338/backend/src/services/auth_agent_key_login_service.rs)

### 让助手操作门户

文字聊天和临时语音通话共用一组门户工具。处理请求的模型会收到工具说明和它所调用的工具结果，包括经授权读取的私有讨论内容。

| 对助手说 | 门户执行的操作 |
| --- | --- |
| “打开中文版身份指南” | 打开门户页面、读取身份指南或返回资源链接。语言列表来自门户登记。 |
| “用手机版预览画廊布局” | 修改工作室草稿与预览尺寸。重置会恢复已部署的默认值，导出会下载供开发者采用的配置文件。 |
| “我现在用的是哪个账户？” | 检查是否已登录。身份匹配的个人 Key 可以读取账户详情或退出登录。要登录时，助手打开「账户」页，由访客继续前往 NyxID。 |
| “看看最新的公开话题” | 打开指定讨论空间或话题，匿名分页读取公开话题和回复。列出个人和组织空间时使用门户账户。 |
| “回复这个话题” | 将所请求的回复提交到讨论 API。删除话题或回复前，页面会请访客确认目标及可见范围。 |

助手读取私有讨论或执行任何讨论写入时，需要经官方 NyxID 核验的个人 Key，且所有者与当前登录的浏览器主体相符。API 将当前会话与 `X-Chrono-Expected-Subject` 核对，访问组织数据时还会核对当前角色。发表或编辑评论、编辑话题以及通过助手删除内容时，用 `expectedVisibility` 检测可见范围是否变化。如果另一标签页切换了账户或权限发生了变化，请用匹配的账户和 Key 重新打开讨论。[讨论区权限](../api/README.zh.md#讨论空间) · [工作室配置](../README.zh.md#选布局和配色)

### 为新增的受保护工具绑定身份

1. 在服务端验证浏览器会话，通过可信签发方和 `sub` 标识用户。向 NyxID 核验 Agent Key，读取 SDK 的 `ownerType` 和 `ownerId`（对应 NyxID 的 `owner_type` 和 `owner_id`）、标识父 Agent Key 的 `keyId`、标识子凭据的 `credentialId`，并核对有效期和实际可访问服务。旧版响应可能省略 `ownerType`，依赖所有者类型的绑定应等到类型得到核验后才生效。显示名称和邮箱用于展示。[SDK 身份字段](https://github.com/ChronoAIProject/nyx-assistant-sdk/blob/919e98cbe38bfa83a87e306e597743c5c0c362e8/src/agent-identity.ts)
2. 个人绑定要求所有者类型为 `personal`，所有者 ID 与同一 NyxID 实例中已核验的浏览器主体一致。登记挂件工具时，读取 SDK 已核验的 `widget.access?.ownerType` 和 `widget.access?.ownerId`。挂件支持用 `data-owner-id` 绑定个人，并用 `data-catalog-services` 指定必需的目录服务。连接前设置目标身份，切换账户或工作区时重新创建挂件。后端须独立核验每项受保护操作的授权。
3. 组织 Key 要核对组织 ID、用户目前的成员身份及访问目标资源所需的角色。批准这把 Key 的人、拥有它的组织和浏览器用户可以是不同主体。同时核对服务、操作及资源权限。身份、成员资格或范围无法确认时，拒绝受保护操作。
4. 分别验证个人账户不匹配、组织成员权限不足、子凭据已撤销、浏览器会话已到期和其他标签页切换账户。绑定失败后，受保护的操作应不可用。界面应提示用户更换哪个账户或连接，以及断开时会撤销哪项访问权。[NyxID Agent Key 登录实现](https://github.com/ChronoAIProject/NyxID/blob/f1661b635c79e1d08dbf3c483ebae218b2f30338/backend/src/services/auth_agent_key_login_service.rs)

</details>

## 登记 API 供智能体调用

1. 在门户打开「OpenAPI 规范」，也可以在自己的部署上请求 `GET /api/openapi.json`。这个公开目录包含应用配置操作（`getAppConfig`）、可发现的讨论操作以及受保护的调用者身份操作（`getMyIdentity`）。
2. 将部署的 HTTPS 源地址和供代理发现的 `/api/nyxid/openapi.json` 完整地址 登记为 NyxID 自定义服务。将 `SERVICE_SLUG` 设为服务 slug，将 `SERVICE_ID` 设为登记时返回的连接 ID。运行 `nyxid catalog endpoints "$SERVICE_SLUG" --output json` 检查操作发现结果。在连接上开启签名身份传递，并为 API 配置签发方、JWKS 地址、受众及服务连接 ID。[登记与配置服务连接](../api/README.zh.md)
3. API 就绪后，使用获准访问该连接的 NyxID CLI 会话，通过代理调用 `GET /api/v1/me`。

   ```sh
   nyxid proxy request "$SERVICE_SLUG" api/v1/me --via-service "$SERVICE_ID" --output json
   ```

   请求成功后，核对 `subject` 是否为调用者的主体，并确认 `serviceId` 与 `SERVICE_ID` 一致。配置身份验证后，浏览器直接访问时缺少代理断言，端点返回 401。未启用身份验证时返回 503。

<details>
<summary>代理断言与部署凭据</summary>

NyxID 为每次代理调用注入新的 `X-NyxID-Identity-Token`。API 核验 RS256 签名、签发方、受众、服务 ID 及有效期。断言最长有效 60 秒，API 接受断言前，ReplayGuard 先在共享事件流中登记一次性令牌 ID。[NyxID 签发实现](https://github.com/ChronoAIProject/NyxID/blob/f1661b635c79e1d08dbf3c483ebae218b2f30338/backend/src/services/identity_service.rs) · [ReplayGuard 持久化与恢复](architecture.zh.md)

chrono-cd 应用归个人或组织所有。GitHub Actions 使用另一把有有效期的 Agent Key，将它作为 `CHRONO_CD_API_KEY` 保存在 GitHub 的 `production` 环境中。其权限限于读取指定应用及其状态、更新该应用镜像。首次创建应用后及部署规格变更后，按实际运行的规格刷新权限。轮换时先用新的受限 Key 替换密钥，验证部署后再撤销旧 Key。OAuth 客户端 ID、助手 Agent Key ID、服务连接 ID 和部署所有者 ID 分别标识不同对象。[部署自己的应用](../infra/chrono-cd/README.zh.md) · [限制权限与轮换部署凭据](../infra/chrono-cd/credentials.zh.md)

</details>

[English](identity.md) · [模板快速入门](../README.zh.md)
