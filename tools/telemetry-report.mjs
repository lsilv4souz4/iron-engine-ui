// Aggregated telemetry report of Iron Gallery. No dependencies.
//   node tools/telemetry-report.mjs [--out file.md] [--commit <prefix>]
//        [--since <ISO | yyyymmdd-hhmmss>] [folder ...]
// Reads every `iron-telemetry/1` *.json from target/telemetry and
// target/telemetry-web (or from the given folders) and writes
// target/telemetry/REPORT.md: runs, performance per page, timer accuracy
// (`timers` section, when present), GPU and wgpu (`gpu` section), the most
// important findings (frequency x severity), usability signals and a suggested
// improvement plan. Prints a short summary to the terminal.
//
// Filters, to compare only runs of the same code:
//   --commit <prefix>  only runs whose session.git_commit starts with the prefix;
//   --since <date>     only runs started from the date on (UTC), in ISO
//                      (2026-10-21T14:00) or in the format of the file names
//                      (20261021-140000).
import { mkdir, readdir, readFile, writeFile } from 'node:fs/promises';
import { basename, dirname, join, relative, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';

const repo = resolve(fileURLToPath(new URL('.', import.meta.url)), '..');
const args = process.argv.slice(2);
let out = join(repo, 'target', 'telemetry', 'REPORT.md');
let commitFilter = null;
let sinceMs = null;
const dirs = [];

/** `yyyymmdd-hhmmss` (UTC, as in the file names) or an ISO date (UTC without a zone). */
function parseSince(text) {
  const compact = /^(\d{4})(\d{2})(\d{2})(?:[-T_]?(\d{2})(\d{2})(\d{2})?)?$/.exec(text);
  if (compact) {
    const [, y, mo, d, h = '00', mi = '00', s = '00'] = compact;
    return Date.UTC(+y, +mo - 1, +d, +h, +mi, +s);
  }
  const iso = /[zZ]|[+-]\d{2}:?\d{2}$/.test(text) ? text : `${text}Z`;
  const ms = Date.parse(iso);
  if (Number.isNaN(ms)) {
    console.error(`--since: invalid date '${text}' (use 2026-10-21T14:00 or 20261021-140000)`);
    process.exit(2);
  }
  return ms;
}

for (let i = 0; i < args.length; i += 1) {
  if (args[i] === '--out') out = resolve(args[++i] ?? out);
  else if (args[i] === '--commit') commitFilter = String(args[++i] ?? '').toLowerCase();
  else if (args[i] === '--since') sinceMs = parseSince(String(args[++i] ?? ''));
  else dirs.push(resolve(args[i]));
}
if (dirs.length === 0) {
  dirs.push(join(repo, 'target', 'telemetry'), join(repo, 'target', 'telemetry-web'));
}

const WEIGHT = { critical: 9, warn: 3, info: 1 };
const LABEL = { critical: 'critical', warn: 'warning', info: 'info' };
const AREA = { performance: 'performance', usability: 'usability', stability: 'stability' };

const runs = [];
let excluded = 0;
for (const dir of dirs) {
  const names = await readdir(dir).catch(() => []);
  for (const name of names.filter((n) => n.endsWith('.json')).sort()) {
    const file = join(dir, name);
    try {
      const doc = JSON.parse(await readFile(file, 'utf8'));
      if (doc?.schema !== 'iron-telemetry/1') continue;
      const commit = String(doc.session?.git_commit ?? '').toLowerCase();
      if (commitFilter && !commit.startsWith(commitFilter)) {
        excluded += 1;
        continue;
      }
      if (sinceMs !== null && (doc.session?.started_unix_ms ?? 0) < sinceMs) {
        excluded += 1;
        continue;
      }
      runs.push({ file, doc });
    } catch {
      // Not a telemetry document (or a partial write): ignored.
    }
  }
}
runs.sort((a, b) => (a.doc.session?.started_unix_ms ?? 0) - (b.doc.session?.started_unix_ms ?? 0));

const fmt = (v, digits = 1) => (v === null || v === undefined || Number.isNaN(v) ? '—' : Number(v).toFixed(digits));
const date = (ms) => (ms ? new Date(ms).toISOString().replace('T', ' ').slice(0, 19) : '—');
const cell = (text) => String(text ?? '—').replace(/\|/g, '\\|').replace(/\n/g, ' ');

const lines = [];
const push = (...rows) => lines.push(...rows);
push('# Iron Gallery telemetry report', '');
push(`Generated on ${new Date().toISOString().slice(0, 19).replace('T', ' ')} UTC by \`tools/telemetry-report.mjs\`.`, '');
if (commitFilter || sinceMs !== null) {
  const parts = [];
  if (commitFilter) parts.push(`with a commit starting with \`${commitFilter}\``);
  if (sinceMs !== null) parts.push(`started from ${new Date(sinceMs).toISOString().slice(0, 19).replace('T', ' ')} UTC`);
  push(`Filter: only runs ${parts.join(' and ')}; ${excluded} runs were left out.`, '');
}

if (runs.length === 0) {
  push('No runs found in:', '', ...dirs.map((d) => `- \`${relative(repo, d) || d}\``), '');
  push('Run the gallery (`cargo run -p iron-gallery`) or the web version with `node tools/serve-web.mjs` to generate data.');
} else {
  const native = runs.filter((r) => r.doc.session?.runtime === 'native').length;
  push(
    `**${runs.length} runs** (${native} native, ${runs.length - native} web), from ${date(runs[0].doc.session?.started_unix_ms)} to ${date(runs.at(-1).doc.session?.started_unix_ms)} UTC.`,
    '',
  );

  // --- Runs --------------------------------------------------------------
  push('## Runs', '');
  push('| File | Commit | Rules | Environment | Platform | Start (UTC) | Duration (s) | GPU | 1st frame (ms) | Frames | Slow | p95 event→frame (ms) | Events | Findings (crit./warn./info) |');
  push('|---|---|---:|---|---|---|---:|---|---:|---:|---:|---:|---:|---|');
  for (const { file, doc } of runs) {
    const s = doc.session ?? {};
    const f = doc.planning?.findings ?? [];
    const count = (sev) => f.filter((x) => x.severity === sev).length;
    push(
      `| ${cell(basename(file))} | ${cell(s.git_commit ? String(s.git_commit).slice(0, 10) : '—')} | ${doc.planning?.rules_version ?? '—'} | ${cell(s.runtime)} | ${cell(s.platform)} | ${date(s.started_unix_ms)} | ${fmt((s.duration_ms ?? 0) / 1000)} | ${cell(s.gpu ? `${s.gpu.adapter} (${s.gpu.backend})` : '—')} | ${fmt(doc.lifecycle_ms?.first_frame, 0)} | ${doc.totals?.frames ?? 0} | ${doc.totals?.slow_frames ?? 0} | ${fmt(doc.latency_ms?.p95)} | ${doc.totals?.events_recorded ?? 0} | ${count('critical')}/${count('warn')}/${count('info')} |`,
    );
  }
  const versions = new Set(runs.map(({ doc }) => doc.planning?.rules_version));
  const commits = new Set(runs.map(({ doc }) => doc.session?.git_commit ?? null));
  if (versions.size > 1 || commits.size > 1) {
    push('', `> Warning: these runs come from ${commits.size} commits and ${versions.size} rule versions. Numbers measured in different ways cannot be compared; use \`--commit\` or \`--since\` to separate them.`);
  }
  push('');

  // --- Performance per page ----------------------------------------------
  const pages = new Map();
  for (const { doc } of runs) {
    for (const p of doc.pages ?? []) {
      const a = pages.get(p.id) ?? {
        id: p.id, runs: 0, visits: 0, dwell: 0, frames: 0, slow: 0, rest: 0, hover: 0,
        cpuP95: null, latP95: null, solves: 0, layoutFrames: 0, clicks: 0, dead: 0, rage: 0, disabled: 0,
      };
      a.runs += 1;
      a.visits += p.visits ?? 0;
      a.dwell += p.dwell_ms ?? 0;
      a.frames += p.frames ?? 0;
      a.slow += p.slow_frames ?? 0;
      // Rules v3: only the rest frames that changed nothing are waste.
      a.rest += p.rest_frames_idle ?? p.rest_frames ?? 0;
      a.hover += p.hover_frames_without_paint ?? 0;
      if (p.cpu_ms?.p95 != null) a.cpuP95 = Math.max(a.cpuP95 ?? 0, p.cpu_ms.p95);
      if (p.latency_ms?.p95 != null) a.latP95 = Math.max(a.latP95 ?? 0, p.latency_ms.p95);
      a.solves += p.layout?.solves ?? 0;
      a.layoutFrames += p.layout?.frames_with_layout ?? 0;
      a.clicks += p.input?.clicks ?? 0;
      a.dead += p.input?.dead_clicks ?? 0;
      a.rage += p.input?.rage_clicks ?? 0;
      a.disabled += p.input?.disabled_clicks ?? 0;
      pages.set(p.id, a);
    }
  }
  push('## Performance per page', '');
  push('Values summed over all runs; p95 is the worst p95 of a run.', '');
  push('| Page | Runs | Visits | Time (s) | Frames | Slow (%) | p95 CPU (ms) | p95 event→frame (ms) | At rest (idle) | Hover without paint | Layout solves/frame | Clicks | Dead | Rage | Disabled |');
  push('|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|');
  for (const a of [...pages.values()].sort((x, y) => y.frames - x.frames)) {
    push(
      `| ${cell(a.id)} | ${a.runs} | ${a.visits} | ${fmt(a.dwell / 1000)} | ${a.frames} | ${a.frames ? fmt((100 * a.slow) / a.frames) : '—'} | ${fmt(a.cpuP95)} | ${fmt(a.latP95)} | ${a.rest} | ${a.hover} | ${a.layoutFrames ? fmt(a.solves / a.layoutFrames, 2) : '—'} | ${a.clicks} | ${a.dead} | ${a.rage} | ${a.disabled} |`,
    );
  }
  push('');

  // --- Timer accuracy --------------------------------------------------------
  // `timers` section (additive in iron-telemetry/1); older runs do not have it
  // and are left out.
  const timerRows = [];
  for (const { file, doc } of runs) {
    const t = doc.timers;
    if (!t || !Array.isArray(t.by_timer)) continue;
    for (const b of t.by_timer) {
      timerRows.push({ file, t, b });
    }
  }
  push('## Timer accuracy', '');
  if (timerRows.length === 0) {
    push('No run with timer fires (`timers` section empty or absent).', '');
  } else {
    push('Lateness = job start − deadline, on the conductor clock. p50/p95/p99 are estimated from the fixed histogram; mean and maximum are exact. "Hidden" is the time with the tab hidden (web), when the browser throttles timers.', '');
    push('| File | Environment | Browser | Waker | Kind | Period (ms) | Fires | Coalesced | p50 (ms) | p95 (ms) | p99 (ms) | Max (ms) | Mean (ms) | Early | Hidden (s) |');
    push('|---|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---:|');
    for (const { file, t, b } of timerRows) {
      const l = b.lateness_ms ?? {};
      push(
        `| ${cell(basename(file))} | ${cell(t.environment)} | ${cell(t.browser ?? '—')} | ${cell(t.wake_source ?? '—')} | ${cell(b.kind)} | ${b.period_ms ?? 'other'} | ${b.fires ?? 0} | ${b.coalesced ?? 0} | ${fmt(l.p50, 2)} | ${fmt(l.p95, 2)} | ${fmt(l.p99, 2)} | ${fmt(l.max, 2)} | ${fmt(l.mean, 2)} | ${b.early ?? 0} | ${t.page_hidden_ms == null ? '—' : fmt(t.page_hidden_ms / 1000)} |`,
      );
    }
    push('');
  }

  // --- Background executors --------------------------------------------------
  // `executors` section (additive in iron-telemetry/1).
  const execRows = [];
  for (const { file, doc } of runs) {
    for (const kind of ['compute', 'io']) {
      const e = doc.executors?.[kind];
      if (e && (e.submitted ?? 0) > 0) execRows.push({ file, kind, e });
    }
  }
  if (execRows.length > 0) {
    push('## Background executors', '');
    push('| File | Executor | Threads | Submitted | Completed | Panicked | Cancelled | Rejected | Max queue | Wait p50 (ms) | Wait p95 (ms) |');
    push('|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|');
    for (const { file, kind, e } of execRows) {
      const q = e.queue_wait_ms ?? {};
      push(
        `| ${cell(basename(file))} | ${kind} | ${e.threads ?? 0}/${e.max_threads ?? 0} | ${e.submitted ?? 0} | ${e.completed ?? 0} | ${e.panicked ?? 0} | ${e.cancelled ?? 0} | ${e.rejected ?? 0} | ${e.max_queue_depth ?? 0} | ${fmt(q.p50, 2)} | ${fmt(q.p95, 2)} |`,
      );
    }
    push('');
  }

  // --- GPU and wgpu ----------------------------------------------------------
  // `gpu` section (additive in iron-telemetry/1, rules v4); older runs do not
  // have it and are left out.
  const MiB = 1024 * 1024;
  const gpuRuns = runs.filter(({ doc }) => doc.gpu && typeof doc.gpu === 'object');
  push('## GPU and wgpu', '');
  if (gpuRuns.length === 0) {
    push('No run with the `gpu` section.', '');
  } else {
    push('GPU time = interval between timestamps around the frame passes, read without waiting (one or more frames later). Coverage = frames with GPU time / frames drawn. Upload = CPU→GPU bytes per frame (instances, uniforms, atlas, material uniforms). Memory = live logical peak; budget = peak process usage / system budget (DXGI on Windows).', '');
    push('| File | Environment | Commit | GPU time | Coverage | GPU p50 / p95 (ms) | Flat / ordered p95 (ms) | Upload mean / p95 (KiB) | Passes/frame | Instances/frame | Atlas (resets/dropped glyphs) | Blur (hits/misses) | Peak memory (MiB) | OS budget | Pipelines (n · total · max ms) | Reconfig. | Device |');
    push('|---|---|---|---|---:|---:|---:|---:|---:|---:|---:|---:|---:|---|---|---:|---|');
    for (const { file, doc } of gpuRuns) {
      const g = doc.gpu;
      const t = g.timing ?? {};
      const w = g.work ?? {};
      const tot = w.totals ?? {};
      const mean = w.per_frame_mean ?? {};
      const mem = g.memory ?? {};
      const os = mem.os ?? {};
      const pipes = g.pipelines ?? {};
      const rec = g.surface?.reconfigures ?? {};
      const dev = g.device?.events ?? {};
      const timing = t.supported === true ? `yes (${t.source ?? '?'})` : t.supported === false ? `no: ${t.reason ?? '—'}` : '—';
      const coverage = `${t.frames_with_gpu_time ?? 0}/${t.frames_rendered ?? 0}${t.coverage != null ? ` (${fmt(100 * t.coverage, 0)}%)` : ''}`;
      const budget = os.peak_usage_bytes != null
        ? `${fmt(os.peak_usage_bytes / MiB, 0)} of ${fmt((os.budget_at_peak_bytes ?? os.budget_bytes ?? 0) / MiB, 0)} MiB (${fmt(100 * (os.peak_usage_share ?? 0), 0)}%; ${mem.budget_state ?? '—'})`
        : `unavailable${os.note ? `: ${os.note}` : os.status ? ` (${os.status})` : ''}`;
      const devices = ['lost', 'out_of_memory', 'validation', 'internal']
        .filter((k) => (dev[k] ?? 0) > 0)
        .map((k) => `${k} ${dev[k]}`)
        .join(', ') || 'none';
      const instances = (mean.primitive_instances ?? 0) + (mean.glyph_instances ?? 0);
      push(
        `| ${cell(basename(file))} | ${cell(doc.session?.runtime)} | ${cell(doc.session?.git_commit ? String(doc.session.git_commit).slice(0, 10) : '—')} | ${cell(timing)} | ${cell(coverage)} | ${fmt(t.gpu_ms?.p50, 3)} / ${fmt(t.gpu_ms?.p95, 3)} | ${fmt(t.gpu_ms_flat?.p95, 3)} / ${fmt(t.gpu_ms_ordered?.p95, 3)} | ${fmt((w.upload_bytes?.mean ?? NaN) / 1024)} / ${fmt((w.upload_bytes?.p95 ?? NaN) / 1024)} | ${fmt(mean.draw_passes, 2)} | ${fmt(instances, 0)} | ${tot.atlas_resets ?? 0}/${tot.atlas_dropped_glyphs ?? 0} | ${tot.blur_pool_hits ?? 0}/${tot.blur_pool_misses ?? 0} | ${fmt((mem.peak_live_bytes ?? 0) / MiB)} | ${cell(budget)} | ${pipes.count ?? 0} · ${fmt(pipes.total_ms, 0)} · ${fmt(pipes.max_ms, 0)}${pipes.max_name ? ` (${cell(pipes.max_name)})` : ''} | ${rec.total ?? 0} | ${cell(devices)} |`,
      );
    }
    push('');
    // Pipelines by name, across runs: the slowest creation of each.
    const pipelines = new Map();
    for (const { doc } of gpuRuns) {
      for (const p of doc.gpu?.pipelines?.items ?? []) {
        const key = `${p.name}|${p.context}`;
        const a = pipelines.get(key) ?? { name: p.name, context: p.context, count: 0, worst: 0, sum: 0 };
        a.count += 1;
        a.sum += p.total_ms ?? 0;
        a.worst = Math.max(a.worst, p.total_ms ?? 0);
        pipelines.set(key, a);
      }
    }
    if (pipelines.size > 0) {
      push('Pipeline creation (all runs above):', '');
      push('| Pipeline | Context | Creations | Mean (ms) | Worst (ms) |');
      push('|---|---|---:|---:|---:|');
      for (const a of [...pipelines.values()].sort((x, y) => y.worst - x.worst)) {
        push(`| ${cell(a.name)} | ${cell(a.context)} | ${a.count} | ${fmt(a.sum / a.count, 2)} | ${fmt(a.worst, 2)} |`);
      }
      push('');
    }
    const surfaces = gpuRuns.filter(({ doc }) => doc.gpu?.surface?.format);
    if (surfaces.length > 0) {
      push('Surface:', '');
      push('| File | Format | Present mode | Alpha | Desired max latency | Frames in flight | Reconfigurations by reason | Max per second |');
      push('|---|---|---|---|---:|---:|---|---:|');
      for (const { file, doc } of surfaces) {
        const s = doc.gpu.surface;
        const reasons = Object.entries(s.reconfigures?.by_reason ?? {}).map(([k, v]) => `${k} ${v}`).join(', ') || 'none';
        push(`| ${cell(basename(file))} | ${cell(s.format)} | ${cell(s.present_mode)} | ${cell(s.alpha_mode)} | ${s.desired_maximum_frame_latency ?? '—'} | ${s.max_frames_in_flight ?? '—'} | ${cell(reasons)} | ${s.reconfigures?.max_per_second ?? 0} |`);
      }
      push('');
    }
  }

  // --- Findings ------------------------------------------------------------
  const rules = new Map();
  for (const { doc } of runs) {
    for (const f of doc.planning?.findings ?? []) {
      const rule = String(f.id ?? '').split(':')[0];
      const r = rules.get(rule) ?? {
        rule, area: f.area, severity: f.severity, runs: new Set(), pages: new Set(), count: 0, worst: f, metric: f.metric,
      };
      r.count += 1;
      r.runs.add(doc.session?.id);
      if (f.page) r.pages.add(f.page);
      if (WEIGHT[f.severity] > WEIGHT[r.severity] || (f.severity === r.severity && f.value > r.worst.value)) {
        r.severity = WEIGHT[f.severity] > WEIGHT[r.severity] ? f.severity : r.severity;
        r.worst = f;
      }
      rules.set(rule, r);
    }
  }
  const ranked = [...rules.values()]
    .map((r) => ({ ...r, score: r.count * (WEIGHT[r.severity] ?? 1) }))
    .sort((a, b) => b.score - a.score || a.rule.localeCompare(b.rule));
  push('## Main findings', '');
  push('Score = occurrences × severity weight (critical 9, warning 3, info 1).', '');
  if (ranked.length === 0) {
    push('No findings: no planning rule fired.', '');
  } else {
    push('| # | Rule | Severity | Area | Occurrences | Runs | Pages | Score | Worst case |');
    push('|---:|---|---|---|---:|---:|---|---:|---|');
    ranked.forEach((r, i) => {
      const pagesList = [...r.pages];
      push(
        `| ${i + 1} | \`${cell(r.rule)}\` | ${LABEL[r.severity] ?? r.severity} | ${AREA[r.area] ?? r.area} | ${r.count} | ${r.runs.size} | ${cell(pagesList.slice(0, 6).join(', ') + (pagesList.length > 6 ? ', …' : '') || '—')} | ${r.score} | ${cell(`${r.worst.metric} = ${fmt(r.worst.value, 2)} (limit ${fmt(r.worst.threshold, 2)})`)} |`,
      );
    });
    push('');
  }

  // --- Usability -----------------------------------------------------------
  const sum = (key) => runs.reduce((t, { doc }) => t + (doc.usability?.[key] ?? 0), 0);
  const pointer = sum('pointer_events');
  const keyboard = sum('keyboard_events');
  const neverSets = runs.map(({ doc }) => new Set(doc.usability?.pages_never_visited ?? []));
  const never = runs.some(({ doc }) => (doc.usability?.pages_known ?? 0) > 0)
    ? [...(neverSets[0] ?? [])].filter((p) => neverSets.every((s) => s.has(p)))
    : [];
  push('## Usability signals', '');
  push(`- Pointer events: ${pointer}; keyboard events: ${keyboard} (keyboard = ${pointer + keyboard ? fmt((100 * keyboard) / (pointer + keyboard)) : '—'}%).`);
  push(`- Clicks: ${sum('clicks')}; dead (no widget handled them): ${sum('dead_clicks')}; rage (3+ fast clicks at the same point): ${sum('rage_clicks')}; on disabled controls: ${sum('disabled_clicks')}.`);
  push(`- Pointer resting 1.5 s+ over a control without clicking: ${sum('hover_without_click')}.`);
  push(`- Tab presses: ${sum('tab_presses')}; focus changes: ${sum('focus_changes')}; assistive technology actions: ${sum('assistive_actions')}.`);
  push(`- Total scroll: ${fmt(sum('scroll_distance_dp'), 0)} dp.`);
  push(`- Pages never visited in any run (${never.length}): ${never.length ? never.map((p) => `\`${p}\``).join(', ') : 'none'}.`);
  push('');

  // --- Click evidence ------------------------------------------------------
  // Each dead click and each rage burst keeps its full record in
  // `evidence.entries`, even when the raw events were cut.
  const evidence = new Map();
  let evidenceDropped = 0;
  for (const { doc } of runs) {
    evidenceDropped += doc.evidence?.dropped ?? 0;
    for (const entry of doc.evidence?.entries ?? []) {
      const key = `${entry.page ?? '—'}\u0000${entry.kind}\u0000${entry.chain ?? '(background)'}`;
      const item = evidence.get(key) ?? { page: entry.page ?? '—', kind: entry.kind, chain: entry.chain ?? '(background)', count: 0, clicks: 0, labels: new Set() };
      item.count += 1;
      item.clicks += entry.clicks?.length ?? 0;
      for (const click of entry.clicks ?? []) {
        const top = click.down_chain?.[0];
        if (top?.label) item.labels.add(top.label);
      }
      evidence.set(key, item);
    }
  }
  push('## Click evidence', '');
  if (evidence.size === 0) {
    push('No evidence of dead clicks or bursts (or older runs without the `evidence` section).', '');
  } else {
    push('Chain = widget types under the pointer on press, from the top (the one that received the event) downwards.', '');
    push('| Page | Kind | Chain under the pointer | Occurrences | Clicks | Labels on top |');
    push('|---|---|---|---:|---:|---|');
    [...evidence.values()]
      .sort((a, b) => b.count - a.count || a.page.localeCompare(b.page))
      .slice(0, 40)
      .forEach((e) => {
        const labels = [...e.labels].slice(0, 3).join(', ');
        push(`| ${cell(e.page)} | ${e.kind === 'rage_burst' ? 'burst' : 'dead'} | \`${cell(e.chain)}\` | ${e.count} | ${e.clicks} | ${cell(labels || '—')} |`);
      });
    if (evidenceDropped) push('', `${evidenceDropped} evidence entries left the capped list (200 per run).`);
    push('');
  }

  // --- Plan ----------------------------------------------------------------
  push('## Suggested improvement plan', '');
  push('In score order; each item cites the worst case observed.', '');
  ranked.slice(0, 15).forEach((r, i) => {
    const where = r.pages.size ? ` Pages: ${[...r.pages].slice(0, 8).join(', ')}${r.pages.size > 8 ? ', …' : ''}.` : '';
    push(`${i + 1}. **[${LABEL[r.severity] ?? r.severity} · ${AREA[r.area] ?? r.area}]** ${r.worst.suggestion} _(rule \`${r.rule}\`, ${r.count} occurrences in ${r.runs.size} runs.${where})_`);
  });
  if (ranked.length === 0) push('Nothing to plan from these runs; widen the test script (more pages, keyboard, resizing).');
  push('');
}

await mkdir(dirname(out), { recursive: true });
await writeFile(out, lines.join('\n'));
console.log(`Telemetry: ${runs.length} runs read; report at ${relative(repo, out) || out}`);
const top = [];
for (const line of lines) {
  if (/^\d+\. \*\*/.test(line)) top.push(line.replace(/\*\*/g, '').replace(/_\(.*\)_$/, '').slice(0, 160));
  if (top.length === 5) break;
}
for (const line of top) console.log(`  ${line}`);
