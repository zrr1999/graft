<script>
  import { onMount } from 'svelte';

  const STATUS_META = {
    merged: { label: '已合入', fill: '#f0fdf4', stroke: '#86efac', pill: '#15803d', badgeBg: '#dcfce7', badgeFg: '#166534', dash: '' },
    cr: { label: '评审中', fill: '#eff6ff', stroke: '#93c5fd', pill: '#1d4ed8', badgeBg: '#dbeafe', badgeFg: '#1d4ed8', dash: '' },
    local: { label: '本地', fill: '#fffbeb', stroke: '#f59e0b', pill: '#b45309', badgeBg: '#fef3c7', badgeFg: '#92400e', dash: '' },
    preview: { label: '预览', fill: '#f8fafc', stroke: '#94a3b8', pill: '#475569', badgeBg: '#f1f5f9', badgeFg: '#475569', dash: '4 3' },
    plan: { label: '规划中', fill: '#faf5ff', stroke: '#a78bfa', pill: '#6d28d9', badgeBg: '#f3e8ff', badgeFg: '#6d28d9', dash: '4 3' },
  };

  let { initialGraph = null } = $props();

  let graph = $state(initialGraph);
  let loadError = $state('');
  let loading = $state(false);
  let liveMode = $state(false);
  let selectedId = $state('');
  let edgeView = $state('all');
  let trackFilter = $state('all');
  let statusFilter = $state('all');
  let copyState = $state('');
  let copyTimer;

  function readEmbeddedGraph() {
    if (typeof document === 'undefined') return null;
    const el = document.getElementById('graft-graph-data');
    if (!el || !el.textContent?.trim()) return null;
    return JSON.parse(el.textContent);
  }

  function applyGraph(nextGraph) {
    graph = nextGraph;
    if (nextGraph?.nodes?.length && !nextGraph.nodes.some((n) => n.id === selectedId)) {
      const firstReady = nextGraph.next?.ready_zero_conflict?.[0];
      const firstConflict = nextGraph.next?.conflict_pairs?.[0]?.a;
      selectedId = firstConflict || firstReady || nextGraph.nodes[0].id;
    }
  }

  async function fetchLiveGraph() {
    loading = true;
    loadError = '';
    try {
      const res = await fetch('/api/graph.json', { cache: 'no-store' });
      if (!res.ok) throw new Error(`HTTP ${res.status}`);
      applyGraph(await res.json());
    } catch (err) {
      loadError = err instanceof Error ? err.message : String(err);
    } finally {
      loading = false;
    }
  }

  onMount(() => {
    if (graph) {
      applyGraph(graph);
    } else {
      try {
        const embedded = readEmbeddedGraph();
        if (embedded) {
          applyGraph(embedded);
        } else {
          liveMode = true;
          fetchLiveGraph();
        }
      } catch (err) {
        loadError = err instanceof Error ? err.message : String(err);
      }
    }
    return () => clearTimeout(copyTimer);
  });

  function setCopyFeedback(msg, ms = 2600) {
    copyState = msg;
    clearTimeout(copyTimer);
    if (msg && ms > 0) copyTimer = setTimeout(() => (copyState = ''), ms);
  }

  const nodeMap = $derived(Object.fromEntries((graph?.nodes || []).map((n) => [n.id, n])));
  const trackMap = $derived(Object.fromEntries((graph?.tracks || []).map((t) => [t.id, t])));
  const layout = $derived(graph?.layout || null);
  const stripTracks = $derived((graph?.tracks || []).filter((t) => t.kind === 'strip'));
  const stripNodesByTrack = $derived(
    Object.fromEntries(stripTracks.map((t) => [t.id, (graph?.nodes || []).filter((n) => n.track === t.id)]))
  );

  const selected = $derived(nodeMap[selectedId] || graph?.nodes?.[0] || null);
  const upSet = $derived(new Set(selected?.deps || []));
  const downSet = $derived(
    new Set((graph?.nodes || []).filter((n) => (n.deps || []).includes(selected?.id)).map((n) => n.id))
  );
  const selectedOverlaps = $derived(
    (graph?.overlaps || [])
      .filter((o) => o.a === selected?.id || o.b === selected?.id)
      .map((o) => ({
        peer: o.a === selected?.id ? o.b : o.a,
        count: o.count,
        files: o.files || [],
        conflict: Boolean(o.conflict),
        conflictFiles: o.conflict_files || [],
      }))
      .sort((x, y) => Number(y.conflict) - Number(x.conflict) || y.count - x.count)
  );
  const overlapPeers = $derived(new Set(selectedOverlaps.map((o) => o.peer)));
  const conflictPeers = $derived(new Set(selectedOverlaps.filter((o) => o.conflict).map((o) => o.peer)));

  const visibleEdges = $derived(
    (layout?.edges || []).filter((e) => {
      if (edgeView === 'all') return true;
      if (edgeView === 'dep') return e.kind === 'dep';
      if (edgeView === 'overlap') return e.kind === 'overlap';
      if (edgeView === 'conflict') return e.kind === 'overlap' && Boolean(e.conflict);
      return true;
    })
  );

  const filteredNodes = $derived(
    (graph?.nodes || []).filter((n) => {
      if (trackFilter !== 'all' && n.track !== trackFilter) return false;
      if (statusFilter !== 'all' && n.status !== statusFilter) return false;
      return true;
    })
  );

  function nodeRole(id) {
    if (!selected) return 'normal';
    if (id === selected.id) return 'sel';
    if (conflictPeers.has(id)) return 'conflict';
    if (upSet.has(id)) return 'up';
    if (downSet.has(id)) return 'down';
    if (overlapPeers.has(id)) return 'ov';
    return 'dim';
  }

  function edgeRole(e) {
    if (!selected) return 'dim';
    if (e.kind === 'dep') {
      if (e.to === selected.id) return 'up';
      if (e.from === selected.id) return 'down';
      return 'dim';
    }
    if (e.from === selected.id || e.to === selected.id) {
      return e.conflict ? 'conflict' : 'ov';
    }
    return 'dim';
  }

  function truncate(text, maxLen) {
    const s = String(text || '');
    return s.length > maxLen ? `${s.slice(0, maxLen - 1)}…` : s;
  }

  function splitTitle(title) {
    const s = String(title || '');
    if (s.length <= 24) return [s, ''];
    const cut = Math.min(24, s.length);
    return [s.slice(0, cut), truncate(s.slice(cut), 24)];
  }

  function subText(node) {
    const parts = [];
    if (node.ps) parts.push(node.ps);
    else if (node.phase) parts.push(node.phase);
    if (node.sha) parts.push(node.sha.slice(0, 8));
    if (node.diff?.files) parts.push(`${node.diff.files}f`);
    return truncate(parts.join(' · ') || node.status, 24);
  }

  function esc(s) {
    return String(s ?? '')
      .replace(/&/g, '&amp;')
      .replace(/</g, '&lt;')
      .replace(/>/g, '&gt;')
      .replace(/"/g, '&quot;');
  }

  function buildExportSvg() {
    if (!graph || !layout) return null;
    const headH = 68;
    const w = layout.width;
    const h = headH + layout.height + 4;
    const c = graph.counts;
    const parts = [
      `<?xml version="1.0" encoding="UTF-8"?>`,
      `<svg xmlns="http://www.w3.org/2000/svg" width="${w}" height="${h}" viewBox="0 0 ${w} ${h}">`,
      `<defs>`,
      `  <marker id="gx-arr" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto"><path d="M0,1 L9,5 L0,9 z" fill="#475569"/></marker>`,
      `</defs>`,
      `<rect width="${w}" height="${h}" fill="#ffffff"/>`,
      `<text x="18" y="28" font-family="system-ui, sans-serif" font-size="16" font-weight="700" fill="#0f172a">${esc(graph.title)}</text>`,
      `<text x="${w - 18}" y="27" text-anchor="end" font-family="ui-monospace, monospace" font-size="11.5" fill="#475569">${esc(graph.base_ref)} @ ${esc((graph.base_sha || '').slice(0, 9))} · ${c.total} nodes · ${c.conflict_pairs} conflicts</text>`,
      `<text x="18" y="50" font-family="system-ui, sans-serif" font-size="11.5" fill="#334155">已合入 ${c.merged} · 评审中 ${c.cr} · 本地 ${c.local} · 预览 ${c.preview} · 规划 ${c.plan} · 可零冲突合入 ${c.ready_zero_conflict}</text>`,
      `<line x1="16" y1="${headH - 6}" x2="${w - 16}" y2="${headH - 6}" stroke="#e2e8f0"/>`,
      `<g transform="translate(0,${headH})">`,
    ];

    for (const col of layout.columns) {
      parts.push(`<rect x="${col.x - 4}" y="4" width="${col.w + 8}" height="40" rx="7" fill="${col.preview ? '#ffffff' : '#f8fafc'}" stroke="${col.preview ? '#94a3b8' : '#e2e8f0'}"${col.preview ? ' stroke-dasharray="4 3"' : ''}/>`);
      parts.push(`<text x="${col.x + 6}" y="21" font-family="system-ui, sans-serif" font-size="12.5" font-weight="600" fill="#0f172a">${esc(col.title)}</text>`);
      parts.push(`<text x="${col.x + 6}" y="36" font-family="system-ui, sans-serif" font-size="10.5" fill="#526071">${esc(col.sub)}</text>`);
    }

    for (const ln of [...layout.lanes, ...layout.bands]) {
      const isBand = ln.kind === 'band';
      parts.push(`<rect x="8" y="${ln.top}" width="${w - 16}" height="${ln.height}" rx="10" fill="${isBand ? '#faf7ff' : '#f8fafc'}" stroke="${isBand ? '#d8b4fe' : '#cbd5e1'}"/>`);
      parts.push(`<rect x="16" y="${ln.top + 6}" width="118" height="19" rx="5" fill="${isBand ? '#6d28d9' : '#0f172a'}"/>`);
      parts.push(`<text x="24" y="${ln.top + 19}" font-family="system-ui, sans-serif" font-size="11" font-weight="600" fill="#ffffff">${esc(truncate(ln.label, 14))}</text>`);
      parts.push(`<text x="144" y="${ln.top + 19}" font-family="system-ui, sans-serif" font-size="10.5" fill="#475569">${esc(ln.sub)}</text>`);
    }

    if (layout.band_divider_y != null) {
      parts.push(`<line x1="16" y1="${layout.band_divider_y}" x2="${w - 16}" y2="${layout.band_divider_y}" stroke="#cbd5e1" stroke-dasharray="6 4"/>`);
    }

    for (const e of visibleEdges) {
      if (e.kind === 'dep') {
        parts.push(`<path d="${e.d}" fill="none" stroke="#475569" stroke-width="1.6" marker-end="url(#gx-arr)"/>`);
      } else {
        const stroke = e.conflict ? '#dc2626' : '#7c3aed';
        parts.push(`<path d="${e.d}" fill="none" stroke="${stroke}" stroke-width="1.5" stroke-dasharray="5 4"/>`);
        if (e.label) {
          parts.push(`<g transform="translate(${e.lx.toFixed(1)},${e.ly.toFixed(1)})"><rect x="-15" y="-8.5" width="30" height="17" rx="8.5" fill="${e.conflict ? '#fef2f2' : '#f5f3ff'}" stroke="${stroke}"/><text y="3.5" text-anchor="middle" font-family="ui-monospace, monospace" font-size="9.5" font-weight="600" fill="${stroke}">${esc(e.label)}</text></g>`);
        }
      }
    }

    for (const pos of Object.values(layout.nodes)) {
      const node = nodeMap[pos.id];
      if (!node) continue;
      const meta = STATUS_META[node.status] || STATUS_META.local;
      const [line1, line2] = splitTitle(node.title);
      const pillW = Math.min(pos.w - 92, Math.max(58, node.id.length * 6.5 + 14));
      parts.push(`<g transform="translate(${pos.x},${pos.y})">`);
      parts.push(`  <rect width="${pos.w}" height="${pos.h}" rx="8" fill="${meta.fill}" stroke="${meta.stroke}" stroke-width="1.4"${meta.dash ? ` stroke-dasharray="${meta.dash}"` : ''}/>`);
      parts.push(`  <rect x="8" y="7" width="${pillW}" height="17" rx="4" fill="${meta.pill}"/>`);
      parts.push(`  <text x="${8 + pillW / 2}" y="19" text-anchor="middle" font-family="ui-monospace, monospace" font-size="10" font-weight="600" fill="#ffffff">${esc(truncate(node.id, 18))}</text>`);
      parts.push(`  <text x="${pillW + 14}" y="19" font-family="ui-monospace, monospace" font-size="9.5" fill="#475569">${esc(subText(node))}</text>`);
      parts.push(`  <text x="10" y="39" font-family="system-ui, sans-serif" font-size="11.5" font-weight="600" fill="#0f172a">${esc(line1)}</text>`);
      if (line2) parts.push(`  <text x="10" y="54" font-family="system-ui, sans-serif" font-size="10.5" fill="#334155">${esc(line2)}</text>`);
      parts.push(`</g>`);
    }

    parts.push(`</g></svg>`);
    return { svg: parts.join('\n'), width: w, height: h };
  }

  function downloadBlob(blob, filename) {
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = filename;
    document.body.appendChild(a);
    a.click();
    a.remove();
    setTimeout(() => URL.revokeObjectURL(url), 5000);
  }

  async function copyGraphImage() {
    const exported = buildExportSvg();
    if (!exported) return;
    if (typeof window === 'undefined' || /jsdom/i.test(window.navigator?.userAgent || '')) {
      setCopyFeedback('当前环境不支持导出');
      return;
    }
    const { svg, width, height } = exported;
    try {
      const pngBlob = await new Promise((resolve, reject) => {
        const blob = new Blob([svg], { type: 'image/svg+xml;charset=utf-8' });
        const url = URL.createObjectURL(blob);
        const img = new Image();
        img.onload = () => {
          const canvas = document.createElement('canvas');
          canvas.width = Math.round(width * 2);
          canvas.height = Math.round(height * 2);
          const ctx = canvas.getContext('2d');
          if (!ctx) {
            URL.revokeObjectURL(url);
            return reject(new Error('no canvas 2d'));
          }
          ctx.fillStyle = '#ffffff';
          ctx.fillRect(0, 0, canvas.width, canvas.height);
          ctx.drawImage(img, 0, 0, canvas.width, canvas.height);
          canvas.toBlob((out) => {
            URL.revokeObjectURL(url);
            out ? resolve(out) : reject(new Error('png encode failed'));
          }, 'image/png');
        };
        img.onerror = () => {
          URL.revokeObjectURL(url);
          reject(new Error('svg load failed'));
        };
        img.src = url;
      });
      if (window.ClipboardItem && navigator.clipboard?.write) {
        try {
          await navigator.clipboard.write([new ClipboardItem({ 'image/png': pngBlob })]);
          setCopyFeedback('已复制 2× PNG');
          return;
        } catch {
          // Fallback to file download below.
        }
      }
      downloadBlob(pngBlob, 'graft-cr-graph.png');
      setCopyFeedback('已下载 2× PNG');
    } catch {
      downloadBlob(new Blob([svg], { type: 'image/svg+xml;charset=utf-8' }), 'graft-cr-graph.svg');
      setCopyFeedback('已下载 SVG');
    }
  }
</script>

<main class="shell">
  {#if loadError}
    <section class="card error">加载失败：{loadError}</section>
  {:else if !graph}
    <section class="card">{loading ? '正在加载图数据…' : '未找到 graph.json 数据。'}</section>
  {:else}
    <header class="top">
      <div>
        <h1>{graph.title || 'Graft CR Graph'}</h1>
        <p class="meta">
          <code>{graph.base_ref} @ {(graph.base_sha || '').slice(0, 9)}</code>
          · 生成于 <code>{graph.generated_at}</code>
          · Provider <code>{graph.provider_status?.kind || 'none'}</code>
          {#if graph.provider_status?.stale}
            <span class="pill warn">stale</span>
          {/if}
        </p>
      </div>
      <div class="top-actions">
        {#if liveMode}
          <button type="button" class="btn" onclick={fetchLiveGraph} disabled={loading}>刷新</button>
        {/if}
        <button type="button" class="btn primary" onclick={copyGraphImage}>
          {copyState || '复制图 (2× PNG)'}
        </button>
      </div>
    </header>

    {#if graph.provider_status?.warnings?.length}
      <div class="banner warn">
        {#each graph.provider_status.warnings as w}
          <div>{w}</div>
        {/each}
      </div>
    {/if}

    <section class="kpis" aria-label="状态概览">
      <div class="kpi k-merged"><span>已合入</span><b>{graph.counts.merged}</b></div>
      <div class="kpi k-cr"><span>评审中</span><b>{graph.counts.cr}</b></div>
      <div class="kpi k-local"><span>本地</span><b>{graph.counts.local}</b></div>
      <div class="kpi k-preview"><span>预览</span><b>{graph.counts.preview}</b></div>
      <div class="kpi k-plan"><span>规划中</span><b>{graph.counts.plan}</b></div>
      <div class="kpi k-conflict"><span>真冲突对</span><b>{graph.counts.conflict_pairs}</b></div>
      <div class="kpi k-ready"><span>零冲突可合入</span><b>{graph.counts.ready_zero_conflict}</b></div>
    </section>

    {#if graph.next?.actions?.length}
      <section class="card next-bar" aria-label="下一步建议">
        <div class="sec-head">
          <h2>下一步建议</h2>
          <span class="muted">由 <code>graft next</code> 根据依赖与 <code>git merge-tree</code> 自动计算</span>
        </div>
        <div class="next-list">
          {#each graph.next.actions.slice(0, 8) as act}
            <button type="button" class="next-chip k-{act.kind}" onclick={() => (selectedId = act.target)}>
              <span class="nc-act">{act.action}</span>
              <code>{act.target}</code>
              <span class="nc-reason">{act.reason}</span>
            </button>
          {/each}
        </div>
      </section>
    {/if}

    <section class="card">
      <div class="toolbar">
        <div class="seg" role="group" aria-label="连线视图">
          {#each [['all', '全部关系'], ['dep', '仅硬前置'], ['overlap', '仅文件重叠'], ['conflict', '仅真冲突']] as [key, label]}
            <button type="button" class:active={edgeView === key} onclick={() => (edgeView = key)}>{label}</button>
          {/each}
        </div>
        <div class="legend">
          <span><i class="dot" style="background:#f0fdf4;border-color:#15803d"></i>已合入</span>
          <span><i class="dot" style="background:#eff6ff;border-color:#1d4ed8"></i>评审中</span>
          <span><i class="dot" style="background:#fffbeb;border-color:#b45309"></i>本地</span>
          <span><i class="dot dashed" style="background:#faf5ff;border-color:#6d28d9"></i>规划</span>
          <span><i class="line" style="border-color:#475569"></i>硬前置</span>
          <span><i class="line dashed" style="border-color:#7c3aed"></i>重叠</span>
          <span><i class="line dashed" style="border-color:#dc2626"></i>真冲突</span>
        </div>
      </div>

      {#if layout}
        <div class="dagwrap">
          <svg class="dag" viewBox="0 0 {layout.width} {layout.height}" role="img" aria-label="CR 依赖与冲突图">
            <defs>
              <marker id="arr-dim" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6" markerHeight="6" orient="auto"><path d="M0,1 L9,5 L0,9 z" fill="#94a3b8" /></marker>
              <marker id="arr-up" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto"><path d="M0,1 L9,5 L0,9 z" fill="#d97706" /></marker>
              <marker id="arr-down" viewBox="0 0 10 10" refX="8" refY="5" markerWidth="6.5" markerHeight="6.5" orient="auto"><path d="M0,1 L9,5 L0,9 z" fill="#0f766e" /></marker>
            </defs>

            {#each layout.columns as col}
              <rect x={col.x - 4} y="4" width={col.w + 8} height="40" rx="7" class="colbg" class:preview={col.preview} />
              <text x={col.x + 6} y="21" class="colt">{col.title}</text>
              <text x={col.x + 6} y="36" class="cols">{col.sub}</text>
            {/each}

            {#each layout.lanes as ln}
              <rect x="8" y={ln.top} width={layout.width - 16} height={ln.height} rx="10" class="lanebg" />
              <rect x="16" y={ln.top + 6} width="124" height="19" rx="5" fill="#0f172a" />
              <text x="24" y={ln.top + 19} class="lanepill">{truncate(ln.label, 14)}</text>
              <text x="150" y={ln.top + 19} class="lanesub">{ln.sub}</text>
            {/each}

            {#each layout.col_guides as gx}
              <line x1={gx} y1="54" x2={gx} y2={layout.pipe_bottom} class="colguide" />
            {/each}

            {#if layout.band_divider_y != null}
              <line x1="16" y1={layout.band_divider_y} x2={layout.width - 16} y2={layout.band_divider_y} class="divider" />
            {/if}

            {#each layout.bands as ln}
              <rect x="8" y={ln.top} width={layout.width - 16} height={ln.height} rx="10" class="bandbg" />
              <rect x="16" y={ln.top + 6} width="124" height="19" rx="5" fill="#6d28d9" />
              <text x="24" y={ln.top + 19} class="lanepill">{truncate(ln.label, 14)}</text>
              <text x="150" y={ln.top + 19} class="lanesub">{ln.sub}</text>
            {/each}

            {#each visibleEdges.filter((e) => edgeRole(e) === 'dim') as e}
              <path d={e.d} class="edge {e.kind} dim" class:conflict={e.conflict} marker-end={e.kind === 'dep' ? 'url(#arr-dim)' : undefined} />
              {#if e.label}
                <g class="elbl dim" class:conflict={e.conflict} transform="translate({e.lx},{e.ly})">
                  <rect x="-14" y="-8" width="28" height="16" rx="8" />
                  <text y="3.5" text-anchor="middle">{e.label}</text>
                </g>
              {/if}
            {/each}

            {#each visibleEdges.filter((e) => edgeRole(e) !== 'dim') as e}
              {@const role = edgeRole(e)}
              <path d={e.d} class="edge {e.kind} {role}" class:conflict={e.conflict} marker-end={e.kind === 'dep' ? (role === 'up' ? 'url(#arr-up)' : 'url(#arr-down)') : undefined} />
              {#if e.label}
                <g class="elbl {role}" class:conflict={e.conflict} transform="translate({e.lx},{e.ly})">
                  <rect x="-15" y="-9" width="30" height="18" rx="9" />
                  <text y="3.5" text-anchor="middle">{e.label}</text>
                </g>
              {/if}
            {/each}

            {#each Object.values(layout.nodes) as pos}
              {@const node = nodeMap[pos.id]}
              {#if node}
                {@const meta = STATUS_META[node.status] || STATUS_META.local}
                {@const role = nodeRole(pos.id)}
                {@const [l1, l2] = splitTitle(node.title)}
                {@const pillW = Math.min(pos.w - 92, Math.max(58, node.id.length * 6.4 + 14))}
                <g
                  class="node role-{role}"
                  transform="translate({pos.x},{pos.y})"
                  role="button"
                  tabindex="0"
                  aria-label="{node.id} {node.title}"
                  aria-pressed={selected?.id === pos.id}
                  onclick={() => (selectedId = pos.id)}
                  onkeydown={(ev) => (ev.key === 'Enter' || ev.key === ' ') && (ev.preventDefault(), (selectedId = pos.id))}
                >
                  <rect width={pos.w} height={pos.h} rx="8" fill={meta.fill} stroke={meta.stroke} stroke-dasharray={meta.dash || null} class="nbox" />
                  <rect x="8" y="7" width={pillW} height="17" rx="4" fill={meta.pill} />
                  <text x={8 + pillW / 2} y="19" text-anchor="middle" class="nid">{truncate(node.id, 18)}</text>
                  <text x={pillW + 14} y="19" class="nref">{subText(node)}</text>
                  <text x="10" y="39" class="ntitle">{l1}</text>
                  {#if l2}<text x="10" y="54" class="nsub">{l2}</text>{/if}
                </g>
              {/if}
            {/each}
          </svg>
        </div>
      {/if}

      {#each stripTracks as st}
        {@const items = stripNodesByTrack[st.id] || []}
        {#if items.length}
          <div class="strip">
            <div class="strip-head">
              <span class="strip-pill">{st.label}</span>
              <span class="muted">{st.sub}</span>
            </div>
            <div class="strip-grid">
              {#each items as node}
                {@const meta = STATUS_META[node.status] || STATUS_META.local}
                <button
                  type="button"
                  class="strip-card"
                  class:selected={selected?.id === node.id}
                  style="background:{meta.fill};border-color:{meta.stroke}"
                  onclick={() => (selectedId = node.id)}
                >
                  <span class="sc-id" style="background:{meta.pill}">{node.id}</span>
                  <b>{node.title}</b>
                  <small>{subText(node)}</small>
                </button>
              {/each}
            </div>
          </div>
        {/if}
      {/each}

      {#if selected}
        {@const meta = STATUS_META[selected.status] || STATUS_META.local}
        <div class="detail">
          <div class="d-top">
            <span class="d-id" style="background:{meta.pill}">{selected.id}</span>
            <b>{selected.title}</b>
            <span class="pill" style="background:{meta.badgeBg};color:{meta.badgeFg}">{meta.label}</span>
            {#if selected.mergeable_to_base === false}
              <span class="pill conflict">基线冲突 · 需 rebase</span>
            {:else if selected.mergeable_to_base === true && !selected.merged_into_base}
              <span class="pill ok">基线可合</span>
            {/if}
            {#if selected.ci}
              <span class="pill">CI: {selected.ci}</span>
            {/if}
            {#if selected.url}
              <a class="ext" href={selected.url} target="_blank" rel="noopener">打开评审 ↗</a>
            {/if}
          </div>
          {#if selected.summary}
            <p class="d-sum">{selected.summary}</p>
          {/if}
          <div class="d-grid">
            <div>
              <span class="dl">分支 / SHA</span>
              <span><code>{selected.branch || '-'}</code> · <code>{selected.sha ? selected.sha.slice(0, 10) : '-'}</code>（+{selected.diff.insertions}/-{selected.diff.deletions}, {selected.diff.files}f）</span>
            </div>
            <div>
              <span class="dl">工作树</span>
              <span><code>{selected.worktree || '-'}</code>{#if selected.dirty_files > 0} <span class="pill warn">dirty {selected.dirty_files}</span>{/if}</span>
            </div>
            <div>
              <span class="dl">前置依赖</span>
              <span>
                {#if selected.deps?.length}
                  {#each selected.deps as dep}
                    <button type="button" class="tag up" onclick={() => (selectedId = dep)}>{dep}</button>
                  {/each}
                {:else}无{/if}
              </span>
            </div>
            <div>
              <span class="dl">下游依赖</span>
              <span>
                {#if downSet.size}
                  {#each [...downSet] as d}
                    <button type="button" class="tag down" onclick={() => (selectedId = d)}>{d}</button>
                  {/each}
                {:else}无{/if}
              </span>
            </div>
            <div class="span-2">
              <span class="dl">文件重叠</span>
              <span class="ov-wrap">
                {#if selectedOverlaps.length}
                  {#each selectedOverlaps as o}
                    <button type="button" class="tag {o.conflict ? 'conflict' : 'ov'}" onclick={() => (selectedId = o.peer)}>
                      {o.peer} · {o.count}f · {o.conflict ? `冲突(${o.conflictFiles.length})` : '0 冲突'}
                    </button>
                  {/each}
                {:else}0 重叠{/if}
              </span>
            </div>
            {#if selected.order_note}
              <div class="span-2">
                <span class="dl">合入说明</span>
                <span>{selected.order_note}</span>
              </div>
            {/if}
          </div>
        </div>
      {/if}
    </section>

    <section class="card">
      <div class="toolbar">
        <div class="seg" role="group" aria-label="泳道筛选">
          <button type="button" class:active={trackFilter === 'all'} onclick={() => (trackFilter = 'all')}>全部泳道</button>
          {#each graph.tracks as tr}
            <button type="button" class:active={trackFilter === tr.id} onclick={() => (trackFilter = tr.id)}>{tr.short || tr.label}</button>
          {/each}
        </div>
        <div class="seg" role="group" aria-label="状态筛选">
          {#each [['all', `全部 ${graph.counts.total}`], ['cr', `评审中 ${graph.counts.cr}`], ['local', `本地 ${graph.counts.local}`], ['merged', `已合入 ${graph.counts.merged}`], ['plan', `规划 ${graph.counts.plan}`]] as [key, lbl]}
            <button type="button" class:active={statusFilter === key} onclick={() => (statusFilter = key)}>{lbl}</button>
          {/each}
        </div>
      </div>

      <div class="tw">
        <table>
          <thead>
            <tr>
              <th>节点</th>
              <th>泳道 / 阶段</th>
              <th>状态</th>
              <th>分支 / 规模</th>
              <th>前置依赖</th>
              <th>重叠与冲突</th>
            </tr>
          </thead>
          <tbody>
            {#each filteredNodes as n}
              {@const meta = STATUS_META[n.status] || STATUS_META.local}
              {@const ovs = (graph.overlaps || []).filter((o) => o.a === n.id || o.b === n.id)}
              <tr class:active={selected?.id === n.id} onclick={() => (selectedId = n.id)}>
                <td><code>{n.id}</code></td>
                <td>{trackMap[n.track]?.short || n.track}{#if n.stage} · <span class="muted">{n.stage}</span>{/if}</td>
                <td><span class="pill" style="background:{meta.badgeBg};color:{meta.badgeFg}">{meta.label}</span></td>
                <td><code>{n.branch || '-'}</code> <span class="muted">+{n.diff.insertions}/-{n.diff.deletions} ({n.diff.files}f)</span></td>
                <td>{n.deps?.length ? n.deps.join(', ') : '—'}</td>
                <td>
                  {#if ovs.length}
                    {ovs.filter((o) => o.conflict).length} 冲突 / {ovs.length} 重叠
                  {:else}0{/if}
                </td>
              </tr>
            {/each}
          </tbody>
        </table>
      </div>
    </section>
  {/if}
</main>

<style>
  .shell { max-width: 1320px; margin: 0 auto; padding: 18px 20px 40px; display: flex; flex-direction: column; gap: 14px; }
  .top { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: flex-start; gap: 12px; }
  h1 { margin: 0; font-size: 20px; }
  h2 { margin: 0; font-size: 14px; }
  .meta { margin: 4px 0 0; color: var(--muted); font-size: 12.5px; }
  .top-actions { display: flex; gap: 8px; }
  .btn { border: 1px solid var(--line-strong); background: #fff; color: var(--ink); border-radius: 7px; padding: 6px 12px; font: 600 12.5px var(--font); cursor: pointer; }
  .btn.primary { background: #0f172a; border-color: #0f172a; color: #fff; }
  .card { background: var(--card); border: 1px solid var(--line); border-radius: 10px; padding: 14px; }
  .card.error { border-color: #fca5a5; background: #fef2f2; color: #991b1b; }
  .banner.warn { background: #fffbeb; border: 1px solid #fcd34d; color: #92400e; padding: 9px 12px; border-radius: 8px; font-size: 12.5px; }
  .kpis { display: grid; grid-template-columns: repeat(auto-fit, minmax(120px, 1fr)); gap: 8px; }
  .kpi { background: #fff; border: 1px solid var(--line); border-radius: 8px; padding: 10px 12px; display: flex; flex-direction: column; gap: 2px; }
  .kpi span { font-size: 11.5px; color: var(--muted); font-weight: 600; }
  .kpi b { font-size: 22px; font-variant-numeric: tabular-nums; }
  .k-merged b { color: #15803d; }
  .k-cr b { color: #1d4ed8; }
  .k-local b { color: #b45309; }
  .k-plan b { color: #6d28d9; }
  .k-conflict b { color: #dc2626; }
  .k-ready b { color: #0f766e; }
  .sec-head { display: flex; flex-wrap: wrap; align-items: baseline; gap: 8px; margin-bottom: 8px; }
  .next-list { display: flex; flex-wrap: wrap; gap: 6px; }
  .next-chip { display: inline-flex; align-items: center; gap: 6px; border: 1px solid var(--line-strong); border-radius: 999px; background: #fff; padding: 4px 10px; font: 12px var(--font); cursor: pointer; }
  .next-chip.k-recommended { border-color: #14b8a6; background: #f0fdfa; }
  .next-chip.k-optional { border-color: #c4b5fd; background: #faf5ff; }
  .nc-act { font-weight: 700; color: var(--text-2); }
  .nc-reason { color: var(--muted); }
  .toolbar { display: flex; flex-wrap: wrap; justify-content: space-between; align-items: center; gap: 8px 14px; margin-bottom: 10px; }
  .seg { display: inline-flex; flex-wrap: wrap; border: 1px solid var(--line-strong); border-radius: 7px; overflow: hidden; }
  .seg button { border: 0; border-right: 1px solid var(--line); background: #fff; padding: 5px 10px; font: 500 12px var(--font); color: var(--text-2); cursor: pointer; }
  .seg button:last-child { border-right: 0; }
  .seg button.active { background: #0f172a; color: #fff; }
  .legend { display: flex; flex-wrap: wrap; gap: 10px; font-size: 12px; color: var(--text-2); }
  .legend span { display: inline-flex; align-items: center; gap: 4px; }
  .dot { width: 10px; height: 10px; border-radius: 2px; border: 1.5px solid; display: inline-block; }
  .dot.dashed { border-style: dashed; }
  .line { width: 16px; border-top: 2px solid; display: inline-block; }
  .line.dashed { border-top-style: dashed; }
  .dagwrap { overflow-x: auto; border: 1px solid var(--line); border-radius: 8px; background: #fff; padding: 6px; }
  .dag { width: 100%; min-width: 820px; height: auto; display: block; }
  .colbg { fill: #f8fafc; stroke: #e2e8f0; }
  .colbg.preview { fill: #fff; stroke: #94a3b8; stroke-dasharray: 4 3; }
  .colt { font: 600 12.5px var(--font); fill: #0f172a; }
  .cols { font: 400 10.5px var(--font); fill: #526071; }
  .lanebg { fill: #f8fafc; stroke: #cbd5e1; }
  .bandbg { fill: #faf7ff; stroke: #d8b4fe; }
  .lanepill { font: 600 11px var(--font); fill: #fff; }
  .lanesub { font: 400 10.5px var(--font); fill: #475569; }
  .colguide { stroke: #e2e8f0; stroke-dasharray: 3 4; }
  .divider { stroke: #cbd5e1; stroke-width: 1.2; stroke-dasharray: 6 4; }
  .edge { fill: none; }
  .edge.dep { stroke-width: 1.65; }
  .edge.overlap { stroke-width: 1.45; stroke-dasharray: 5 4; }
  .edge.dim { stroke: #cbd5e1; opacity: 0.55; }
  .edge.dim.conflict { stroke: #fca5a5; opacity: 0.78; }
  .edge.up { stroke: #d97706; stroke-width: 2.3; }
  .edge.down { stroke: #0f766e; stroke-width: 2.3; }
  .edge.ov { stroke: #7c3aed; stroke-width: 2.1; }
  .edge.conflict { stroke: #dc2626; stroke-width: 2.2; }
  .elbl rect { fill: #fff; stroke: #cbd5e1; }
  .elbl text { font: 600 9.5px var(--mono); fill: #475569; }
  .elbl.conflict rect { fill: #fef2f2; stroke: #dc2626; }
  .elbl.conflict text { fill: #b91c1c; }
  .elbl.ov rect { fill: #f5f3ff; stroke: #7c3aed; }
  .elbl.ov text { fill: #5b21b6; }
  .node { cursor: pointer; outline: none; }
  .node.role-dim { opacity: 0.45; }
  .node.role-dim:hover { opacity: 0.9; }
  .node.role-sel .nbox { stroke: #0f172a; stroke-width: 2.4; }
  .node.role-up .nbox { stroke: #d97706; stroke-width: 2.1; }
  .node.role-down .nbox { stroke: #0f766e; stroke-width: 2.1; }
  .node.role-ov .nbox { stroke: #7c3aed; stroke-width: 2; }
  .node.role-conflict .nbox { stroke: #dc2626; stroke-width: 2.2; }
  .nid { font: 600 10px var(--mono); fill: #fff; }
  .nref { font: 400 9.5px var(--mono); fill: #475569; }
  .ntitle { font: 600 11.4px var(--font); fill: #0f172a; }
  .nsub { font: 400 10.5px var(--font); fill: #334155; }
  .strip { margin-top: 10px; padding: 10px 12px; border: 1px solid var(--line-strong); border-radius: 8px; background: #fafafa; }
  .strip-head { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; margin-bottom: 8px; font-size: 12px; }
  .strip-pill { background: #475569; color: #fff; padding: 2px 8px; border-radius: 5px; font-weight: 600; }
  .strip-grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(220px, 1fr)); gap: 8px; }
  .strip-card { text-align: left; border: 1.3px solid; border-radius: 8px; padding: 8px 10px; display: flex; flex-direction: column; gap: 3px; cursor: pointer; font: inherit; }
  .strip-card.selected { border-color: #0f172a !important; border-width: 2px; }
  .sc-id { align-self: flex-start; color: #fff; font: 600 10px var(--mono); padding: 1px 6px; border-radius: 4px; }
  .detail { margin-top: 12px; border: 1px solid var(--line-strong); border-radius: 8px; padding: 12px 14px; background: #fff; }
  .d-top { display: flex; flex-wrap: wrap; align-items: center; gap: 8px; }
  .d-id { color: #fff; font: 600 11.5px var(--mono); padding: 2px 8px; border-radius: 5px; }
  .ext { margin-left: auto; font-weight: 600; font-size: 12.5px; }
  .d-sum { margin: 8px 0; color: var(--text-2); }
  .d-grid { display: grid; grid-template-columns: repeat(2, minmax(0, 1fr)); gap: 8px 16px; margin-top: 8px; font-size: 12.5px; }
  .d-grid .span-2 { grid-column: 1 / -1; }
  .dl { font-weight: 600; color: var(--muted); margin-right: 6px; }
  .pill { display: inline-block; padding: 1px 8px; border-radius: 999px; font-size: 11px; font-weight: 600; background: var(--sunken); color: var(--text-2); }
  .pill.warn { background: #fef3c7; color: #92400e; }
  .pill.ok { background: #dcfce7; color: #166534; }
  .pill.conflict { background: #fee2e2; color: #b91c1c; }
  .tag { border: 1px solid var(--line-strong); border-radius: 999px; background: #fff; padding: 1px 8px; margin: 0 4px 4px 0; font: 500 11.5px var(--font); cursor: pointer; }
  .tag.up { border-color: #f59e0b; color: #92400e; background: #fffbeb; }
  .tag.down { border-color: #14b8a6; color: #115e59; background: #f0fdfa; }
  .tag.ov { border-color: #c4b5fd; color: #5b21b6; background: #f5f3ff; }
  .tag.conflict { border-color: #f87171; color: #b91c1c; background: #fef2f2; }
  .ov-wrap { display: inline-flex; flex-wrap: wrap; }
  .tw { overflow-x: auto; }
  table { width: 100%; border-collapse: collapse; font-size: 12.5px; }
  th, td { text-align: left; padding: 7px 8px; border-bottom: 1px solid var(--line); }
  th { font-size: 11.5px; color: var(--muted); background: #f8fafc; }
  tbody tr { cursor: pointer; }
  tbody tr.active { background: #eff6ff; }
  .muted { color: var(--muted); }
  @media (max-width: 760px) {
    .d-grid { grid-template-columns: 1fr; }
  }
</style>
