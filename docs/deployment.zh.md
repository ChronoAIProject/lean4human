# 部署应用

[English](deployment.md) · **简体中文**

在用模板创建的仓库里，将默认配置提交到准备发布的分支。[快速开始](quickstart.zh.md)

## 发布网页和 API 镜像

在自己的仓库打开 **Actions → Publish Nyx app → Run workflow**，选择要发布的分支，填写 `project` 和 `app`。个人应用留空 `org_id`。组织应用填写 NyxID 组织 UUID，并使用拥有该组织管理员角色的 NyxID 账号。

打开成功运行的 **Summary**，执行第一段命令，用 NyxID CLI 登录，再用 `gh` 下载本次运行的 `app.json` 和 `images.patch.json`。也可从本次运行的 **Artifacts** 下载这两个文件。若 GHCR 包为私有包，创建应用前先让 chrono-cd 取得两个镜像的拉取权限。[CLI 安装和私有包访问](../infra/chrono-cd/README.zh.md#首次上线)

## 创建或更新应用

- **首次部署**执行 Summary 中的「首次创建」命令。它用 `PUT` 和 `If-Match:0` 提交完整的 `app.json`。规格会申请托管 MongoDB。chrono-cd 在部署第一个应用时创建项目。
- **更新已有应用**时，用相同的 `project`、`app` 和 `org_id` 运行 **Publish Nyx app**。在新一次运行的 Summary 执行「更新已部署应用的两个镜像」命令。它用 `PATCH` 提交 `images.patch.json`，替换两个服务镜像。[更新和回退](../infra/chrono-cd/README.zh.md#更新与恢复)

## 验证线上应用

打开创建或更新响应中的 `url`。执行 Summary 中的状态命令，确认 `phase: ready`、两个服务均有就绪副本，并且 `route.serving: true`。用 `images.patch.json` 核对 `pods[].app_container.image_id` 中的运行镜像摘要。访问同一域名的 `/api/app`，核对发布的 `name`、`layout` 和 `theme`。

## 合并后自动部署

首次部署完成后，设置 `CD_PROJECT`、`CD_APP`，组织应用再设置 `CD_ORG`，与已有部署目标保持一致。在 GitHub 的 `production` 环境设置 `CHRONO_CD_API_KEY`。默认分支的发布输入有改动时，Actions 会发布并验证两个镜像。通过 **Deployments → production → View deployment** 打开站点，或在该次运行的 **Summary** 查看已验证的网站 URL、generation 和 revision。[分支规则和部署凭据配置](../infra/chrono-cd/README.zh.md#启用自动部署)
