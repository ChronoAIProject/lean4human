# 产品验收标准

[English](catalog.json) · [中文快速入门](../README.zh.md)

## 查询固定目标的已验证证明及贡献者

`lean4human/proof-history`

门户保存已发布目标的已验证证明提交，并提供原始 CI 运行次数和 PR 链接。

- GitHub App 或题目仓库签名的完成事件，按登记的安装、仓库和运行次数去重入库。发布管理员可重放原运行次数。门户核对独立工作流的固定版本、原 PR 和提交、已发布的目标与环境、正向回执与原始内核日志后，公开历史显示「已证明」。
- 门户可在收到签名的运行中事件后，趁 GitHub 仍指向该次运行，在收件箱保存固定工作流来源。如果第一次成功的通知晚于重跑失败，门户可用保存的原始来源核验第一次运行。来源缺失或不一致时保留待核验状态。
- 后续运行失败或 PR 关闭后仍可查原证明 SHA 和运行次数。同一证明提交重送后只有一条历史记录。
- 以 PR 作者的 GitHub 数字 ID 补充署名，并匹配当前账户绑定。

## 从绿色模板首次安装

`template/install-new-template-host`

用户通过 GitHub 模板创建新仓并克隆，安装 mise 后即可从已生成的宿主配置完成首次安装。

- 在未安装 Python 的新检出执行登记的 harness-setup，可从工作树外的安装目录运行所选发行工具。

## 从模板启动自己的 Nyx 应用

`app/full-stack`

后端采用 Rust、Axum、Kameo、Tokio 和 MongoDB 驱动，通过 OpenAPI 发布接口目录。

开发者从 GitHub 模板创建仓库，使用一个本地入口启动独立的网页和 API。网页同源读取 API 发布的应用配置。

- 新检出可启动网页、访问两个服务的健康端点，并从 /api/app 读取自己的应用名称与默认外观。
- 受保护的只读示例接口校验 NyxID 为当前服务签发的身份。未启用身份接入时，公开网页仍可用。
- 本地开发入口在回环地址启动可持久保存数据的 MongoDB，或使用开发者提供的 MONGODB_URI。重启 API 后仍能读取讨论。

## 预览与采用通用布局和品牌配色

`app/appearance`

开发者可在浏览器将工作台、画廊、专注阅读、ChronoAI 编辑式布局与 NyxID、Metaverse CMA、ChronoAI 三套配色自由搭配。

- 12 种组合均可预览与导出；窄屏可操作，刷新可继续编辑。
- 导出的 app.config.json 可以直接替换仓库默认配置。重新启动 API 后，新访客看到所选外观。

## 使用派生仓自己的镜像与 NyxID 身份部署

`app/chrono-cd`

开发者从自己的仓库发布前后端镜像，使用 chrono-cd 在个人或组织空间创建应用并更新版本。

- 工作流发布 linux/amd64、数字非 root 用户的两个 GHCR 镜像。规格引用实际构建摘要，服务名取自开发者输入的应用。
- 首次创建与已有应用更新使用平台提供的并发保护和部分更新语义。平台为同一站点的 / 和 /api 路由到相应的健康服务。
- 每个 PR 都产生统一的 check，受影响的检查通过后才可合入。启用 CD 的下游仓在默认分支发布，只使用本仓 GitHub production 环境和限定应用的部署凭据。
- 自动部署使用本次构建的工件，保留已有配置，核对目标 generation、路由、就绪副本和运行镜像摘要，并可从 GitHub production 部署记录与 Summary 打开本次验收的站点。
- 新应用创建托管 MongoDB 并将连接地址和数据库名绑定到 API 服务。已有应用可以添加数据库及绑定，并保留原有服务及其环境配置。

## 浏览器登录和服务注册

`app/nyxid-account`

访客使用 NyxID 登录并退出。开发者将同源 API 作为 NyxID 自定义服务登记。

- 配置保密 OAuth 客户端后，网页以授权码与 PKCE 登录，显示验证的主体并可退出。未配置的派生仓能进入设置说明。
- NyxID 从登记的 OpenAPI 地址发现公开操作和接受代理身份的操作。需要浏览器会话的操作收录在完整 HTTP 参考。获准的 Agent 可以通过连接验证调用者主体和服务 ID，并读取公开讨论列表。同一断言跨副本及重启只接受一次。actor 通过 chrono-kameo-es 执行命令。站点用选型表对照 MongoDB CRUD、纯内存、异步写回、持久化优先、MongoDB 和 Elasticsearch 投影的应答、恢复与扩容边界。指南说明异步写回队列可独立选择有界内存（默认）、Redis Streams 或 Kafka，并给出确认时刻和流的所有权约束。默认用 MongoDB 存事件和快照，事件也可使用 Redis Streams。从快照恢复后重放后续事件，按配置在空闲时回收快照已覆盖的日志。

## 将 GitHub 账户绑定到 NyxID

`app/github-account-binding`

参与者在登录后的账户页绑定或解绑用于提交证明的 GitHub 账户。贡献查询使用 GitHub 数字账号 ID 关联作者。

- 从 GitHub 返回或重新打开账户页时读取实际绑定。解绑移除当前账户的映射。
- 同源请求发起授权。回调核对原浏览器会话并原子消费十分钟有效的 state，使用 S256 PKCE 交换授权码。
- 两个 NyxID 主体并发绑定同一个 GitHub ID，或一个主体尝试绑定不同 GitHub ID 时，唯一索引保护已有归属。再次授权同一 GitHub ID 时更新展示用户名。
- MongoDB 仅保存已验证的 NyxID 签发方和主体、十进制字符串形式的 GitHub ID，以及展示用户名。访问令牌仅用于读取本次授权的 GitHub 用户。[需求 #8](https://github.com/the-omega-institute/lean4human/issues/8)

## 在账户页查找自己已验证的 Lean 证明贡献

`lean4human/account-proof-contributions`

- 登录后按 NyxID 签发方和主体读取当前 GitHub 绑定。绑定前已验证的贡献会显示，GitHub 改名后仍按数字 ID 匹配。解绑立即移除贡献视图，新绑定显示对应账号的历史。
- 只显示已发布目标的正向证明，同一仓库和 PR 只显示一条。每条链接到已就绪的题目、PR、通过验证的提交和原验证运行的具体尝试。
- 重复记录不会跨页重复显示，后续失败不会移除先前已通过的证据。解绑保留公开证明的署名。[需求 #10](https://github.com/the-omega-institute/lean4human/issues/10)

## 在公开、个人及组织空间讨论

`app/discussions`

访客可以浏览已公开的话题。登录后可以在自己的 NyxID 身份有权访问的空间管理话题和评论。

- 任何人都可以阅读公开话题和评论。任何本站已登录浏览器用户都可回复，包括发布组织以外的人。个人私有话题只有所有者能够访问。
- 组织当前的观察者可以阅读内部话题。成员还可以发起内部话题并评论。管理员可以管理话题并代表组织发布。角色被撤销后访问立即受限，角色查询失败时不授予组织权限。
- 列表、详情和评论都按话题已存储的所有者及可见范围判定。通过 NyxID 签名校验的代理主体可以按所有权、组织角色及可见范围发帖、回复和修改话题或回复。删除需要本站的已登录浏览器会话。
- 同时尝试发布话题和添加受限评论时，原有受限回复仍然保密。公开已有受限话题前须先清空评论。客户端按旧可见范围提交或修改评论时，服务端拒绝这次写入。
- 重启 API 后仍能从独立 MongoDB 读取原话题。每个话题和有数量、长度上限的评论放在同一文档，使写入能同时核对范围并修改内容。CI 使用 MongoDB 验证角色变化、并发公开和分页，并通过构建出的 API 镜像读取公开话题列表。[需求 #16](https://github.com/ChronoAIProject/chrono-app-template/issues/16)

## 为编号命题创建证明仓库

`app/numbered-repository-provisioning`

门户使用发布组织的 GitHub App，从登记的公开证明模板生成 `lean4human/problem-NNNNNN` 公开仓库。重试沿用原题号和持久化的创建证据。

- 建仓前核对安装覆盖新仓并授予 Repository creation 写入及 Contents 读取，令牌限定为这两项及 Metadata 读取。核对源仓是公开模板，保存模板默认分支的提交和树及本次创建标识。
- 建仓响应不明时，核对公开仓身份与本次创建标识。GitHub 返回模板 ID 时也核对其值。归属不明的同名仓保持原样，管理员能看到冲突。
- 核对初始提交的树与模板树一致后，保存初始提交及十进制字符串形式的仓库 ID 和 App 安装 ID。模板的固定目标验证通过前，题目保留供应中状态。[需求 #6](https://github.com/the-omega-institute/lean4human/issues/6)
- 交给目标初始化前，使用仅限已核验仓库 ID 且授予 Webhooks 写入的令牌，在该仓配置启用的 JSON `workflow_run` webhook。向 HTTPS 门户的 `/api/github/webhook` 投递仓库密钥签名的事件。保存 webhook ID，响应不明时按原发布标识恢复该 webhook，保留其他 webhook。公开证明状态以核验后的 `proved` 回执为准。[需求 #9](https://github.com/the-omega-institute/lean4human/issues/9)
- 仓库和 webhook 核验后，在同一个 GitHub 提交中改绑空的 Mathesis 登记表和两个 harness 应答文件，并在 `lean/preparation/portal-publication/` 写入冻结的准备输入。仅为已核验的仓库 ID 申请 Contents 写入权限，按原分支提交核对后写入。恢复时核对原仓及其分支，旧版已改绑工作区可按已验证的当前提交补写缺失的准备文件，保护已有文件。
- 空登记表、准备中的目标或尚缺匹配默认分支演绎证据的目标留在公开题库之外。仅采纳单一已准入的开放命题，且 `Target.lean` 与由冻结格式和文本生成的 Lean 文件逐字节相同。核验原始来源和审核材料、维护者 PR 和固定 Mathesis 演绎记录属于同一仓库及基线，再原子保存目标和 `ready` 状态。

## 用 Nyx Assistant 文字聊天、语音通话和操作门户

`app/nyx-assistant`

访客为文字聊天和临时语音通话授权助手 Key，两种模式可通过同一组已登记的页面工具操作门户。

- API 未设置环境变量时启用，显式 false 时不加载挂件代码。外观导出不携带助手开关。
- 助手入口和已打开的聊天面板使用站点当前配色。在工作室预览其他配色时，挂件原地更新。
- 在支持的浏览器上，SDK 重新核验并恢复加密的子凭据。在原标签页和门户账户下刷新，可以恢复同一子凭据的面板开合状态、草稿和最近的文字对话。账户或凭据改变后，记录分别存放。刷新会结束进行中的语音通话。
- 访客可以在挂件内开关语音。拨号时由 SDK 向浏览器请求默认麦克风，开发者无需配置设备。没有输入设备时可继续输入文字，接入麦克风后可以重拨。
- 访客授予麦克风权限后，可使用已授权的 llm-openai 连接开始临时语音通话。文字和临时语音都能导航、切换已登记的语言、查找资源、预览、重置或导出工作室布局。
- 公开讨论支持匿名读取。读取私有内容和写入都要求已核验的个人助手 Key 与当前浏览器用户及 NyxID 签发方一致。API 在执行请求时核对浏览器主体、组织角色及可见范围。
- 访客可以通过工具登录、退出账户，浏览讨论空间，分页读取话题和评论，按权限创建、编辑或删除。删除话题或评论前，页面展示删除目标和可见范围，由访客确认。[需求 #23](https://github.com/ChronoAIProject/chrono-app-template/issues/23) · [需求 #24](https://github.com/ChronoAIProject/chrono-app-template/issues/24) · [需求 #26](https://github.com/ChronoAIProject/chrono-app-template/issues/26)

## 从开发者中心创建和发布应用

`app/developer-portal`

从主导航和概览进入双语开发者中心，打开快速开始、API 与身份、架构与数据、部署与验证四个专题。

- 专题地址可分享。刷新、前进后退和切换语言后仍可定位专题，桌面和窄屏均可使用。已有身份指南地址和助手工具可直达身份专题。
- 模板作者能新建仓库、本地启动并读取同源配置，预览和导出布局，再按首次上线或更新说明核对已就绪的发布。
- 开发者可分别选择网页登录、助手授权或代理服务注册并核验结果，架构专题与仓库读者共用请求路径、存储选型、恢复和扩容说明。
- 身份指南说明浏览器登录、助手子凭据、代理服务断言和部署凭据的主体、作用域及生命周期，在开发者参考之前列出网站登录与助手连接的四种组合，逐项给出可执行的操作和下一步，并提供账号与讨论区入口。

## 站点与仓库文档可扩展的多语言支持

`app/localization`

首次访问默认英文，可选择简体中文；URL 指定语言，浏览器记住选择。

- 导航、界面工作室、身份与账户页以及 OAuth 返回保留所选语言。语言切换保留当前页面及已打开的助手。
- 仓库指南提供英文、简体中文及语言切换入口。增加语言只需登记代码及翻译资源，无需增加业务分支。

## 发布已保存的 Lean 命题

`lean4human/problem-publishing`

部署者在 API 设置 `L4H_PUBLISHER_ORG_ID`。当前发布组织的 NyxID 管理员可从账户页进入命题发布，使用英文或简体中文保存、重开并预览草稿。每次请求都重新查询组织角色，写请求同时校验浏览器来源。

- 首次发布需要题名、数学原文和 Lean 陈述。请求只提交已保存的版本号。服务端冻结该版本的题名、原文、来源、假设和 Lean 陈述，同时记录发布者和永久题号。冻结 Lean 输入格式，完整文件保持原字节，封闭 Prop 表达式生成确定的 `wishpool_target_prop` 模块。
- 所有学科共用同一序列。数据库用 BSON int64 存储题号，显示时在 `L4H-` 后补足至少六位。并发发起或重启后重送同一草稿版本，均读取该草稿原来的题号。序列允许跳号。
- 管理员可用 `POST /api/v1/admin/problems/{id}/recover` 按原 BSON ObjectId 从已编号发布记录的检查点继续建仓。请求无需提交编辑版本。
- 学科按独立标签保存，可直接录入新标签。来源可用原创说明或自由文本。结构化文献可保存书目信息、DOI、带版本的 arXiv ID、公开链接和原文位置。
- 已编号命题可按当前版本修正显示题名、学科和文献。冻结输入、仓库、目标和证明记录继续关联原题号。
- 首次发布冻结已保存版本后启动建仓。建仓按原 BSON ObjectId 读取发布记录，使用数字 `number` 生成 `problem-{number:06}`，并保留 `frozen` 供初始化使用。
- 后台显示建仓步骤、已验证的仓库及固定提交的冻结输入链接和失败信息。仓库验证后处于 `awaiting_target`，读回已准入且与候选 Lean 文件匹配的目标及原始演绎证据后才设置 `stage: ready` 并进入公开题库。[发布 #5](https://github.com/the-omega-institute/lean4human/issues/5) · [建仓 #6](https://github.com/the-omega-institute/lean4human/issues/6) · [学科 #14](https://github.com/the-omega-institute/lean4human/issues/14) · [文献 #15](https://github.com/the-omega-institute/lean4human/issues/15)

## 在公开题库查找 Lean 命题与已验证的证明

`lean4human/public-proof-catalog`

- 匿名访客从中英文首页进入题库，用题号或标题搜索，选一个或多个学科，按证明状态和分页浏览。默认展示待证明题，只有已就绪的题可被访问。
- 访客可分享带语言和题号的永久链接。详情显示冻结的题目原文、假设、完整 Lean 陈述和自由文本来源，以及当前学科、引文和原文定位，并链接仓库及固定提交中的目标文件及默认分支的证明提交入口。
- 已证明状态来自与登记的安装、仓库及固定目标 ID、摘要与基线 SHA匹配的正向记录。详情提供已验证的提交及可用的运行链接。真实题目及固定提交的验收依赖建仓和初始化。[题库 #7](https://github.com/the-omega-institute/lean4human/issues/7) · [学科 #14](https://github.com/the-omega-institute/lean4human/issues/14) · [文献 #15](https://github.com/the-omega-institute/lean4human/issues/15)
