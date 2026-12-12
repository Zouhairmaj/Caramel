#!/usr/bin/env node
// Differential test: Caramel's Jellyfin-compatible API against a real Jellyfin server.
//
// Both servers must have scanned the same small library (see run.sh). The same
// client sequence (scenarios.json) is sent to both, then for every call we compare:
//   1. the HTTP status,
//   2. the kind of body (JSON or not),
//   3. Caramel's JSON against the official OpenAPI schema published by that very Jellyfin
//      server (/api-docs/openapi.json): unknown fields, wrong types, bad ids and dates,
//   4. Caramel's JSON against Jellyfin's actual answer: a field Jellyfin sends and Caramel
//      does not is an error unless it is listed in known-gaps.json,
//   5. the number and types of the items returned.
// It also checks that every operation called by open-source clients (client-calls.json)
// and a few unknown paths never get the web page or a 5xx from Caramel.
//
// Usage: node compare.mjs --jellyfin http://localhost:8096 --caramel http://localhost:8097
//        [--user compat --password compat-password] [--update-gaps] [--report out.md]

import { readFileSync, writeFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';

const here = dirname(fileURLToPath(import.meta.url));
const args = process.argv.slice(2);
const opt = (name, fallback) => {
  const i = args.indexOf(`--${name}`);
  return i >= 0 && args[i + 1] && !args[i + 1].startsWith('--') ? args[i + 1] : fallback;
};
const flag = (name) => args.includes(`--${name}`);

const servers = {
  jellyfin: opt('jellyfin', process.env.JELLYFIN_URL ?? 'http://localhost:8096').replace(/\/$/, ''),
  caramel: opt('caramel', process.env.CARAMEL_URL ?? 'http://localhost:8097').replace(/\/$/, ''),
};
const username = opt('user', 'compat');
const password = opt('password', 'compat-password');
const reportPath = opt('report', null);
const gapsPath = join(here, 'known-gaps.json');

const scenarios = JSON.parse(readFileSync(join(here, 'scenarios.json'), 'utf8'));
const clientCalls = JSON.parse(readFileSync(join(here, 'client-calls.json'), 'utf8'));
const knownGaps = JSON.parse(readFileSync(gapsPath, 'utf8'));

const AUTH = 'MediaBrowser Client="caramel-compat", Device="ci", DeviceId="caramel-compat-ci", Version="1.0.0"';

async function call(server, method, path, { token, body, headers } = {}) {
  const h = { Accept: 'application/json', Authorization: token ? `${AUTH}, Token="${token}"` : AUTH, ...headers };
  const init = { method, headers: h, redirect: 'manual' };
  if (body !== undefined) {
    h['Content-Type'] = 'application/json';
    init.body = JSON.stringify(body);
  }
  const res = await fetch(servers[server] + path, init);
  const type = (res.headers.get('content-type') ?? '').split(';')[0].trim().toLowerCase();
  const buf = Buffer.from(await res.arrayBuffer());
  let json;
  if (type.includes('json') && buf.length) {
    try {
      json = JSON.parse(buf.toString('utf8'));
    } catch {
      json = undefined;
    }
  }
  return { status: res.status, type, json, size: buf.length, text: json === undefined ? buf.toString('utf8', 0, 200) : '' };
}

// ---------------------------------------------------------------- OpenAPI helpers

let spec;
const deref = (schema) => {
  let s = schema;
  let name = null;
  for (let i = 0; i < 10 && s; i += 1) {
    if (s.$ref) {
      name = s.$ref.split('/').pop();
      s = spec.components.schemas[name];
    } else if (s.allOf?.length === 1) {
      s = { ...s, ...s.allOf[0], allOf: undefined, nullable: s.nullable };
    } else if (s.oneOf?.length === 1) {
      s = { ...s, ...s.oneOf[0], oneOf: undefined, nullable: s.nullable };
    } else break;
  }
  return { schema: s ?? {}, name };
};

function operationFor(method, path) {
  const want = path.split('?')[0].split('/').filter(Boolean);
  let best = null;
  for (const [template, ops] of Object.entries(spec.paths)) {
    const op = ops[method.toLowerCase()];
    if (!op) continue;
    const parts = template.split('/').filter(Boolean);
    if (parts.length !== want.length) continue;
    let literals = 0;
    const ok = parts.every((p, i) => {
      if (p.includes('{')) return true;
      literals += 1;
      return p.toLowerCase() === want[i].toLowerCase();
    });
    if (ok && (!best || literals > best.literals)) best = { op, template, literals };
  }
  return best;
}

function responseSchema(op, status) {
  const res = op?.responses?.[String(status)];
  const content = res?.content;
  if (!content) return null;
  const json = content['application/json'] ?? Object.entries(content).find(([k]) => k.includes('json'))?.[1];
  return json?.schema ?? null;
}

const jsType = (v) => (v === null ? 'null' : Array.isArray(v) ? 'array' : typeof v);
const UUID = /^[0-9a-f]{32}$|^[0-9a-f]{8}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{4}-[0-9a-f]{12}$/i;
const DATE = /^\d{4}-\d{2}-\d{2}T\d{2}:\d{2}:\d{2}(\.\d+)?(Z|[+-]\d{2}:\d{2})$/;

/** Validate `value` against an OpenAPI schema. Pushes "path: problem" strings. */
function validate(value, rawSchema, path, out) {
  const { schema } = deref(rawSchema);
  if (value === null) {
    if (!schema.nullable && (schema.type || schema.properties)) out.push(`${path}: null but the spec says not nullable`);
    return;
  }
  const t = jsType(value);
  const want = schema.type ?? (schema.properties ? 'object' : undefined);
  if (want) {
    const ok =
      want === t ||
      (want === 'integer' && t === 'number' && Number.isInteger(value)) ||
      (want === 'number' && t === 'number');
    if (!ok) {
      out.push(`${path}: is ${t}, the spec says ${want}`);
      return;
    }
  }
  if (schema.enum && !schema.enum.includes(value)) out.push(`${path}: "${value}" is not one of the spec's values`);
  if (t === 'string' && schema.format === 'uuid' && !UUID.test(value)) out.push(`${path}: "${value}" is not an id (uuid)`);
  if (t === 'string' && schema.format === 'date-time' && !DATE.test(value)) out.push(`${path}: "${value}" is not a date-time`);
  if (t === 'array' && schema.items) value.forEach((v, i) => validate(v, schema.items, `${path}[${i}]`, out));
  if (t === 'object') {
    for (const [k, v] of Object.entries(value)) {
      if (schema.properties?.[k]) validate(v, schema.properties[k], `${path}.${k}`, out);
      else if (schema.additionalProperties && typeof schema.additionalProperties === 'object')
        validate(v, schema.additionalProperties, `${path}.${k}`, out);
      else if (schema.properties && !schema.additionalProperties) out.push(`${path}.${k}: field unknown to the spec`);
    }
  }
}

/**
 * Compare Caramel's value with Jellyfin's. Reports fields Jellyfin sends that Caramel does
 * not (as "Schema.Field", from the spec) and JSON type differences.
 */
function diff(jf, car, rawSchema, path, out) {
  const { schema, name } = deref(rawSchema ?? {});
  const tj = jsType(jf);
  const tc = jsType(car);
  if (tj !== tc) {
    if (tj !== 'null' && tc !== 'null') out.types.push(`${path}: Jellyfin sends ${tj}, Caramel sends ${tc}`);
    return;
  }
  if (tj === 'array') {
    const itemSchema = schema.items;
    // Compare element shapes: every Jellyfin element against the Caramel element at the
    // same position when there is one, else against the first.
    // Items are paired by Type (the two servers may sort differently), else by position.
    const typed = (list, type) => list.filter((x) => x && typeof x === 'object' && x.Type === type);
    jf.forEach((v, i) => {
      let other;
      if (v && typeof v === 'object' && typeof v.Type === 'string') {
        const rank = typed(jf, v.Type).indexOf(v);
        const same = typed(car, v.Type);
        other = same[rank] ?? same[0];
      } else other = car[i] ?? car[0];
      if (other !== undefined) diff(v, other, itemSchema, `${path}[${i}]`, out);
    });
    return;
  }
  if (tj === 'object') {
    // A dictionary keyed by ids (`Trickplay` by media source id): the two servers have
    // different ids, so entries are paired by position when the key is not shared.
    const isMap = !schema.properties && typeof schema.additionalProperties === 'object';
    Object.entries(jf).forEach(([k, v], i) => {
      if (isMap && !(k in car) && Object.values(car)[i] !== undefined) {
        diff(v, Object.values(car)[i], schema.additionalProperties, `${path}.<${i}>`, out);
      }
    });
    for (const [k, v] of Object.entries(jf)) {
      if (isMap && !(k in car) && Object.keys(car).length > 0) continue;
      const kind = (name === 'BaseItemDto' || name === 'MediaStream') && typeof jf.Type === 'string' ? `${name}[${jf.Type}]` : name;
      const label = `${kind ?? path}.${k}`;
      if (!(k in car)) {
        out.missing.add(label);
        if (process.env.COMPAT_TRACE && label.includes(process.env.COMPAT_TRACE)) console.error(`trace: ${label} at ${path}`);
        continue;
      }
      const sub = schema.properties?.[k] ?? (typeof schema.additionalProperties === 'object' ? schema.additionalProperties : undefined);
      diff(v, car[k], sub, `${path}.${k}`, out);
    }
  }
}

// ---------------------------------------------------------------- context (ids per server)

async function signIn(server) {
  const res = await call(server, 'POST', '/Users/AuthenticateByName', { body: { Username: username, Pw: password } });
  if (res.status !== 200 || !res.json?.AccessToken) throw new Error(`${server}: sign-in failed (${res.status}) ${res.text}`);
  return { token: res.json.AccessToken, userId: res.json.User.Id, auth: res };
}

async function context(server) {
  const { token, userId, auth } = await signIn(server);
  const get = async (path) => {
    const res = await call(server, 'GET', path, { token });
    if (res.status !== 200) throw new Error(`${server}: GET ${path} -> ${res.status}`);
    return res.json;
  };
  const views = (await get('/UserViews')).Items;
  const view = (type) => {
    const v = views.find((x) => x.CollectionType === type);
    if (!v) throw new Error(`${server}: no "${type}" library`);
    return v.Id;
  };
  const first = async (type, extra = '') => {
    const r = await get(`/Items?Recursive=true&IncludeItemTypes=${type}&SortBy=SortName&SortOrder=Ascending${extra}`);
    if (!r.Items.length) throw new Error(`${server}: no ${type} in the library`);
    return r.Items[0].Id;
  };
  const series = await first('Series');
  // The second movie has a subtitle file next to it: its index and media source differ
  // between the servers (Jellyfin lists external files first), so they are read here.
  const movie2 = (await get('/Items?Recursive=true&IncludeItemTypes=Movie&SortBy=SortName&SortOrder=Ascending')).Items[1].Id;
  const info = await call(server, 'POST', `/Items/${movie2}/PlaybackInfo`, {
    token,
    body: { UserId: userId, DeviceProfile: { SubtitleProfiles: [{ Format: 'srt', Method: 'External' }] } },
  });
  const source2 = info.json?.MediaSources?.[0];
  const externalSub = source2?.MediaStreams?.find((s) => s.Type === 'Subtitle' && s.IsExternal);
  if (!externalSub) throw new Error(`${server}: no external subtitle on the second movie`);
  // A Quick Connect request, approved and redeemed by the scenarios.
  // Another device id: Jellyfin signs out the other sessions of the device that redeems it.
  const qc = await call(server, 'POST', '/QuickConnect/Initiate', {
    headers: { Authorization: 'MediaBrowser Client="caramel-compat", Device="tv", DeviceId="caramel-compat-tv", Version="1.0.0"' },
  });
  if (qc.status !== 200 || !qc.json?.Secret) throw new Error(`${server}: POST /QuickConnect/Initiate -> ${qc.status}`);
  const season = (await get(`/Shows/${series}/Seasons`)).Items[0].Id;
  const episodes = (await get(`/Shows/${series}/Episodes?SeasonId=${season}`)).Items;
  return {
    token,
    auth,
    ids: {
      userId,
      moviesView: view('movies'),
      showsView: view('tvshows'),
      movie: await first('Movie'),
      movie2,
      movie2Source: source2.Id,
      externalSub: externalSub.Index,
      series,
      season,
      episode: episodes[0].Id,
      episode2: episodes[1].Id,
      root: (await get('/Items/Root')).Id,
      unknownId: '11111111222233334444555555555555',
      qcSecret: qc.json.Secret,
      qcCode: qc.json.Code,
    },
  };
}

const fill = (template, ids) =>
  JSON.parse(JSON.stringify(template).replace(/\{(\w+)\}/g, (m, k) => (k in ids ? ids[k] : m)));

// ---------------------------------------------------------------- main

const problems = [];
const lines = [];
const problem = (scenario, text) => problems.push(`${scenario}: ${text}`);

spec = (await call('jellyfin', 'GET', '/api-docs/openapi.json')).json;
if (!spec?.paths) throw new Error('could not read /api-docs/openapi.json from the Jellyfin server');
const jfVersion = spec.info?.version;

const ctx = { jellyfin: await context('jellyfin'), caramel: await context('caramel') };

const carPublic = (await call('caramel', 'GET', '/System/Info/Public')).json;
if (carPublic?.Version !== jfVersion)
  problem('version', `Caramel announces Jellyfin ${carPublic?.Version}, the reference server is ${jfVersion}`);

const missing = new Set();
const notOffered = [];
const itemsSummary = (json) => {
  const items = Array.isArray(json) ? json : Array.isArray(json?.Items) ? json.Items : null;
  if (!items) return null;
  const types = items.map((i) => i?.Type ?? '?');
  return { total: Array.isArray(json) ? items.length : json.TotalRecordCount, types: types.join(',') };
};

lines.push(`| Call | Jellyfin | Caramel | Result |`, `| :-- | :-- | :-- | :-- |`);
const all = [
  { name: 'sign-in', method: 'POST', path: '/Users/AuthenticateByName', precomputed: true },
  ...scenarios,
];
for (const sc of all) {
  const res = {};
  for (const server of ['jellyfin', 'caramel']) {
    if (sc.precomputed) {
      res[server] = ctx[server].auth;
      continue;
    }
    const s = fill(sc, ctx[server].ids);
    res[server] = await call(server, s.method, s.path, {
      token: s.anonymous ? undefined : ctx[server].token,
      body: s.body,
    });
  }
  const before = problems.length;
  const { jellyfin: jf, caramel: car } = res;
  const label = `${sc.method} ${sc.path}`;
  let note = '';
  // `expectOk`: both servers must answer 2xx (e.g. subtitle files): two matching 404s would
  // otherwise pass as "same answer" without anything being delivered.
  if (sc.expectOk) {
    if (jf.status < 200 || jf.status >= 300) problem(label, `Jellyfin answers ${jf.status}, a 2xx is expected (check the test media)`);
    if (car.status < 200 || car.status >= 300) problem(label, `status ${car.status}, a 2xx is expected`);
  }
  if (sc.sameItems === false && sc.why) notOffered.push(`\`${sc.method} ${sc.path}\`: different items. ${sc.why}`);
  if (sc.caramelStatus) {
    // A documented difference: a feature Caramel does not offer.
    note = ` (not offered: ${sc.why})`;
    if (car.status !== sc.caramelStatus) problem(label, `status ${car.status}, expected ${sc.caramelStatus} (${sc.why})`);
    if (car.type.includes('html')) problem(label, 'Caramel answers with the web page (HTML)');
    notOffered.push(`\`${label}\`: Jellyfin ${jf.status}, Caramel ${car.status}. ${sc.why}`);
  } else if (jf.status >= 500 && car.status >= 400 && car.status < 500) {
    // Jellyfin itself fails here (e.g. PlaybackInfo of a series): a clean 4xx is fine.
    note = ' (Jellyfin fails with a 5xx)';
  } else if (jf.status !== car.status) problem(label, `status ${car.status}, Jellyfin answers ${jf.status}`);
  else if (jf.status >= 400) {
    // Same error status: clients do not read error bodies, only never send them HTML.
    if (car.type.includes('html')) problem(label, 'Caramel answers with the web page (HTML)');
  } else if ((jf.json !== undefined) !== (car.json !== undefined))
    problem(label, `body is ${car.json !== undefined ? 'JSON' : car.type || 'empty'}, Jellyfin sends ${jf.json !== undefined ? 'JSON' : jf.type || 'empty'}`);
  else if (jf.json === undefined && sc.sameType !== false && jf.type !== car.type && jf.status < 400)
    problem(label, `content type ${car.type || 'none'}, Jellyfin sends ${jf.type || 'none'}`);
  else if (sc.sameText && jf.text.replace(/\r/g, '').trimEnd() !== car.text.replace(/\r/g, '').trimEnd())
    problem(label, `body differs: Caramel ${JSON.stringify(car.text)}, Jellyfin ${JSON.stringify(jf.text)}`);

  if (!sc.caramelStatus && car.json !== undefined && car.status < 400) {
    // `notInSpec`: a route the reference server still answers but hides from its OpenAPI
    // description (deprecated in Jellyfin 12): compared with Jellyfin's answer only.
    const op = sc.notInSpec ? null : operationFor(sc.method, (sc.specPath ?? sc.path).replace(/\{\w+\}/g, 'x'));
    const schema = responseSchema(op?.op, car.status);
    if (!op && !sc.notInSpec) problem(label, 'this path is not in the OpenAPI spec');
    else if (schema) {
      const bad = [];
      validate(car.json, schema, '$', bad);
      [...new Set(bad.map((b) => b.replace(/\[\d+\]/g, '[]')))].forEach((b) => problem(label, `spec: ${b}`));
    }
    if (jf.json !== undefined && jf.status === car.status) {
      const out = { missing: new Set(), types: [] };
      diff(jf.json, car.json, schema, `${label} $`, out);
      [...new Set(out.types.map((b) => b.replace(/\[\d+\]/g, '[]')))].forEach((b) => problem(label, b));
      for (const m of out.missing) {
        missing.add(m);
        if (!(m in knownGaps.missingFields) && !flag('update-gaps')) problem(label, `field ${m} is sent by Jellyfin, not by Caramel`);
      }
      if (sc.sameItems !== false) {
        const a = itemsSummary(jf.json);
        const b = itemsSummary(car.json);
        if (a && b && (a.total !== b.total || (sc.sameOrder === false ? [...a.types].sort().join() !== [...b.types].sort().join() : a.types !== b.types)))
          problem(label, `returns ${b.total} item(s) [${b.types}], Jellyfin returns ${a.total} [${a.types}]`);
      }
    }
  }
  const failed = problems.length > before;
  lines.push(`| \`${label}\` | ${jf.status} | ${car.status} | ${failed ? '❌' : '✅'}${note} |`);
}

// Every operation open-source clients call, and a few unknown paths: never the web page,
// never a server error.
const dummy = (path) => path.replace(/\{[^}]+\}/g, (m) => (/index|width|version/i.test(m) ? '0' : ctx.caramel.ids.unknownId));
const inventory = { answered: [], notOffered: [] };
const sweep = [
  ...clientCalls.map((c) => ({ method: c.method, path: dummy(c.path) })),
  ...['/Unknown/Route', '/Items/Unknown/Deeper/Path', '/emby/Unknown', '/socket', '/api/v1/unknown', '/LiveTv/Unknown'].map((path) => ({ method: 'GET', path })),
];
let swept = 0;
for (const { method, path } of sweep) {
  const res = await call('caramel', method, path, { token: ctx.caramel.token, body: method === 'GET' || method === 'DELETE' ? undefined : {} });
  swept += 1;
  if (res.type.includes('html')) problem(`${method} ${path}`, 'Caramel answers with the web page (HTML)');
  if (res.status >= 500) problem(`${method} ${path}`, `Caramel answers ${res.status}`);
  // 404 + Caramel's own error body = no such route; anything else = a real handler answered.
  if (swept <= clientCalls.length)
    (res.status === 404 && res.json?.error === 'endpoint not found' ? inventory.notOffered : inventory.answered).push(`${method} ${clientCalls[swept - 1].path}`);
}

// Known gaps that no longer exist must be removed from the list, so it stays honest.
const stale = Object.keys(knownGaps.missingFields).filter((k) => !missing.has(k));
if (flag('update-gaps')) {
  const next = {};
  for (const k of [...missing].sort()) next[k] = knownGaps.missingFields[k] ?? 'TODO';
  writeFileSync(gapsPath, `${JSON.stringify({ ...knownGaps, missingFields: next }, null, 2)}\n`);
  console.log(`known-gaps.json rewritten: ${Object.keys(next).length} field(s)`);
} else {
  stale.forEach((k) => problem('known-gaps.json', `${k} is listed as missing but Caramel now sends it (or the test no longer sees it): remove it`));
}

const summary = [
  `# Caramel vs Jellyfin ${jfVersion}`,
  '',
  `- ${all.length} calls compared with the real server, ${swept} more paths checked for "never HTML, never 5xx".`,
  `- ${missing.size} field(s) Jellyfin sends that Caramel does not (listed in known-gaps.json).`,
  `- ${problems.length} problem(s).`,
  '',
  ...problems.map((p) => `- ❌ ${p}`),
  '',
  '## Documented differences',
  '',
  ...notOffered.map((p) => `- ${p}`),
  '',
  ...lines,
  '',
  `## Operations called by open-source clients that Caramel does not implement (${inventory.notOffered.length} of ${clientCalls.length})`,
  '',
  'They answer a JSON 404. Source of the list: client-calls.json.',
  '',
  ...inventory.notOffered.map((p) => `- \`${p}\``),
  '',
].join('\n');
if (reportPath) writeFileSync(reportPath, summary);
console.log(summary);
process.exit(problems.length ? 1 : 0);
