# 应用模板的维护入口

[English](FILEMAP.md) · **简体中文**

本登记覆盖模板的应用交付。各行列出由同一负责方维护且使用相同输入／消费路径的文件。前端、API、部署工具分别使用 TypeScript、Rust、JavaScript 编写测试。当前各检查的长期成本未知。模板首次绑定的工具、输入、生成脚本和验证由[已有登记](verification/README.zh.md)维护。

| 负责方 | 路径 | 输入、使用方与操作 |
| --- | --- | --- |
| 模板 | `spec/catalog.json`, `spec/catalog.zh.md`、`README.md`、`README.zh.md`、`docs/studio.webp` | 产品验收、创建仓库与启动指南、界面工作室的实际截图，供派生仓作者决定采用的布局并接入 |
| Lean4Human 门户 | [docs/proof-community-plan.zh.md](../docs/proof-community-plan.zh.md) | 门户和证明模板维护者根据社区需求、现有门户、GitHub App 配置与模板 Issue，规划公开发题、自动建仓、账号绑定和证明署名。文档维护成本未知。 |
| 开发入口 | `.config/mise/conf.d/app.toml`、`.gitignore` | mise 启动网页、API 和回环地址上的 MongoDB。设置 MONGODB_URI 可使用已有数据库。Git 忽略依赖安装、构建产物和本地 MongoDB 数据目录 |
| 默认外观 | `app.config.json` | 来自开发者或工作室导出；API 启动时读取并通过同源接口供网页使用 |
| 网页 | `web/package.json`、`web/package-lock.json`、`web/tsconfig.json`、`web/vite.config.ts`、`web/index.html` | npm 安装锁定依赖，Vite 在本地代理 /api，在发布时编译 TypeScript 并输出 dist |
| 网页 | `web/src/main.tsx`、`web/src/LanguageSwitcher.tsx`、`web/src/AppPage.tsx`、`web/src/Studio.tsx`、`web/src/config.ts` | 浏览器以 /api/app 为默认值；首页按配置布局，工作室读写本地草稿并导出新仓配置 |
| 网页 | `web/src/styles.css`, `web/src/corporate.css`, `web/src/navigation.css`、`web/src/Orbit.tsx`、`web/public/font-licenses.txt` | 布局、主题及画布读取当前选择；浏览器加载本地打包的字体，随网页提供字体许可 |
| API | `api/Cargo.toml`、`api/Cargo.lock`、`api/rust-toolchain.toml`、`api/src/main.rs`、`api/src/catalog.rs`, `api/src/discussion-openapi.json` | Cargo 按锁文件构建 Axum 服务；配置驱动同源元数据、探针、完整 HTTP 参考及按同一套 OpenAPI 安全要求生成的 NyxID 发现文档 |
| 命题发布 | `api/src/publishing.rs`、`api/src/publishing-openapi.json`、`api/src/auth.rs`、`api/src/main.rs`、`api/src/store.rs`、`api/src/catalog.rs`、`api/tests/behavior.rs`、`api/tests/publishing.rs`、`spec/catalog.json`、`spec/catalog.zh.md` | 管理员通过 NyxID 浏览器会话和 `L4H_PUBLISHER_ORG_ID` 当前角色使用 API。API 保存 `proofProblems` 草稿、冻结发布和 `proofCounters` 序列。首次发布和恢复入口按原 BSON ObjectId 恢复冻结的发布记录，保留题号与建仓进度。登记的 Rust 用例使用 MongoDB 和 NyxID、GitHub HTTP 模拟，验证授权、并发、建仓响应中断和公开题库可见性。 |
| 命题发布页面 | `web/src/PublishingPage.tsx`、`web/src/publishing.ts`、`web/src/publishing.css`、`web/src/publishing.test.ts`、`web/src/main.tsx`、`web/src/AccountPage.tsx`、`web/src/locale.ts`、`web/src/locale.test.ts`、`web/src/messages/en/publishing.json`、`web/src/messages/zh/publishing.json`、`web/package.json` | 从账户页打开双语编辑器，调用管理员 API 读取、保存、预览并发布或从原编号记录继续建仓，并显示已验证的仓库链接和失败信息。按登记的网页命令运行请求模拟、语言测试和生产构建。 |
| 公开证明题库 | `api/src/problems.rs`、`api/src/proofs.rs`、`api/src/main.rs`、`api/src/catalog.rs`、`api/tests/behavior.rs` | 匿名 API 读取 MongoDB 中已就绪的 `proofProblems` 和已验收的 `proofRecords`，与历史查询共用筛选条件，按安装、仓库和固定目标匹配正向证明，通过 OpenAPI 发布接口。已登记的 Rust 数据库验收覆盖公共接口。 |
| 公开题库页面 | `web/index.html`、`web/src/main.tsx`、`web/src/locale.ts`、`web/src/locale.test.ts`、`web/src/problems.ts`、`web/src/ProblemsPage.tsx`、`web/src/problems.css`、`web/src/messages/en/problems.json`、`web/src/messages/zh/problems.json` | 访客搜索题库，经带语言和编号的链接阅读题目原文、文献、固定版本的 GitHub 文件和已验证证明。已登记的网页检查覆盖语言链接和请求参数。 |
| 讨论存储与路由 | `api/src/store.rs`、`api/src/discussions.rs`、`api/tests/behavior.rs` | MongoDB 驱动保存话题和评论。API 使用已存的所有者、当前角色及可见范围判定读写权限。Rust 验收用例在临时数据库核对持久化、角色变化、分页和并发公开 |
| 证明事件与历史 | `api/src/proofs.rs`、`api/src/store.rs`、`api/src/main.rs`、`api/src/catalog.rs`、`api/src/proof-openapi.json`、`api/proofs.md`、`api/tests/proofs.rs`、`api/tests/fixtures/proof-workflow.json`、`api/tests/fixtures/proof-pull.json` | API 验证 GitHub App 或题目仓库 webhook 的签名，按已发布题目的安装与仓库登记保存工作流运行次数，向读者查询固定目标的已验证证明。GitHub PR 的作者 ID 支持署名。已登记的 API 工作流运行 Rust 路由、HTTP 模拟和 MongoDB 持久化检查。 |
| 事件溯源 | `api/Cargo.toml`、`api/Cargo.lock`、`api/src/replay.rs` | ReplayGuard 通过 chrono-kameo-es 执行命令。上游维护 EventStore、StateStore、异步写回队列及投影实现。宿主验证身份及重启恢复。 |
| 编号仓库供应 | `api/src/main.rs`、`api/src/provisioning.rs`、`api/src/provisioning/github.rs`、`api/tests/provisioning.rs`、`api/tests/publishing.rs`、`api/README.md`、`api/README.zh.md`、`spec/catalog.json`、`spec/catalog.zh.md` | API 读取 `proofProblems` 中已授权发布的编号命题、GitHub App 配置、`PUBLIC_BASE_URL` 和仓库 webhook 签名密钥，为管理员发布与目标初始化保存建仓、初始树和 webhook 证据。GitHub 向证明接收接口投递已签名的 `workflow_run` 事件。`.github/workflows/api.yml` 的 API 检查使用 Rust HTTP 模拟和临时 MongoDB 数据库验证重启、并发、GitHub 失败、webhook 权限范围和恢复。 |
| NyxID | `api/src/identity.rs`、`api/src/replay.rs`、`api/README.md`、`api/README.zh.md` | 校验代理签名断言并由 Kameo actor 和共享事件日志判重，支持 MongoDB 快照恢复及可选的空闲日志清理。应用开发者用接入指南配置服务和调用 /api/v1/me |
| 镜像 | `.dockerignore`、`api/Dockerfile`、`web/Dockerfile`、`web/nginx.conf` | 从仓库根构建独立 web 和 API 镜像，由 CI 及发布工作流消费，运行时供平台探测并路由 |
| 部署 | `infra/chrono-cd/release.mjs`、`.github/workflows/publish.yml`、`infra/chrono-cd/README.md`、`infra/chrono-cd/README.zh.md` | 开发者在派生仓指定目标，Actions 使用构建摘要生成创建规格和更新补丁。创建规格申请托管 MongoDB，并为 API 绑定数据库环境。工件保留 7 天，开发者可从运行 Summary 取得实际部署命令 |
| 网页检查 | `web/src/config.test.ts`、`.github/workflows/web.yml` | 变更网页输入时，用 npm test --prefix web 验证配置、导出和草稿；CI 构建并启动实际镜像、读取探针和首页 |
| API 检查 | `api/tests/behavior.rs`、`.github/workflows/api.yml` | 变更 API 或根配置时，Rust 测试使用临时生成的签名密钥及模拟 JWKS 验证身份和路由。CI 启动 MongoDB 和启用 AOF 的 Redis、运行数据库验收用例，并通过构建出的 API 镜像读取公开话题 |
| 部署检查 | `infra/chrono-cd/release.test.mjs`、`.github/workflows/deploy-check.yml` | 修改规格、发布流程或权限时，运行部署检查中登记的三个 Node 测试文件，验证目标、镜像、验收和权限边界 |
| CD | `infra/chrono-cd/deploy.mjs`、`infra/chrono-cd/deploy.test.mjs` | production 作业消费本仓发布工件，通过受限 Key 对目标应用更新并验收实际运行的镜像；JavaScript 请求 mock 验证错误和重试行为 |
| 凭据 | `infra/chrono-cd/scope.mjs`、`infra/chrono-cd/scope.test.mjs`、`infra/chrono-cd/credentials.md`、`infra/chrono-cd/credentials.zh.md` | 派生仓维护者通过线上规格与 NyxID 操作清单生成 Key 范围，Node 测试核对精确目标；生产 Key 只放 GitHub 环境 Secret |
| 讨论身份 | `api/src/auth.rs`、`api/tests/behavior.rs` | API 接受已验证的浏览器会话或代理签名主体读取、发帖、回复和编辑，核对 OAuth 主体并向 NyxID 查询当前组织角色。Rust 请求模拟覆盖角色和上游服务故障 |
| 浏览器登录 | `api/src/auth.rs`、`api/tests/behavior.rs`、`api/oauth.md`、`api/oauth.zh.md` | 开发者配置客户端，API 完成 OIDC 登录，将限时的组织查询授权加密存入 MongoDB，退出时删除授权。Rust 测试验证提供方响应、Cookie 和授权生命周期 |
| GitHub 账户绑定 | `api/src/github.rs`、`api/src/auth.rs`、`api/src/main.rs`、`api/src/catalog.rs`、`api/tests/github.rs`、`api/tests/behavior.rs`、`api/oauth.md`、`api/oauth.zh.md`、`web/src/AccountPage.tsx`、`web/src/GitHubAccount.tsx`、`web/src/account.ts`、`web/src/account.test.ts`、`web/src/messages/en/account.json`、`web/src/messages/zh/account.json` | 登录后的账户页通过同源 API 查看、发起及解除 GitHub 绑定。API 使用已验证的 NyxID 浏览器会话、GitHub App OAuth 配置、MongoDB 单次 state 和 GitHub 授权用户 ID。证明署名查询使用存储的映射。已登记的 API 和网页检查覆盖请求流程、模拟提供方响应和 MongoDB 唯一性。长期成本未知。 |
| 讨论区页面 | `web/src/DiscussionsPage.tsx`、`web/src/discussions.ts`、`web/src/discussions.test.ts`、`web/src/discussions.css`、`web/src/messages/en/discussions.json`、`web/src/messages/zh/discussions.json` | 浏览器读取当前身份、话题、回复及可用操作。用户在所选语言的页面切换空间、发布或回复。TypeScript 测试核对 API 请求、过期的可见范围及错误处理 |
| 账号页面 | `web/src/AccountPage.tsx`、`web/src/account.ts`、`web/src/account.test.ts`、`web/src/useBrowserAccount.ts` | 门户和助手工具共用浏览器会话、登录及退出操作。TypeScript 测试核对会话响应及异常行为 |
| 账户证明贡献 | `api/src/contributions.rs`、`api/src/proofs.rs`、`api/src/main.rs`、`api/src/catalog.rs`、`api/src/problems.rs`、`api/tests/github.rs`、`web/src/AccountContributions.tsx`、`web/src/GitHubAccount.tsx`、`web/src/account.ts`、`web/src/account.test.ts`、`web/src/useBrowserAccount.ts`、`web/src/styles.css`、`web/src/messages/en/account.json`、`web/src/messages/zh/account.json` | 登录后的贡献者按照当前 GitHub 绑定和已发布目标分页查看 MongoDB 中已验证的证明。账户页使用已登记的浏览器会话接口和公开题目路由。已登记的 Rust 和 TypeScript 测试覆盖认证、OAuth 模拟、延迟署名、去重、分页和解绑。长期成本未知。 |
| 可选助手 | `web/src/Assistant.tsx` | 启用后浏览器加载固定 SDK，用于文字与临时语音，选择会话作用域并为当前页面宿主登记工具 |
| 门户工具 | `web/src/portalTools.ts`、`web/src/portalTools.test.ts` | SDK 使用门户状态和页面已有操作导航、切换语言、管理账户、预览或导出工作室草稿。TypeScript 测试核对工具行为和账户边界 |
| 讨论工具 | `web/src/discussionTools.ts`、`web/src/discussionTools.test.ts` | 文字和临时语音可通过讨论 API 查询和写入。TypeScript 测试核对公开读取、浏览器主体匹配和删除确认 |
| 语言与路由 | `locales.json`、`web/src/locale.ts`、`web/src/messages.ts`、`web/src/locale.test.ts` | 浏览器读取登记和路径，选择消息，并在切换语言时保留页面及参数 |
| 门户翻译 | `web/src/messages/en/app.json`、`web/src/messages/zh/app.json`、`web/src/messages/en/studio.json`、`web/src/messages/zh/studio.json`, `web/src/messages/en/account.json`, `web/src/messages/zh/account.json`, `web/src/messages/en/shell.json`, `web/src/messages/zh/shell.json` | 各功能从所选语言的目录读取消息 |
| 开发者中心 | `docs/quickstart.md`, `docs/quickstart.zh.md`, `docs/identity.md`, `docs/identity.zh.md`, `docs/architecture.md`, `docs/architecture.zh.md`, `docs/deployment.md`, `docs/deployment.zh.md`, `web/src/DeveloperCenter.tsx`, `web/src/developers.css`, `web/src/guideMarkdown.ts`, `web/src/messages/en/developers.json`, `web/src/messages/zh/developers.json` | 开发者从主导航和概览打开四个双语专题。Vite 编译仓库 Markdown，网页与助手共用正文；快速开始、身份、架构及部署入口分别连接现有工作室、账号、讨论、配置与 OpenAPI。 |
| 维护文档 | `.chrono-harness/FILEMAP.md`、`.chrono-harness/FILEMAP.zh.md`、`.chrono-harness/USAGE.md`、`.chrono-harness/USAGE.zh.md`、`.chrono-harness/verification/README.md`、`.chrono-harness/verification/README.zh.md` | 维护者按语言查找文件、负责方及登记命令 |
| 规则及来源 | `AGENTS.md`、`CLAUDE.md`、`CLAUDE.en.md`、`.chrono-harness/licenses/methodology-attribution.md`、`.chrono-harness/licenses/methodology-attribution.zh.md`、`.chrono-harness/licenses/trureturing-Apache-2.0.txt` | AGENTS.md 指向生成指南，英文版采用与已选中文条目逐 ID 匹配的上游译文。许可和来源说明随分发提供 |
| 协作 | `.github/PULL_REQUEST_TEMPLATE.md`、`.github/ISSUE_TEMPLATE/bug.yml`、`.github/ISSUE_TEMPLATE/documentation.yml`、`.github/ISSUE_TEMPLATE/enhancement.yml`、`.github/ISSUE_TEMPLATE/question.yml` | Issue 及 PR 作者在 GitHub 原生表单使用双语提示 |
| 依赖更新 | `.chrono-harness/template-answers.yml`、`.github/dependabot.yml`、`.github/workflows/dependabot-auto-merge.yml` | Dependabot 每天检查 Actions、npm（含 SDK 标签）和 Cargo，为默认分支提交更新 PR，通过必需检查后自动合并。 |
