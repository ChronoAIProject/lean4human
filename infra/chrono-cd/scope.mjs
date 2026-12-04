import { readFileSync } from 'node:fs';
import { isDeepStrictEqual } from 'node:util';
import { pathToFileURL } from 'node:url';
import { deploymentTarget, imageSpecs, serviceUpdate } from './release.mjs';
import { updateSpec } from './deploy.mjs';

const exact = value => ({ type: 'exact', value });
const closed = properties => ({ type: 'object', properties, required: Object.keys(properties).sort() });
const pinFields = value => Object.fromEntries(Object.entries(value).map(([key, item]) => [key, exact(item)]));

export function scopeInputs(options, baseline, listings) {
  const target = deploymentTarget(options);
  if (listings.length !== 1 || listings[0].service_slug !== 'chrono-cd') {
    throw new Error('The deployment key must be bound exclusively to chrono-cd');
  }
  const view = Object.hasOwn(baseline, 'spec');
  let spec;
  const names = ['web', 'api'].map(kind => target.prefix + '-' + kind);
  if (view) {
    if (baseline.name !== options.app || baseline.project !== options.project || !baseline.owner ||
        !Number.isSafeInteger(baseline.generation) || baseline.generation < 1 ||
        baseline.owner_type !== (options.org ? 'org' : 'person') || (options.org && baseline.owner !== options.org)) {
      throw new Error('The live app identity does not match the configured target');
    }
    const owned = {};
    for (const [index, kind] of ['web', 'api'].entries()) {
      // updateSpec verifies the live image package and strips CD's read-only observations.
      owned[names[index]] = serviceUpdate(target, kind, target.imagePrefix + '-' + kind);
    }
    spec = updateSpec(baseline, owned);
  } else {
    const digests = {};
    for (const kind of ['web', 'api']) {
      digests[kind] = baseline.services?.[target.prefix + '-' + kind]?.image?.split('@')[1];
    }
    if (!isDeepStrictEqual(baseline, imageSpecs(target, digests).create)) {
      throw new Error('The create manifest does not match this repository’s release target');
    }
    spec = baseline;
  }
  const services = pinFields(spec.services);
  for (const name of names) {
    const fields = pinFields(spec.services[name]);
    fields.image = { type: 'string', max_length: 512 };
    services[name] = closed(fields);
  }
  const fields = pinFields(spec);
  fields.services = closed(services);
  const path = { project: exact(options.project), app: exact(options.app) };
  const query = options.org ? { org_id: { required: true, rule: exact(options.org) } } : {};
  const appPath = '/api/v1/projects/{project}/apps/{app}';
  const inputs = {};
  for (const [method, suffix] of [['GET', ''], ['PUT', ''], ['GET', '/status']]) {
    const candidates = listings[0].operations.filter(op => op.method === method && op.path === appPath + suffix);
    if (candidates.length !== 1 || !candidates[0].endpoint_id || Object.hasOwn(inputs, candidates[0].endpoint_id)) {
      throw new Error('Expected one uniquely identified chrono-cd operation for ' + method + ' ' + appPath + suffix);
    }
    inputs[candidates[0].endpoint_id] = method === 'PUT' ? { path, query, body: closed(fields) } : { path, query };
  }
  return inputs;
}

if (process.argv[1] && import.meta.url === pathToFileURL(process.argv[1]).href) {
  try {
    const [, , baseline, operations] = process.argv;
    if (!baseline || !operations) throw new Error('Usage: node scope.mjs <live-app-or-create-manifest.json> <operations.json>');
    const parse = file => JSON.parse(readFileSync(file, 'utf8'));
    const options = { repository: process.env.GITHUB_REPOSITORY, project: process.env.CD_PROJECT,
      app: process.env.CD_APP, org: process.env.CD_ORG || '' };
    console.log(JSON.stringify(scopeInputs(options, parse(baseline), parse(operations)), null, 2));
  } catch (error) {
    console.error(error.message);
    process.exitCode = 1;
  }
}
