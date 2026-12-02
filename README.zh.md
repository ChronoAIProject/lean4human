# Lean4Human

[English](README.md) · **简体中文**

Lean4Human 是一个公开题库，收录用 Lean 形式化的数学问题。访客可以直接浏览题库。[中文题库](https://lean4human-chronoai.apps.nyxid.ai/zh/problems) · [English catalog](https://lean4human-chronoai.apps.nyxid.ai/en/problems)

题目发布后，可以按永久 `L4H-` 题号或标题搜索。打开题目详情阅读 Lean 陈述，再点击**查看仓库**或**打开证明文件**。按该仓库的说明 fork、编辑证明，并在 GitHub 提交 PR。

题库已上线。首道公开题目和经验证的证明提交仍是首版验收目标。参与门户开发可以在本仓提交 Issue 或 PR。[首版路线图 #4](https://github.com/the-omega-institute/lean4human/issues/4) · [门户 Issues](https://github.com/the-omega-institute/lean4human/issues)

## 门户开发

Lean4Human 基于 Chrono App Template。网页使用 React、TypeScript 和 Vite，API 使用 Rust、Axum、Kameo、Tokio 和 MongoDB。前后端共用一个站点域名，分别由 chrono-cd 把 `/` 和 `/api` 路由到独立服务。[上游应用模板](https://github.com/ChronoAIProject/chrono-app-template) · [模板快速开始](https://chrono-app-starter-chronoai.apps.nyxid.ai/zh/developers/quickstart) · [API、身份与助手](https://lean4human-chronoai.apps.nyxid.ai/zh/developers/identity) · [架构与数据](https://lean4human-chronoai.apps.nyxid.ai/zh/developers/architecture) · [部署与验证](https://lean4human-chronoai.apps.nyxid.ai/zh/developers/deployment)

## 运行时架构

架构指南沿浏览器请求介绍 chrono-cd、API、NyxID 和 MongoDB 的职责，解释 ReplayGuard，并对照 MongoDB 直接读写、有序 actor 命令、MongoDB 和 Elasticsearch 查询投影的适用场景。[请求路径与恢复](docs/architecture.zh.md#运行时架构) · [业务选型与自动扩容](docs/architecture.zh.md#业务选型与自动扩容)

## 本地启动

克隆本仓库或你的 fork。准备 rustup、Node.js 24 LTS、npm 和 mise 后，在仓库根目录运行以下命令。

```sh
mise trust
mise run app-dev
```

首次启动会安装两个应用的依赖。打开 <http://localhost:5173/zh/> 即可进入题库。页面从同源的 `/api/app` 读取配置，本地开发时 Vite 会把请求转给 3001 端口的 API。该命令还会安装 MongoDB 7.0.34，在本机回环地址的 27018 端口启动数据库。按 Ctrl+C 结束本地进程，数据保存在 `.local/mongodb/`。[使用已有开发数据库](infra/chrono-cd/README.zh.md#mongodb)

## 使用讨论区

打开**讨论区**可直接浏览公开话题。登录**账号**后可以发起个人话题、调整可见范围，或回复公开话题，包括其他组织发布的公开话题。组织成员可以发起内部讨论，发布为公开由组织管理员决定。受限话题已有的评论受到保护，删除这些评论前无法将话题改为公开。API 会在写入时核对权限。[在线讨论区](https://lean4human-chronoai.apps.nyxid.ai/zh/discussions) · [权限与存储](api/README.zh.md#讨论空间)

## 选布局和配色

| 布局 | 适用场景 |
| --- | --- |
| 工作台（Workspace） | 并排展示操作入口与当前配置的工作台 |
| 画廊（Gallery） | 用卡片网格浏览工具、资源或项目 |
| 专注阅读（Focus） | 在窄幅单栏中阅读并完成一项任务 |
| ChronoAI 编辑式布局（`corporate`） | 企业或团队的分栏刊头与资源索引 |

在 **界面工作室** 任意搭配布局与 **NyxID**（紫色、黑曜石底）、**Metaverse CMA**（青柠色、石墨灰底）或 **ChronoAI**（品牌蓝、黑与白），可切换桌面与手机预览。浏览器会记住草稿。点击**导出配置**，用下载的文件替换仓库根目录的 `app.config.json`，把 `name` 改为应用名并提交。首页按该文件显示给所有访客。线上默认值随下一次 API 镜像发布生效。[预览布局与配色](https://lean4human-chronoai.apps.nyxid.ai/zh/studio)

![界面工作室的响应式布局预览](docs/studio.webp)

新增页面会继承当前配色、文字颜色和字体。自己的组件也可以写 `background: var(--panel)` 和 `color: var(--fg)` 来使用这些颜色。要为整站换品牌色，在主题文件的预设层之后添加下面的规则。[主题文件](web/src/theme.css)

```css
:root {
  --accent: #087e78;
  --on-accent: white;
  --text-accent: #68d9d0;
}
```

## 部署到 chrono-cd

Lean4Human 生产环境从 `dev` 发布到 `chronoai/apps/lean4human`。以下步骤适用于单独部署的实例。[生产持续部署 #13](https://github.com/the-omega-institute/lean4human/issues/13)

1. 在该部署对应的仓库运行 **Actions → Publish Nyx app**，填项目名和应用名。个人应用留空组织字段，组织应用填写自己的 NyxID 组织 UUID。
2. 打开该次运行的 **Summary**，按其中的命令登录 NyxID、下载规格并创建应用。私有 GHCR 包还需授予镜像拉取权限。
3. 在响应的 `url` 打开站点，用 Summary 的状态命令确认 `phase` 为 `ready`。以后发布同一个目标时，使用 Summary 中更新两个镜像的命令。[完整部署步骤、私有镜像与回退](infra/chrono-cd/README.zh.md)

已启用连续部署的仓库只需合并 PR。默认分支检查通过后，Actions 会构建并推送两个镜像，使用该仓库的生产部署凭据更新应用，核对线上就绪副本与镜像摘要。模板示例站使用这条流程。[在下游仓库启用 CI/CD](infra/chrono-cd/README.zh.md#启用自动部署)

## 登录与服务注册

按调用者选择浏览器登录、助手授权或代理服务接入。[中文身份指南](docs/identity.zh.md) · [English identity guide](docs/identity.md)

- 访客可在 **账号** 使用 NyxID 登录或退出。派生应用登记自己的 OAuth 客户端及回调地址，再将客户端密钥交给 API。[门户账号](https://lean4human-chronoai.apps.nyxid.ai/zh/account) · [OAuth 接入](api/oauth.zh.md)
- 将站点的 `/api/nyxid/openapi.json` 注册为 NyxID 自定义服务，授权的 Agent 即可调用 `getAppConfig` 和 `getMyIdentity`。[注册自己的服务](api/README.zh.md)

## 使用 Nyx Assistant

打开 **Nyx Assistant**，选择「仅文字聊天」或「文字＋语音通话」，再到 NyxID 确认授予哪些服务。可以在文字聊天中试试“打开工作室，用 CMA 配色和画廊布局预览手机版”。要语音交流，请清空输入框并点击「语音通话」。助手会向浏览器请求默认麦克风。找不到麦克风时可以继续打字，接入后再次拨打。在「设置」中取消勾选「启用语音通话」可以关闭语音，浏览器会记住本站的选择。文字和临时语音通话均可调用门户工具。要访问私有讨论，请用拥有助手 Key 的个人账号登录门户。[助手身份、权限与本地存储](docs/identity.zh.md)

API 默认启用助手。设置 `NYX_ASSISTANT_ENABLED=false` 可以关闭挂件。浏览器按需从本站加载 SDK 并使用官方 SDK 转发服务。Dependabot 每天检查 SDK 版本标签、前端 npm 包、Rust crates 和 GitHub Actions。网页锁文件固定 SDK 的具体提交。[网页依赖](web/package.json) · [SDK 发行版](https://github.com/ChronoAIProject/nyx-assistant-sdk/releases)

## 开发自己的功能

| 入口 | 修改内容 |
| --- | --- |
| [app.config.json](app.config.json) | 应用名称、默认布局和配色 |
| [web/src/AppPage.tsx](web/src/AppPage.tsx) | 首页内容、资源与操作入口 |
| [web/src/Studio.tsx](web/src/Studio.tsx) 和 [styles.css](web/src/styles.css) | 外观选择器、通用布局、调色板和响应式样式 |
| [api/src/main.rs](api/src/main.rs) | HTTP 接口。公开配置和健康探针开箱可用 |
| [NyxID 接入说明](api/README.zh.md) | 通过 OpenAPI 登记自己的服务并调用受保护的 `GET /api/v1/me` |

维护本仓时，运行 `mise run harness-setup` 安装所选工程工具并绑定当前 origin 和默认分支。新仓首次安装、工具选装、PR 提醒和 Dependabot 用法见[工程工具说明](.chrono-harness/USAGE.zh.md)。协作规则见[简体中文工作指南](CLAUDE.zh.md)。应用验收与文件职责见[产品规范](spec/catalog.zh.md)和[登记表](.chrono-harness/FILEMAP.json)。

## 添加语言

在 [locales.json](locales.json) 的语言列表加入语言代码和本地名称。英文（`en`）是默认语言。例如添加法语 `fr` 时，把 `web/src/messages/en/` 下每个功能的 JSON 复制到 `web/src/messages/fr/`，保留键和占位符并翻译值。语言选择器读取同一登记，缺少的消息键使用默认语言。法语版身份页路径是 `/fr/developers/identity`。[消息目录](web/src/messages)

助手会读取页面语言。随应用打包的 SDK 自带英文和中文挂件文案。选择其他语言时，SDK 会尝试浏览器偏好中的受支持语言，然后使用自身默认语言。要让挂件也显示新增语言，需采用含相应词条的 SDK 版本。

英文文档使用原文件名，新增译文使用同一目录和语言后缀，例如 `README.fr.md`、`api/oauth.fr.md` 和 `docs/identity.fr.md`。更新各语言文档的切换链接，正文引用指向同语言指南。打开新语言的主页，验证切换语言后保留当前页面，登录回跳正常，设置指南可读。更新消息后运行[网页检查](.github/workflows/web.yml)。

[机器文件登记](.chrono-harness/FILEMAP.json)列出了宿主文件。
