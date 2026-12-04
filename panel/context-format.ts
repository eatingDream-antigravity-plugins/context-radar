// Shared types, i18n, pure formatters, triage logic, and lightweight DOM helpers for Context Radar.

export type ThemePreference = "system" | "light" | "dark";
export type LangCode = "en" | "zh-CN";
export type TrayTab = "overview" | "hotspots" | "turns" | "advice";
export type FilterTab = "active" | "subs" | "archived";
export type LevelTone = "ok" | "wn" | "er";
export type SafeLevel = "ok" | "warn" | "critical";

export interface ColdBreakdown {
  turn_start_cold?: number;
  mid_loop_cold?: number;
  post_compact_cold?: number;
}

export interface MidLoopBreakdown {
  slow_turn_self_expiry?: number;
  replica_spillover?: number;
  model_switch_cold?: number;
}

export interface SessionItem {
  id: string;
  title: string;
  level?: string;
  is_active?: boolean;
  pinned?: boolean;
  archived?: boolean;
  is_subagent?: boolean;
  is_side_question?: boolean;
  agent_name?: string;
  model_short?: string;
  model_display?: string;
  workspace?: string;
  workspaces?: string[];
  live_status?: string;
  live_phase?: string;
  live_elapsed_sec?: number;
  live_error?: string;
  cross_model_compact?: boolean;
  latest_context_tokens?: number;
  context_limit?: number;
  context_pct?: number;
  remaining_context_tokens?: number;
  peak_context_tokens?: number;
  min_compact_tokens?: number;
  recommend_compact_tokens?: number;
  urgent_compact_tokens?: number;
  just_compacted?: boolean;
  pre_compact_tokens?: number;
  compact_summary_kb?: number;
  suggest_compact?: boolean;
  cache_hit_rate?: number;
  cold_cache_count?: number;
  cold_cache_breakdown?: ColdBreakdown;
  mid_loop_breakdown?: MidLoopBreakdown;
  turn_start_cold_count?: number;
  mid_loop_cold_count?: number;
  post_compact_cold_count?: number;
  latest_ttft_ms?: number;
  median_ttft_ms?: number;
  latest_stream_tps?: number;
  median_stream_tps?: number;
  e2e_tps?: number;
  checkpoint_count?: number;
  total_thinking_tokens?: number;
  total_response_tokens?: number;
  thinking_share_pct?: number;
  last_loop_steps?: number;
  last_loop_output_tokens?: number;
  last_loop_thinking_tokens?: number;
  last_loop_cost_usd?: number;
  last_loop_cost_cny?: number;
  cost_usd?: number;
  cost_cny?: number;
  turns?: number;
  pricing_known?: boolean;
  sidebar_sort_ts?: number;
  effective_last_active_ts?: number;
  last_active_ts?: number;
  running_subagent_count?: number;
  subagents?: SessionItem[];
}

export interface PendingGrant {
  grant_id?: string;
  kind?: string;
  conversation_id?: string;
  handoff_conversation_id?: string;
  workspace?: string;
  workspaces?: string[];
  compact_command?: string;
  compact_status?: string;
  handoff_prompt?: string;
  allow_auto_handoff?: boolean;
  auto_fire?: boolean;
  acp_proxy_active?: boolean;
  claimed?: boolean;
  running_subagent_count?: number;
  preserve_points?: string;
  resume_task?: string;
  scratch_note_path?: string;
  mode?: string;
  blocked?: boolean;
  reasons?: string[];
  lang?: string;
}

export interface SummaryData {
  shown_main_count?: number;
  total_main_count?: number;
  running_main_count?: number;
  shown_subagent_count?: number;
  history_subagents_hidden_count?: number;
  total_subagent_count?: number;
  archived_hidden_count?: number;
  total_archived_count?: number;
  active_carbon_count?: number;
  carbon_concurrency_warning?: boolean;
}

export interface UiSettings {
  lang?: string;
  currency_code?: string;
  fx_rate?: number;
  poll_interval_sec?: number;
  bg_poll_interval_sec?: number;
  allow_auto_handoff?: boolean;
  compact_threshold?: number;
  theme?: string;
  last_host_theme?: string;
}

export interface ContextSnapshotData {
  mode?: string;
  view?: string;
  bootTs?: number;
  lang?: string;
  digest?: string;
  unchanged?: boolean;
  server_ms?: number;
  generated_at?: string;
  daemon_workspace?: string;
  currency_code?: string;
  currency_explicit?: boolean;
  currency_symbol?: string;
  thresholds?: { max?: number };
  settings?: UiSettings;
  ui_settings?: UiSettings;
  settings_path?: string;
  settings_error?: string;
  summary?: SummaryData;
  sessions?: SessionItem[];
  orphan_subagents?: SessionItem[];
  pending_grant?: PendingGrant;
}

export interface TurnItem {
  turn?: number;
  time_iso?: string;
  context_tokens?: number;
  is_checkpoint?: boolean;
  thinking_tokens?: number;
  response_tokens?: number;
  stream_tps?: number;
  e2e_tps?: number;
  cache_hit_rate?: number;
  ttft_ms?: number;
  is_cold_cache?: boolean;
  cold_cache_kind?: string;
  cold_cache_sub_reason?: string;
  cold_cache_reason?: string;
  is_partial_cold?: boolean;
  cost_usd?: number;
  cost_cny?: number;
}

export interface TurnsPayload {
  total_turns?: number;
  turns?: TurnItem[];
}
export interface HotspotItem {
  turn?: number;
  step_idx?: number;
  delta_tokens?: number;
  context_after?: number;
  cause?: string;
}
export interface HotspotsPayload {
  found?: boolean;
  error?: string;
  recommended_distill_range?: [number, number] | number[];
  hotspots?: HotspotItem[];
}
export interface AdvicePayload {
  found?: boolean;
  reason?: string;
  gate_allowed?: boolean;
  break_even_turns?: number;
  pricing_known?: boolean;
  compact_overhead_usd?: number;
  compact_overhead_cny?: number;
  per_turn_saving_usd?: number;
  per_turn_saving_cny?: number;
  headline?: string;
  gate_reasons?: string[];
}
export interface DistillPayload {
  saved_note_path?: string;
  error?: string;
}
export interface ClaimGrantPayload {
  claimed?: boolean;
  reason?: string;
  handoff_conversation_id?: string;
}
export interface CreateHandoffPayload extends PendingGrant {
  blocked?: boolean;
  mode?: string;
  reasons?: string[];
}
export interface SetPrefsPayload {
  settings?: UiSettings;
  ui_settings?: UiSettings;
}
export interface UiMessageResponse {
  isError?: boolean;
  content?: Array<{ text?: string }>;
  error?: { message?: string };
  _meta?: Record<string, unknown>;
}

export type ContextLogicalTool =
  | "turns"
  | "hotspots"
  | "prepare_handoff"
  | "set_prefs"
  | "distill_slice"
  | "create_handoff"
  | "claim_grant"
  | "record_relay"
  | "record_compact"
  | "dismiss_grant";

export interface ContextToolResult<T = unknown> {
  isError?: boolean;
  content?: Array<{ text?: string }>;
  structuredContent?: T;
}

export interface ContextViewState {
  lang: LangCode;
  snapshot: ContextSnapshotData | null;
  childError?: string | null;
  loadingInitial?: boolean;
  canCallTools: boolean;
  canMessage: boolean;
  ownerCid?: string;
  themePref?: ThemePreference;
  currencyCode?: string;
}

export interface ContextViewHost {
  doc: Document;
  win?: Window & typeof globalThis;
  embedded: boolean;
  isHidden: () => boolean;
  callTool: (
    tool: ContextLogicalTool,
    args: Record<string, unknown>,
    opts?: { timeout?: number; background?: boolean }
  ) => Promise<ContextToolResult<unknown>>;
  sendMessage?: (text: string, meta?: Record<string, unknown>) => Promise<UiMessageResponse>;
  copyText: (text: string, okMsg?: string) => Promise<boolean>;
  notifyFlash?: (msg: string, tone?: "ok" | "er" | "wn") => void;
  requestRefresh: (fresh?: boolean) => Promise<void>;
  onFilterChange?: (tab: FilterTab) => void;
  onThemeChange?: (next: ThemePreference) => void;
  onPrefsSaved?: (payload: SetPrefsPayload) => void;
  onMicroMsg?: (msg: string) => void;
  onSettingsToggle?: (open: boolean) => void;
  onClearError?: () => void;
}

export interface ContextViewHandle {
  update(state: ContextViewState): void;
  getSnapshotArgs(): { limit: number; show_history: boolean; include_archived: boolean };
  toggleSettings(): void;
  closeTransient(): boolean;
  kickRelay(): void;
  preloadHero(): void;
  destroy(): void;
}

export type TimerHandle = ReturnType<typeof setTimeout>;
export type DomChild = Node | string | number | boolean | null | undefined | DomChild[];
export type AttrMap = Record<string, string | number | boolean | null | undefined> | 0 | null | undefined;

export const I18N = `Loading…|正在加载…
✓ Copied|✓ 已复制
Copy /compact|复制 /compact
Keep going|先不压缩
Ready|就绪
Opening…|正在打开…
Auto handoff|自动接续
Auto-run when ready|满足条件时自动执行
✓ Reminder copied|✓ 提醒已复制
Subagents running|子代理运行中
Compacting…|正在压缩…
Copy ID|复制 ID
New chat|开新会话
Can't hand off yet|暂不能接续
Used|已用
✓ New chat opened|✓ 已开新会话
✓ /compact sent|✓ 已发送 /compact
Ready to compact|可以压缩了
Ready for a new chat|可开启新会话
Error|出错
Refresh|刷新
Dismiss|关闭
Send /compact|发送 /compact
Other workspaces|其他工作区
No sessions|暂无会话
Pinned|置顶
Recent|最近
Failed|失败
Context|上下文
Subagent|子代理
Aside|顺便问
Settings|设置
Save|保存
Saving…|正在保存…
✓ Saved|✓ 已保存
Couldn't save|保存失败
Details|详情
Auto|自动
Waiting|等待中
✓ Done|✓ 已完成
Cancel|取消
Hotspots|热点
Handoff|接续`.split("\n").map((r) => r.split("|"));

export const AG_M = "com.google.antigravity/message";
export const CM = "cr-cap-msg";
export const THS: readonly ThemePreference[] = ["system", "light", "dark"];
export const TABS: readonly TrayTab[] = ["overview", "hotspots", "turns", "advice"];
export const FIDS: readonly FilterTab[] = ["active", "subs", "archived"];
export const DEF_T: [number, number, number] = [30e4, 36e4, 43e4];
export const KPI_LABELS = ["Cache hit|缓存命中", "Speed|速度", "Cost|费用", "Output|输出"] as const;
export const INSP_TAB_LABELS = ["Overview|概览", "Hotspots|热点", "Turns|逐轮", "Handoff|接续"] as const;

const DOT_CLS: Record<string, string> = { running: "run", waiting: "wait", error: "err", ready: "idle" };
const SUB_L: Record<string, string> = {
  slow_turn_self_expiry: "Cache expired|缓存过期",
  replica_spillover: "Cache dropped|缓存被清",
  model_switch_cold: "Model switched|换了模型",
};
const ERRS: Array<[RegExp, string]> = [
  [/^(Closed|Not con)/i, "Lost connection to Antigravity.|与 Antigravity 的连接已断开。"],
  [/^(Timeout:|ui\/|tools\/)/i, "Antigravity didn't respond. Try again.|Antigravity 没有响应，请重试。"],
  [/^(Bad |Unsup|Parent |Init:)/i, "Couldn't start the panel. Reopen it.|面板启动失败，请重新打开。"],
  [/^No (server|tool)/i, "This panel can't run actions here.|当前环境不支持面板操作。"],
];

const M = Math, S = String, rd = M.round, fl = M.floor;
export const num = (v: unknown): number => Number(v) || 0;
export const fx = (n: unknown, d = 0): string => num(n).toFixed(d);
export const clm = (v: number, a: number, b: number): number => M.min(b, M.max(a, v));
export const clp = (v: number): number => clm(v, 0, 100);
export const safeLvl = (l: unknown): SafeLevel => (l === "critical" || l === "warn" ? l : "ok");
export const lvlTone = (l: SafeLevel): LevelTone => (l === "critical" ? "er" : l === "warn" ? "wn" : "ok");
export const parseLoc = (r: unknown): LangCode | "" => {
  const s = S(r || "").trim().toLowerCase();
  return !s || s === "auto" ? "" : s.startsWith("zh") ? "zh-CN" : "en";
};
export const parseTheme = (v: unknown): ThemePreference => (v === "light" || v === "dark" ? v : "system");
export const parseHostTheme = (v: unknown): "light" | "dark" => (v === "light" ? "light" : "dark");
export const L = (i: number, l: LangCode): string => I18N[i][+(l === "zh-CN")];
export const tr = (e: string, l: LangCode): string => e.split("|")[+(l === "zh-CN")];
export const thrs = (it: SessionItem): [number, number, number] => [
  num(it.min_compact_tokens) || DEF_T[0],
  num(it.recommend_compact_tokens) || DEF_T[1],
  num(it.urgent_compact_tokens) || DEF_T[2],
];
export const getLim = (it: SessionItem, snap: ContextSnapshotData | null): number =>
  num(it.context_limit || snap?.thresholds?.max) || 512e3;
export const shortId = (id: string): string => (id.length > 12 ? `${id.slice(0, 6)}…${id.slice(-4)}` : id);
export const fmtK = (n: unknown): string => {
  const v = num(n);
  return v >= 1e6 ? `${fx(v / 1e6, 2)}M` : v >= 1e3 ? `${fx(v / 1e3, 1)}k` : S(v);
};
export const fmtMs = (v: unknown): string => {
  const n = num(v);
  return !n ? "—" : n >= 1e3 ? `${fx(n / 1e3, 1)}s` : `${n}ms`;
};
export const fmtClock = (iso: unknown): string => {
  const d = iso ? new Date(S(iso)) : null;
  return !d || Number.isNaN(d.getTime()) ? "—" : d.toTimeString().slice(0, 8);
};
export const fmtDur = (sec: unknown, l: LangCode): string => {
  const s = M.max(0, fl(num(sec))), m = fl(s / 60), hr = fl(m / 60);
  const pair = (a: number, ua: string, b: number, ub: string): string =>
    `${a}${tr(ua, l)}${b ? ` ${b}${tr(ub, l)}` : ""}`;
  if (s < 60) return `${s}${tr("s| 秒", l)}`;
  if (m < 60) return `${m}${tr("m| 分钟", l)}`;
  return hr < 24 ? pair(hr, "h| 小时", m % 60, "m| 分") : pair(fl(hr / 24), "d| 天", hr % 24, "h| 小时");
};
export const fmtAge = (ts: unknown, l: LangCode, nowMs = Date.now()): string => {
  if (!ts) return tr("Idle|空闲", l);
  const d = M.max(0, fl(nowMs / 1e3 - num(ts)));
  if (d < 60) return l === "zh-CN" ? "刚刚" : `${d}s ago`;
  const [n, u]: [number, string] =
    d < 3600 ? [fl(d / 60), "m| 分钟"] : d < 86400 ? [fl(d / 3600), "h| 小时"] : [fl(d / 86400), "d| 天"];
  return `${n}${tr(u, l)}${tr(" ago|前", l)}`;
};
export const fmtMoney = (
  u: unknown,
  c: unknown,
  l: LangCode,
  snap: ContextSnapshotData | null,
  d = 2,
  k = true,
  curOv?: string
): string => {
  const z = l === "zh-CN";
  if (k === false && !num(u) && !num(c)) return tr("Unpriced|未定价", l);
  if (snap?.currency_explicit) {
    return `${snap.currency_symbol || "$"}${fx(S(snap.currency_code).toUpperCase() === "USD" ? u : c, d)}`;
  }
  const ov = S(curOv || "").toUpperCase();
  if (ov === "USD") return `$${fx(u, d)}`;
  if (ov === "CNY") return `¥${fx(c, d)}`;
  return `${z ? "¥" : "$"}${fx(z ? c : u, d)}`;
};
export const errTxt = (raw: unknown, l: LangCode): string =>
  tr(ERRS.find(([r]) => r.test(S(raw || "").trim()))?.[1] || "Something went wrong. Try again.|操作失败，请重试。", l);
export const normWs = (r: unknown): string => {
  let s = S(r || "").trim();
  if (s.startsWith("file://")) {
    s = s.slice(7);
    try { s = decodeURIComponent(s); } catch {}
  }
  return s.length > 1 ? s.replace(/\/+$/, "") : s;
};
export const sameWs = (daemonWs: unknown, ws: unknown, allWs?: unknown[]): boolean => {
  const dws = normWs(daemonWs);
  if (!dws) return true;
  const list = [ws, ...(Array.isArray(allWs) ? allWs : [])].map(normWs).filter(Boolean);
  return list.some((w) => w === dws || w.startsWith(`${dws}/`) || dws.startsWith(`${w}/`));
};
export const getHero = (snap: ContextSnapshotData | null): SessionItem | null => {
  const m = (snap?.sessions || []).filter((x) => !x.archived);
  return m.find((x) => x.is_active) || m[0] || null;
};
export const findSession = (snap: ContextSnapshotData | null, cid: string): SessionItem | undefined =>
  snap
    ? (snap.sessions || [])
        .flatMap((s) => [s, ...(s.subagents || [])])
        .concat(snap.orphan_subagents || [])
        .find((x) => x.id === cid)
    : undefined;
export const canDirectCid = (
  snap: ContextSnapshotData | null,
  canMessage: boolean,
  ownerCid: string,
  cid: string | undefined,
  ws: unknown,
  allWs?: unknown[]
): boolean => {
  if (!canMessage || !cid) return false;
  if (ownerCid) return ownerCid === cid;
  return !!(
    getHero(snap)?.id === cid &&
    sameWs(snap?.daemon_workspace, ws, allWs) &&
    num(snap?.summary?.running_main_count) <= 1
  );
};
export const getLiveDot = (it: SessionItem | null | undefined): string =>
  (it?.live_status ? DOT_CLS[it.live_status] : undefined) || (it?.is_active ? "run" : "idle");
export const getLivePhaseBadge = (
  it: SessionItem | null | undefined,
  l: LangCode
): { cls: string; text: string } | null => {
  const s = it?.live_status, p = it?.live_phase;
  const sec = M.max(0, fl(num(it?.live_elapsed_sec)));
  const el = sec > 0 ? ` · ${fmtDur(sec, l)}` : "";
  if (p === "compacting") return { cls: s === "waiting" ? "wn" : "in", text: `${tr("Compacting|正在压缩", l)}${el}` };
  if (s === "waiting") return { cls: "wn", text: `${L(38, l)}${el}` };
  if (s === "error") return { cls: "er", text: L(19, l) };
  return null;
};
export const getCold = (it: SessionItem) => ({
  t: num(it.cold_cache_breakdown?.turn_start_cold ?? it.turn_start_cold_count),
  m: num(it.cold_cache_breakdown?.mid_loop_cold ?? it.mid_loop_cold_count),
  p: num(it.cold_cache_breakdown?.post_compact_cold ?? it.post_compact_cold_count),
  s: num(it.mid_loop_breakdown?.slow_turn_self_expiry),
  r: num(it.mid_loop_breakdown?.replica_spillover),
  w: num(it.mid_loop_breakdown?.model_switch_cold),
});
export const coldKind = (t: TurnItem, l: LangCode): string => {
  const k = t.cold_cache_kind, sr = t.cold_cache_sub_reason;
  if (k === "mid_loop_cold") {
    return tr((sr ? SUB_L[sr] : undefined) || (t.is_partial_cold ? "Partly reused|部分复用" : "Lost mid-turn|中途失效"), l);
  }
  return tr(k === "post_compact_cold" ? "After compact|压缩后重建" : "New-turn miss|新一轮未命中", l);
};
export const isLowCache = (it: SessionItem): boolean =>
  num(it.turns) > 0 && it.cache_hit_rate != null && num(it.cache_hit_rate) < 75;
export const getTriage = (it: SessionItem, l: LangCode) => {
  const lvl = safeLvl(it.level), ctx = num(it.latest_context_tokens);
  const [w, cmp, crit] = thrs(it), lowCache = isLowCache(it), zh = l === "zh-CN";
  const tier: "critical" | "compact" | "warn" | "ok" =
    ctx >= crit || lvl === "critical"
      ? "critical"
      : ctx >= cmp || it.suggest_compact
        ? "compact"
        : ctx >= w || lvl === "warn"
          ? "warn"
          : "ok";
  const tone: LevelTone = tier === "critical" ? "er" : tier === "compact" || tier === "warn" ? "wn" : "ok";
  const gap = M.max(0, cmp - ctx), over = M.max(0, ctx - cmp), overCrit = M.max(0, ctx - crit);
  const pill = it.just_compacted
    ? tr("Compacted|已压缩", l)
    : tier === "critical"
      ? tr("Critical|临界", l)
      : tier === "compact"
        ? tr("Compact|建议压缩", l)
        : tier === "warn"
          ? tr("Watch|关注", l)
          : tr("Healthy|健康", l);
  let verdict: string;
  if (tier === "critical") {
    verdict = zh
      ? `已达 ${fmtK(crit)} 临界压缩线（超出 ${fmtK(overCrit)}）：请先保存接续或热点笔记并立即执行 /compact。`
      : `Reached ${fmtK(crit)} critical line (over by ${fmtK(overCrit)}): save handoff or hotspots and run /compact now.`;
  } else if (tier === "compact") {
    verdict = zh
      ? `已超 ${fmtK(cmp)} 建议压缩线 ${fmtK(over)}，先看热点再接续。`
      : `Over ${fmtK(cmp)} compact line by ${fmtK(over)} — inspect hotspots or prepare handoff.`;
  } else if (tier === "warn") {
    verdict = zh
      ? `接近预警区（超 ${fmtK(w)} 预警线，距 ${fmtK(cmp)} 建议压缩线尚余 ${fmtK(gap)}），可查看高占比热点。`
      : `Approaching compact line (above ${fmtK(w)} warn mark, ${fmtK(gap)} left to ${fmtK(cmp)}).`;
  } else {
    verdict = zh ? `距建议压缩线还有 ${fmtK(gap)}，无需操作。` : `${fmtK(gap)} to the compact line. Nothing to do.`;
  }
  return { warn: w, cmp, crit, ctx, tier, tone, pill, verdict, lowCache, needsAttention: tier !== "ok" || lowCache, gap, over };
};
export const extractRelayCid = (r: UiMessageResponse | null | undefined): string => {
  const meta = r?._meta?.[AG_M] as { conversationId?: unknown } | undefined;
  return S(meta?.conversationId || "").trim();
};

export function createDomKit(doc: Document) {
  const NS = doc.documentElement?.namespaceURI?.replace("1999/xhtml", "2000/svg") || "";
  const h = <K extends keyof HTMLElementTagNameMap>(
    t: K,
    c?: string,
    a?: AttrMap,
    ...ch: DomChild[]
  ): HTMLElementTagNameMap[K] => {
    const n = doc.createElement(t);
    if (c) n.className = c;
    if (a) {
      for (const k in a) {
        const v = a[k];
        if (v == null || v === false) continue;
        if (k === "h") n.hidden = true;
        else if (k === "s") n.style.cssText = S(v);
        else {
          n.setAttribute(k, v === true ? "" : S(v));
          if (k.startsWith("data-") && n.dataset) n.dataset[k.slice(5)] = S(v);
        }
      }
    }
    const add = (x: DomChild): void => {
      if (x == null || x === false) return;
      if (Array.isArray(x)) x.forEach(add);
      else n.appendChild(typeof x === "object" ? x : doc.createTextNode(S(x)));
    };
    add(ch);
    return n;
  };
  const dv = (c: string, ...x: DomChild[]): HTMLDivElement => h("div", c, 0, ...x);
  const sp = (c: string, ...x: DomChild[]): HTMLSpanElement => h("span", c, 0, ...x);
  const hd0 = <K extends keyof HTMLElementTagNameMap>(t: K, c: string, ...x: DomChild[]): HTMLElementTagNameMap[K] =>
    h(t, c, { h: 1 }, ...x);
  const hdv = (c = "", ...x: DomChild[]): HTMLDivElement => hd0("div", c, ...x);
  const bt = (
    c: string,
    a: string,
    tx: DomChild,
    id?: string,
    ex?: Record<string, string | number | boolean | null | undefined>
  ): HTMLButtonElement => h("button", c, { type: "button", "data-a": a, ...(id ? { "data-i": id } : {}), ...ex }, tx);
  const mkB = (
    c: string,
    a: string,
    tx: DomChild,
    id?: string,
    ex?: Record<string, string | number | boolean | null | undefined>
  ): HTMLButtonElement => bt(`bt${c ? ` ${c}` : ""}`, a, tx, id, ex);
  const sv = (z: number, ps: string[], c0?: boolean | number): SVGSVGElement => {
    const mk = (t: string, a: Record<string, string | number>): SVGElement => {
      const n = doc.createElementNS(NS, t) as SVGElement;
      for (const k in a) n.setAttribute(k, S(a[k]));
      return n;
    };
    const s = mk("svg", {
      width: z, height: z, viewBox: "0 0 16 16", fill: "none", stroke: "currentColor",
      "stroke-width": 1.5, "stroke-linecap": "round", "aria-hidden": 1,
    }) as SVGSVGElement;
    ps.forEach((d, i) => s.appendChild(mk("path", c0 && i === 1 ? { d, opacity: 0.55 } : { d })));
    if (c0) s.appendChild(mk("circle", { cx: 8, cy: 8, r: 1, fill: "currentColor", stroke: "none" }));
    return s;
  };
  const mkEmb = (dc?: string | 0, big?: boolean | number): [HTMLSpanElement, HTMLSpanElement] => {
    const d = sp(`dt ${dc || "idle"}`);
    const paths = ["M3.2 12.8A6.5 6.5 0 1 1 13.4 4.4", "M5.6 10.4A3.4 3.4 0 1 1 10.8 5.9", "M8 8l4.4-4.4"];
    const style = big ? { s: "width:32px;height:32px;border-radius:8px" } : 0;
    return [h("span", "eb", style, sv(big ? 18 : 14, paths, 1), d), d];
  };
  return { h, dv, sp, hd0, hdv, bt, mkB, sv, mkEmb };
}

export const setCh = (e: HTMLElement, a: Array<Node | null | undefined | false>): void => {
  while (e.firstChild) e.firstChild.remove();
  a.forEach((n) => n && e.appendChild(n));
};
export const setCls = (e: Element | null | undefined, c: string): void => {
  if (e && e.className !== c) e.className = c;
};
export const setTxt = (e: Node | null | undefined, v: unknown): void => {
  const s = S(v ?? "");
  if (e && e.textContent !== s) e.textContent = s;
};
export const sa = (e: Element | null | undefined, k: string, v: unknown): void => {
  const s = S(v);
  if (e && e.getAttribute?.(k) !== s) e.setAttribute(k, s);
};
export const ar = (e: Element | null | undefined, k: string, v: unknown): void => sa(e, `aria-${k}`, v);
export const hd = (e: HTMLElement | null | undefined, b: unknown): void => {
  if (e) e.hidden = !!b;
};
export const cl = (e: Element | null | undefined, c: string, b: unknown): void => {
  e?.classList?.toggle?.(c, !!b);
};
export const pc0 = (p: boolean): string => `${p ? "p" : "s"} ${CM}`;
export const subTxt = (n: number, l: LangCode): string =>
  l === "zh-CN" ? `${n} 个子代理` : `${n} subagent${n === 1 ? "" : "s"}`;
export const subRunTxt = (n: number, l: LangCode): string =>
  l === "zh-CN" ? `${n} 个子代理运行中` : `${n} subagent${n === 1 ? "" : "s"} running`;
export const clipErr = (v: unknown): string => S(v || "").trim().slice(0, 120);
export const roundInt = rd;
