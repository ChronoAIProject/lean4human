import { appendFileSync, readFileSync } from 'node:fs';
import { setTimeout as delay } from 'node:timers/promises';
import { pathToFileURL } from 'node:url';
import { isDeepStrictEqual } from 'node:util';
import { deploymentTarget, imageSpecs } from './release.mjs';

const proxy = 'https://api.nyxid.ai/api/v1/proxy/s/chrono-cd/';
// Give the cluster one propagation window before the single status read. A slow rollout
// remains pending and can be verified by rerunning this same release artifact.
const rolloutDelay = 60_000;

function expectedImages(target, manifest) {
  const digests = {};
  for (const kind of ['web', 'api']) {
    const image = manifest?.services?.[target.prefix + '-' + kind]?.image;
    digests[kind] = image?.split('@')[1];
  }
  const release = imageSpecs(target, digests);
  if (!isDeepStrictEqual(manifest, release.create)) throw new Error('构建规格与本仓库、应用或组织不匹配');
  return release.update.services;
}

function checkIdentity(view, options) {
  if (view?.name !== options.app || view.project !== options.project ||
      view.owner_type !== (options.org ? 'org' : 'person') || !view.owner ||
      (options.org && view.owner !== options.org) ||
      !Number.isSafeInteger(view.generation) || view.generation < 1) {
    throw new Error('chrono-cd 返回的应用身份或 generation 不符合目标');
  }
}

export function updateSpec(current, images) {
  const spec = structuredClone(current.spec);
  for (const [name, { image }] of Object.entries(images)) {
    const live = spec?.services?.[name];
    if (live?.image?.split(/[:@]/)[0] !== image.split(/[:@]/)[0]) {
      throw new Error(name + ' 的镜像不属于本仓库，无法确定部署目标');
    }
    live.image = image;
  }
  // image_digest is the registry observation on a GET, not part of the writable spec.
  for (const service of Object.values(spec.services)) delete service.image_digest;
  return spec;
}

function verifyStatus(status, images) {
  if (status?.phase !== 'ready' || status.route?.serving !== true) {
    throw new Error('部署尚未验证，集群状态 ' + (status?.phase ?? 'unknown') +
      '，route.serving=' + String(status?.route?.serving));
  }
  for (const [name, { image }] of Object.entries(images)) {
    const service = status.services?.[name];
    const digest = image.split('@')[1];
    const readyPods = service?.pods?.filter(pod => pod.ready === true) ?? [];
    if (service?.phase !== 'ready' || !Number.isSafeInteger(service.replicas) || service.replicas < 1 ||
        !(service.ready >= service.replicas && service.updated >= service.replicas) ||
        readyPods.length < service.replicas ||
        !readyPods.every(pod => {
          const running = pod.app_container?.image_id;
          return running === digest || running?.endsWith('@' + digest) || running?.endsWith('://' + digest);
        })) {
      throw new Error(name + ' 缺少本次镜像的就绪副本');
    }
  }
}

export async function deploy(options, manifest, {
  request = fetch, pause = delay, report = () => {},
} = {}) {
  const target = deploymentTarget(options);
  const images = expectedImages(target, manifest);
  if (!options.key) throw new Error('缺少 CHRONO_CD_API_KEY');

  async function call(path, { method = 'GET', body, generation, allowMissing = false } = {}) {
    const headers = { 'X-API-Key': options.key, 'Accept': 'application/json' };
    if (body) {
      headers['Content-Type'] = 'application/json';
      headers['If-Match'] = String(generation);
    }
    const response = await request(proxy + path, {
      method, headers, body: body && JSON.stringify(body),
      redirect: 'error', signal: AbortSignal.timeout(60_000),
    });
    if (!response.ok) {
      const error = await response.json().catch(() => ({}));
      if (allowMissing && response.status === 404 && error?.error === 'app_not_found') return null;
      const code = /^[a-z_]{1,64}$/.test(error?.error) ? ' ' + error.error : '';
      throw new Error('chrono-cd ' + method + ' ' + path + ' HTTP ' + response.status + code);
    }
    return response.json();
  }

  const current = await call(target.paths.app, { allowMissing: true });
  let spec = manifest;
  if (current) {
    checkIdentity(current, options);
    spec = updateSpec(current, images);
  }
  const same = current && Object.entries(images).every(([name, { image }]) =>
    current.spec.services[name].image === image);
  let applied = current;
  if (!same) {
    const generation = current?.generation ?? 0;
    applied = await call(target.paths.app, { method: 'PUT', body: spec, generation });
    checkIdentity(applied, options);
    if (applied.generation !== generation + 1) throw new Error('PUT 响应的 generation 不符合本次更新');
    report('chrono-cd 已接收 generation ' + applied.generation + '。60 秒后验收部署。');
    await pause(rolloutDelay);
  }
  report('读取集群状态 ' + target.paths.status + '，generation ' + applied.generation);
  const status = await call(target.paths.status);
  verifyStatus(status, images);
  const actual = await call(target.paths.app);
  checkIdentity(actual, options);
  if (actual.generation !== applied.generation || actual.owner !== applied.owner) {
    throw new Error('部署验收期间目标应用已更改');
  }
  for (const [name, { image }] of Object.entries(images)) {
    const live = actual.spec?.services?.[name];
    if (live?.image !== image || live.image_digest !== image.split('@')[1]) {
      throw new Error(name + ' 的线上镜像引用或摘要与本次构建不符');
    }
  }
  const url = new URL(actual.url);
  if (url.protocol !== 'https:') throw new Error('chrono-cd 返回的应用地址无效');
  return { project: actual.project, app: actual.name, generation: actual.generation,
    revision: actual.revision, url: url.origin, status: status.phase };
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    const env = process.env;
    const result = await deploy({
      repository: env.GITHUB_REPOSITORY, project: env.CD_PROJECT, app: env.CD_APP,
      org: env.CD_ORG, key: env.CHRONO_CD_API_KEY,
    }, JSON.parse(readFileSync(process.argv[2], 'utf8')), { report: console.log });
    console.log(JSON.stringify(result));
    if (env.GITHUB_OUTPUT) appendFileSync(env.GITHUB_OUTPUT, 'url=' + result.url + '\n');
    if (env.GITHUB_STEP_SUMMARY) appendFileSync(env.GITHUB_STEP_SUMMARY,
      '\n## 部署完成\n\n[' + result.app + '](' + result.url + ') · generation ' +
        result.generation + ' · revision ' + result.revision + '\n');
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
