import { createHash } from 'node:crypto';
import { appendFileSync, mkdirSync, writeFileSync } from 'node:fs';
import { join } from 'node:path';
import { pathToFileURL } from 'node:url';

const label = /^[a-z0-9](?:[a-z0-9-]{0,38}[a-z0-9])?$/;
const reservedApps = new Set(['admin', 'api', 'www', 'chrono-cd', 'nyx', 'nyx-api', 'gateway']);
const organizationId = /^[a-f\d]{8}-(?:[a-f\d]{4}-){3}[a-f\d]{12}$/i;
// chrono-cd's registry parser permits one separator between alphanumeric groups.
const registryComponent = /^[a-z0-9]+(?:[._-][a-z0-9]+)*$/;
const hash = value => createHash('sha256').update(value).digest('hex').slice(0, 16);

export function deploymentTarget({ repository, project, app, org = '' }) {
  if (!label.test(project ?? '')) throw new Error('project 必须是 1–40 位小写 DNS 标签');
  if (!label.test(app ?? '') || reservedApps.has(app)) throw new Error('app 无效或属于平台保留名');
  if (org && !organizationId.test(org)) throw new Error('org_id 必须是 NyxID 组织 UUID');
  if (!/^[a-z\d][a-z\d_-]*\/[a-z\d_.-]+$/i.test(repository ?? '')) {
    throw new Error('repository 必须是 GitHub 的 owner/repo');
  }
  const [owner, repo] = repository.toLowerCase().split('/');
  if (!registryComponent.test(owner)) throw new Error('GHCR 所有者名称无效');
  // GitHub allows names (e.g. ".github") that are not OCI repository components.
  const packageName = registryComponent.test(repo) ? repo : 'app-' + hash(repo);
  const prefix = app.length > 36 || app.startsWith('tenant-') ? 'app-' + hash(app) : app;
  const path = 'api/v1/projects/' + project + '/apps/' + app;
  const scope = org ? '?org_id=' + org : '';
  return {
    imagePrefix: 'ghcr.io/' + owner + '/' + packageName,
    prefix, org, paths: { app: path + scope, status: path + '/status' + scope },
  };
}

export function imageSpecs(target, digests) {
  const create = { addons: { mongodb: {} }, services: {} };
  if (target.org) create.target_org_id = target.org;
  const update = { services: {} };
  for (const [kind, route, health] of [['web', '/', '/healthz'], ['api', '/api', '/api/healthz']]) {
    if (!/^sha256:[a-f\d]{64}$/.test(digests[kind] ?? '')) throw new Error(kind + ' 缺少有效的镜像摘要');
    const name = target.prefix + '-' + kind;
    const image = target.imagePrefix + '-' + kind + '@' + digests[kind];
    create.services[name] = { image, port: 8080, routes: [route], health_path: health };
    if (kind === 'api') {
      create.services[name].addon_env = { mongodb: { uri: 'MONGODB_URI', database: 'MONGODB_DATABASE' } };
    }
    update.services[name] = { image };
  }
  return { create, update };
}

function main(command, env) {
  const target = deploymentTarget({
    repository: env.GITHUB_REPOSITORY, project: env.CD_PROJECT, app: env.CD_APP, org: env.CD_ORG,
  });
  if (command === 'prepare') {
    appendFileSync(env.GITHUB_OUTPUT, 'prefix=' + target.imagePrefix + '\n');
    return;
  }
  if (command !== 'manifest') throw new Error('usage: release.mjs prepare|manifest');

  const specs = imageSpecs(target, { web: env.WEB_DIGEST, api: env.API_DIGEST });
  const directory = join(env.RUNNER_TEMP, 'chrono-cd');
  mkdirSync(directory, { recursive: true });
  for (const [name, body] of [['app.json', specs.create], ['images.patch.json', specs.update]]) {
    writeFileSync(join(directory, name), JSON.stringify(body, null, 2) + '\n');
  }

  if (env.GITHUB_EVENT_NAME === 'push') {
    appendFileSync(env.GITHUB_STEP_SUMMARY, '\n已生成 ' + env.CD_PROJECT + ' / ' + env.CD_APP +
      ' 的镜像规格。部署结果见本次运行的 deploy 作业。\n');
    return;
  }

  // The run-specific output directory also keeps different apps' manifests apart.
  const local = 'chrono-cd-' + env.GITHUB_RUN_ID + '-' + env.GITHUB_RUN_ATTEMPT;
  const artifact = 'chrono-cd-' + env.GITHUB_RUN_ATTEMPT;
  const request = "nyxid proxy request chrono-cd '" + target.paths.app + "'";
  const summary = [
    '## 部署到 ' + env.CD_PROJECT + ' / ' + env.CD_APP,
    '', '在本地登录自己的 NyxID，下载本次构建的规格。', '', '```sh',
    'nyxid login',
    'gh run download ' + env.GITHUB_RUN_ID + ' --repo ' + env.GITHUB_REPOSITORY + ' --name ' + artifact + ' --dir ' + local,
    '```', '', '首次创建', '', '```sh',
    request + " --method PUT --header 'If-Match:0' --data @" + local + '/app.json --output json',
    '```', '', '更新已部署应用的两个镜像', '', '```sh',
    request + ' --method PATCH --data @' + local + '/images.patch.json --output json',
    '```', '', '查看本次部署的集群状态。应用网址位于创建或更新响应的 `url` 字段。', '', '```sh',
    "nyxid proxy request chrono-cd '" + target.paths.status + "' --output json", '```', '',
  ];
  appendFileSync(env.GITHUB_STEP_SUMMARY, summary.join('\n'));
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    main(process.argv[2], process.env);
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
