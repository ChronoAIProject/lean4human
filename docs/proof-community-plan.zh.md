# Lean4Human 形式化证明社区首版方案

管理员发布一道有明确数学含义的 Lean 命题，系统分配永久题号，并在 `lean4human` 组织下准备一个可直接提交证明的公开仓库。任何人都能在题库里找到它，用自己的 GitHub 账号提交 PR。该命题首次取得证明 CI 的有效 `proved` 回执时，网站即显示「已证明」，并按 PR 作者的 GitHub 身份关联贡献。

首版以一题走完全程作为发布验收。具体工作和验收进展在[开发路线图](https://github.com/the-omega-institute/lean4human/issues/4)中跟踪。下面用示例题号 `L4H-000001` 说明设计。题名、仓库和 PR 均为示例。

## 参与者会看到什么

| 入口 | 谁来用 | 页面上的内容和动作 |
| --- | --- | --- |
| 首页题库 | 匿名访客 | 默认展示待证明题，按编号或标题查找，切换查看已证明题。每行显示题号、标题、状态和仓库链接。 |
| 题目详情 | 潜在贡献者 | 打开一个可分享的固定地址，看到数学原文、来源、假设、完整 Lean 陈述和目标版本。点击「参与证明」进入该题仓库的贡献说明，按说明 fork、编辑证明、提交 PR。 |
| 账户 | 参与者 | 使用现有 NyxID 登录，选择「绑定 GitHub」，授权后看到自己的 GitHub 用户名，以及哪些 PR 的哪次提交通过了证明验证。允许先做题后绑定。 |
| 管理员发布页 | 指定发布组织的现任 NyxID 管理员 | 填标题、数学陈述和来源，录入带必要 imports、定义、量词的 Lean 目标，保存草稿、预览、发布。发布后看到题号、建仓进度和具体失败步骤。 |
| 证明记录 | 所有读者 | 已证明题链接到通过验证的确切提交、对应 PR 和 CI 运行，标明 GitHub 提交者、命题版本和验证时间。 |

首版一题一仓，一个正式版本固定一个命题。不同学科使用同一编号序列。研究者可为一道题登记多个学科，也可引用论文的具体定理、公式、章节或页码。题号始终由系统分配。题号在首次发布请求时分配，示例仓库为 `lean4human/problem-000001`。六位是最小展示宽度，数据库使用递增整数，允许跳号，已分配的号永久保留。标题修订不会改变仓库名或题目链接。数学含义或依赖发生实质改变时，首版以新题号发布并互相注明关系，使旧 PR 的证明对象始终可查。

## 当前已有的能力和依赖

| 负责方 | 已核对的情况 | 首版需要交付 |
| --- | --- | --- |
| 本仓 `the-omega-institute/lean4human` | 已有 React/TypeScript 网页、Rust/Axum API、MongoDB、NyxID 浏览器会话、当前组织角色查询及账户页。当前产品 SPEC 登记的是通用应用模板。 | 复用网页、权限和存储，实施时在现有 SPEC 和文件登记中加入题库、发布、绑定和贡献验收。发布组织的 NyxID ID 由部署指定。 [应用登记](../.chrono-harness/FILEMAP.zh.md) · [产品 SPEC](../spec/catalog.zh.md) |
| 证明模板维护者 | 核对的 `main` 提交为 `e3a3dfe8be91431be4cf1116c318644a10bcaae4`。工作区、固定命题和正向证明门控分别在 #2、#3、#4 跟进。 | 提供可复用的逐题初始化入口、受保护的目标基线、证明编辑入口、可信的 `proved` 回执及查询方式。正式文件路径、检查名和回执格式以模板交付为准。 [已核对版本](https://github.com/the-omega-institute/lean4human-prover-template/tree/e3a3dfe8be91431be4cf1116c318644a10bcaae4) · [#2](https://github.com/the-omega-institute/lean4human-prover-template/issues/2) · [#3](https://github.com/the-omega-institute/lean4human-prover-template/issues/3) · [#4](https://github.com/the-omega-institute/lean4human-prover-template/issues/4) |
| GitHub App 与组织 | 2026-12-02 核对的公开元数据显示模板 `is_template=false`，`lean4human` App 的 `events=[]`。App ID 为 `6015688`，目标安装 ID 由维护者提供，为 `188026911`。 | 模板维护者启用 Template repository。App 管理者配置用户授权回调、webhook 地址和订阅。首次联调以安装令牌核对目标组织、有效授权、新仓覆盖范围和真实事件投递。 [模板元数据](https://api.github.com/repos/the-omega-institute/lean4human-prover-template) · [App 元数据](https://api.github.com/apps/lean4human) · [安装设置](https://github.com/organizations/lean4human/settings/installations/188026911) |

## 管理员点击发布后

1. **冻结本次发布输入。** 服务端从会话取得管理员身份，实时核对配置的 NyxID 组织和 `admin` 角色。以草稿 ID 和版本作为发布幂等键，原子分配并绑定题号，保存发布人、原文、Lean 输入和模板版本。相同草稿的双击或两个并发请求均返回同一条发布记录。
2. **生成组织仓库。** API 用 App 私钥签发 JWT，换取指定安装的短期 token，再调用 `POST /repos/the-omega-institute/lean4human-prover-template/generate`。目标 `owner=lean4human`，仓名由题号生成，公开，仅复制默认分支。记录 GitHub 返回的数字 repository ID、仓库地址和初始提交。该接口按模板当前默认分支生成，无法传入提交 SHA。比对新仓初始文件树与选定模板版本，确认使用的模板内容。 [模板生成 API](https://docs.github.com/en/rest/repos/repos#create-a-repository-using-a-template)
3. **把这个仓变成这道题。** 使用模板约定的初始化入口写入题号和发布输入，模板在固定 Lean 环境中检查目标为合法的封闭 `Prop`，生成待证基线。站点记录目标 ID、摘要、基线 SHA、目标文件和证明入口。题目页从该固定版本展示正式陈述。初始化完成和数学证明通过有各自的结果。
4. **开放参与。** 读回新仓默认分支、已登记目标和证明入口后，将题目以「待证明」展示在题库。若模板 CI 仍在接入，详情页提示「可提交 PR，证明 CI 接入中」。接通模板的证明完成事件后，网站即可自动更新题目状态。
5. **从已完成的步骤恢复。** 发布阶段和 GitHub 返回的对象 ID 随步骤落库。安装权限不足、Lean 类型错误时，后台列出失败步骤及可修正项。生成请求超时先按确定仓名和发布记录核对远端归属、来源与结果。证据清楚就接着初始化，结果未知则保留原请求待核对。遇到已有同名仓且无法证明归属时暂停该题，避免覆盖。初始化中断仍使用原题号和原仓。

## GitHub 绑定与贡献归属

用户在已登录的账户页发起 GitHub App 的用户授权。API 将短时单次 `state` 和 PKCE 绑定到当前站内会话，回调时核对会话和授权码，再用用户 token 请求 `GET /user`。保存 NyxID 签发方和主体、GitHub 数字用户 ID，以及用于展示的 login。两侧都设唯一约束，绑定冲突时保护原关系。取得 ID 后即可结束使用该用户 token。App 私钥、用户授权的 client secret 和 webhook secret 分别配置到 API 服务端的密钥存储。[GitHub App 用户授权](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-user-access-token-for-a-github-app) · [现有浏览器登录](../api/oauth.zh.md)

网站从 GitHub 的 PR 对象取得**作者数字 ID**，按这个 ID 关联当前绑定。用户先提交、之后注册时也能看到历史贡献，GitHub 改名后仍能匹配。解绑后解除站内关联，公开的 PR 和原 GitHub 署名保留。账户页按 PR 展示贡献，每条链接到实际通过的提交。

## 从 PR 到「已证明」

**对已发布的固定命题，只要有一次证明通过验证，该命题就显示「已证明」。** 假设某题登记的是黎曼猜想的形式化陈述，贡献者在仍然开放的 PR 中提交证明，模板 CI 针对登记的命题和本次提交签发 `proved` 回执。网站核实回执后立即更新题目，并链接到该提交的证明。随后作者即使关闭 PR，或又推送了一个验证失败的版本，读者仍可查到先前通过的版本。新提交有自己的验证结果。

| 需要核对 | 由谁提供 | 站点的判断 |
| --- | --- | --- |
| 哪道题 | 发布时登记的 repo ID、目标 ID、摘要、受信基线与环境 | 回执必须对应此题发布的命题及有效依赖。 |
| 哪次提交 | 模板回执及其对应的 CI 运行 | 以本次运行实际验证的证明提交 SHA 为准。即使完成通知晚到，结果仍归到该 SHA。 |
| 验证结论 | 模板登记的可信工作流和原始回执 | 核对产生回执的运行、验证环境及正向结论 `proved`。普通构建成功、跳过检查或另一命题的回执均不满足条件。 |
| 贡献来自谁 | 运行关联的 PR、题目仓中的 PR 对象和 GitHub 作者 ID | 将署名关联到该次运行对应的 PR。若作者关联暂缺，先展示已验证的证明，取得身份后补上署名。 |

App 订阅模板证明 CI 的完成事件。使用 GitHub Actions 时，订阅 `workflow_run` 并处理 `action=completed`。API 校验请求体签名、安装 ID 和仓库 ID，持久登记 delivery ID，再按 run ID 和运行尝试编号读取原始回执。PR 开放期间就能完成这条路径。漏收事件可按运行标识重放同一处理流程。[GitHub webhook 事件](https://docs.github.com/en/webhooks/webhook-events-and-payloads) · [验证 webhook 签名](https://docs.github.com/en/webhooks/using-webhooks/validating-webhook-deliveries)

按题目仓 ID、目标摘要和证明提交 SHA 唯一保存已验证的证明，记录可信运行、验证时间及必要回执字段。只要该目标存在一条有效证明记录，题目就显示「已证明」。同一提交的重复通知或重跑只计一次。若多个 PR 引用同一份证明，可分别关联 PR，题目页按提交展示一次。账户页按已关联的 GitHub 作者展示贡献。

## 本仓的最小实施面

| 数据或入口 | 首版设计 | 使用方 |
| --- | --- | --- |
| 题目与发布进度 | MongoDB 保存草稿及版本、题号、发布阶段、仓库与目标基线的映射。题号、已绑定的 repo ID 各自唯一。 | 后台发布/恢复、公共题库和详情。 |
| 账号绑定、证明记录 | 保存账号映射、固定目标下通过的提交及其 CI 回执、关联 PR 和作者。Webhook 接收记录同时承载处理状态，处理成功且超出重送窗口后可清理。未解决的失败保留至恢复。 | 题目状态、账户页、证明署名、重送与恢复。 |
| 公共 API | 建议 `GET /api/v1/problems` 支持编号、标题、状态和分页。`GET /api/v1/problems/{number}` 返回目标、仓库和已验证的证明。 | 匿名访客与前端。 |
| 发布 API | 在 `/api/v1/admin/problems` 下创建及修订草稿，针对固定草稿版本发起发布、读取进度、恢复失败步骤。所有写入复用现有会话、来源及角色检查。 | 管理员。 |
| 账号与事件 API | 在现有账户页增加 GitHub 绑定、回调、解绑和我的贡献。新增 `POST /api/github/webhook` 接收 App 事件。 | GitHub 用户授权、App、参与者。 |

三类 GitHub 操作分开授权。建仓 API 支持安装 token 加仓库 `Repository creation: write` 与 `Contents: read`，也支持 `Administration: write` 与 `Contents: read`。初始化需要目标仓内容写权限。读取 PR、工作流或检查用各自的读权限。App 公开声明的权限范围较广，部署时按操作收窄签发的 token，实际以安装授权为准。用户绑定只走用户授权流程。题目仓的证明作业无需持有组织安装私钥。[GitHub App 权限表](https://docs.github.com/en/rest/authentication/permissions-required-for-github-apps)

## 实施顺序与验收

| 交付批次 | 可并行的工作和依赖 | 看得见的验收结果 |
| --- | --- | --- |
| 1 · 题库与发布表单 | 本仓接入 SPEC、数据约束、权限、题库/详情和发布状态。与模板的工作区、目标和 CI 开发并行。 | 匿名可读已发布题。普通成员调用发布 API 被拒绝。管理员能保存并预览草稿，草稿不会出现在公共列表。 |
| 2 · 一键生成可解题仓 | 对接模板初始化输入/输出。启用模板标记，在真实目标安装上验收一次。 | 管理员点击发布得到一个题号、一个公开仓库。访客从题库进入，能定位同一条 Lean 命题和可编辑的证明入口。双击发布、创建后中断再恢复均指向同一仓。 |
| 3 · 绑定 GitHub | 可与批次 2 和模板 CI 并行。配置 App 用户授权回调及 client secret。 | 两个站内账户无法同时绑定同一 GitHub ID。用户改名后仍能匹配。未绑定的参与者仍可 fork 和发 PR。 |
| 4 · CI 自动认定已证明并署名 | 对接模板 #4 的正向证明回执，以实际 fork PR 验证运行完成事件、证明提交和作者关联。 | 外部用户提交正确证明，PR 仍开放时题目即显示「已证明」。后来提交失败版本并关闭 PR，题目仍链接到原成功提交。延迟或重送同一回执，署名只出现一次。用户事后绑定也能看到贡献。另一道待证题只收到通用构建成功或改题后自证的结果时，仍显示「待证明」。 |

首发的演示可以用「对任意自然数 `n`，有 `n + 0 = n`」验证整条路径。另选一道真正开放的研究命题作为首批内容，读者就能同时看到一份可模仿的成功提交和一道可参加的题。实现者在本仓用 TypeScript 验证页面/API 行为，用 Rust 模拟 GitHub/OAuth 的成功、失败和乱序响应。真实组织建仓、fork PR、证明回执及署名则用试点的原始 GitHub 对象验收。

站点优先部署到 NyxID 组织 `lean4human` 的 `apps/lean4human`。部署证据表明该组织无法承载应用时，使用上游模板所在的 `chronoai` 组织和 `apps` 项目，在独立的 `lean4human` 应用上验证网页、API 和数据库。持续部署跟随实际验收的组织与应用。[首次上线](https://github.com/the-omega-institute/lean4human/issues/12) · [持续部署](https://github.com/the-omega-institute/lean4human/issues/13)

第一阶段交付管理员发题、自动建仓和公开接题，需要模板提供可用的初始化入口。绑定 GitHub 可同步开发。第二阶段在真实新仓接通证明 CI 的完成事件和回执，启用题目状态自动更新及贡献署名。后续由真实参与情况决定是否加入提题、共同署名或积分。
