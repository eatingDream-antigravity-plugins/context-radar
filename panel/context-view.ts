// Shared mountable Context Radar view module (standalone dashboard + Agy Deck embedded tab).
// Zero bridge/App() dependency, pure DOM createElement, scoped under .cr-scope.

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

export interface TurnsPayload { total_turns?: number; turns?: TurnItem[]; }
export interface HotspotItem { turn?: number; step_idx?: number; delta_tokens?: number; context_after?: number; cause?: string; }
export interface HotspotsPayload { found?: boolean; error?: string; recommended_distill_range?: [number, number] | number[]; hotspots?: HotspotItem[]; }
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
export interface DistillPayload { saved_note_path?: string; error?: string; }
export interface ClaimGrantPayload { claimed?: boolean; reason?: string; handoff_conversation_id?: string; }
export interface CreateHandoffPayload extends PendingGrant { blocked?: boolean; mode?: string; reasons?: string[]; }
export interface SetPrefsPayload { settings?: UiSettings; ui_settings?: UiSettings; }
export interface UiMessageResponse { isError?: boolean; content?: Array<{ text?: string }>; error?: { message?: string }; _meta?: Record<string, unknown>; }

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

type TimerHandle = ReturnType<typeof setTimeout>;
type DomChild = Node | string | number | boolean | null | undefined | DomChild[];
type AttrMap = Record<string, string | number | boolean | null | undefined> | 0 | null | undefined;
type RowEntry = [HTMLElement, HTMLElement, HTMLElement[], HTMLElement];
type SubEntry = [HTMLElement, HTMLElement, HTMLElement, HTMLElement, HTMLElement];
type SubCache = { map: Map<string, SubEntry>; more: HTMLButtonElement | null };
type BannerState = [HTMLElement, HTMLElement, HTMLElement, HTMLElement, HTMLElement, HTMLElement, HTMLElement, HTMLElement, string];
type InspState = [
  HTMLElement, HTMLElement, HTMLElement, HTMLElement, HTMLElement,
  HTMLElement, HTMLElement, HTMLElement, HTMLElement, HTMLElement,
  HTMLElement, HTMLElement[], HTMLElement, HTMLElement, HTMLElement,
  Array<[HTMLElement, HTMLElement, HTMLElement]>, HTMLElement[], HTMLElement, string, string,
];
type FilterState = [HTMLElement, HTMLElement[], HTMLElement, HTMLElement, HTMLButtonElement];
type EmptyState = [HTMLElement, HTMLElement, HTMLElement];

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

const K_SP = "set_prefs", K_ERR = "isError", K_HP = "handoff_prompt", K_RC = "record_compact", K_HS = "hotspots";
const K_MLC = "mid_loop_cold", K_PCC = "post_compact_cold", K_CID = "conversation_id", K_HCID = "handoff_conversation_id";
const K_AAH = "allow_auto_handoff", K_RSC = "running_subagent_count", K_LCT = "latest_context_tokens";
const K_CC = "compact_command", K_CS = "compact_status", K_SC = "suggest_compact", K_IS = "is_subagent";
const K_SC2 = "structuredContent", K_GID = "grant_id", K_SN = "saved_note_path", K_SA = "subagents", K_AR = "archived";
const K_WS = "workspace", K_WSS = "workspaces", K_CT = "context_tokens", K_RCT = "recommend_compact_tokens";
const K_US = "ui_settings", K_DW = "daemon_workspace", K_PK = "pricing_known";
const K_CC2 = "currency_code", K_FX = "fx_rate", K_PI = "poll_interval_sec", K_BP = "bg_poll_interval_sec", K_CTH = "compact_threshold", K_TH = "theme", K_LHT = "last_host_theme";

export const AG_M = "com.google.antigravity/message";
export const CM = "cr-cap-msg";
export const THS: readonly ThemePreference[] = ["system", "light", "dark"];
export const TABS: readonly TrayTab[] = ["overview", K_HS, "turns", "advice"];
export const FIDS: readonly FilterTab[] = ["active", "subs", K_AR];
const DEF_T: [number, number, number] = [30e4, 36e4, 43e4];
const KPI_LABELS = ["Cache hit|缓存命中", "Speed|速度", "Cost|费用", "Output|输出"] as const;
const INSP_TAB_LABELS = ["Overview|概览", "Hotspots|热点", "Turns|逐轮", "Handoff|接续"] as const;
const DOT_CLS: Record<string, string> = { running: "run", waiting: "wait", error: "err", ready: "idle" };
const SUB_L: Record<string, string> = { slow_turn_self_expiry: "Cache expired|缓存过期", replica_spillover: "Cache dropped|缓存被清", model_switch_cold: "Model switched|换了模型" };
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
export const thrs = (it: SessionItem): [number, number, number] => [num(it.min_compact_tokens) || DEF_T[0], num(it[K_RCT]) || DEF_T[1], num(it.urgent_compact_tokens) || DEF_T[2]];
export const getLim = (it: SessionItem, snap: ContextSnapshotData | null): number => num(it.context_limit || snap?.thresholds?.max) || 512e3;
export const shortId = (id: string): string => (id.length > 12 ? `${id.slice(0, 6)}…${id.slice(-4)}` : id);
export const fmtK = (n: unknown): string => { const v = num(n); return v >= 1e6 ? `${fx(v / 1e6, 2)}M` : v >= 1e3 ? `${fx(v / 1e3, 1)}k` : S(v); };
export const fmtMs = (v: unknown): string => { const n = num(v); return !n ? "—" : n >= 1e3 ? `${fx(n / 1e3, 1)}s` : `${n}ms`; };
export const fmtClock = (iso: unknown): string => { const d = iso ? new Date(S(iso)) : null; return !d || Number.isNaN(d.getTime()) ? "—" : d.toTimeString().slice(0, 8); };
export const fmtDur = (sec: unknown, l: LangCode): string => {
  const s = M.max(0, fl(num(sec))), m = fl(s / 60), hr = fl(m / 60);
  const p = (a: number, ua: string, b: number, ub: string): string => `${a}${tr(ua, l)}${b ? ` ${b}${tr(ub, l)}` : ""}`;
  return s < 60 ? `${s}${tr("s| 秒", l)}` : m < 60 ? `${m}${tr("m| 分钟", l)}` : hr < 24 ? p(hr, "h| 小时", m % 60, "m| 分") : p(fl(hr / 24), "d| 天", hr % 24, "h| 小时");
};
export const fmtAge = (ts: unknown, l: LangCode, nowMs = Date.now()): string => {
  if (!ts) return tr("Idle|空闲", l);
  const d = M.max(0, fl(nowMs / 1e3 - num(ts)));
  if (d < 60) return l === "zh-CN" ? "刚刚" : `${d}s ago`;
  const [n, u]: [number, string] = d < 3600 ? [fl(d / 60), "m| 分钟"] : d < 86400 ? [fl(d / 3600), "h| 小时"] : [fl(d / 86400), "d| 天"];
  return `${n}${tr(u, l)}${tr(" ago|前", l)}`;
};
export const fmtMoney = (u: unknown, c: unknown, l: LangCode, snap: ContextSnapshotData | null, d = 2, k = true, curOv?: string): string => {
  const z = l === "zh-CN";
  if (k === false && !num(u) && !num(c)) return tr("Unpriced|未定价", l);
  if (snap?.currency_explicit) return `${snap.currency_symbol || "$"}${fx(S(snap[K_CC2]).toUpperCase() === "USD" ? u : c, d)}`;
  const ov = S(curOv || "").toUpperCase();
  if (ov === "USD") return `$${fx(u, d)}`;
  if (ov === "CNY") return `¥${fx(c, d)}`;
  return `${z ? "¥" : "$"}${fx(z ? c : u, d)}`;
};
export const errTxt = (raw: unknown, l: LangCode): string => tr(ERRS.find(([r]) => r.test(S(raw || "").trim()))?.[1] || "Something went wrong. Try again.|操作失败，请重试。", l);
export const normWs = (r: unknown): string => {
  let s = S(r || "").trim();
  if (s.startsWith("file://")) { s = s.slice(7); try { s = decodeURIComponent(s); } catch {} }
  return s.length > 1 ? s.replace(/\/+$/, "") : s;
};
export const sameWs = (daemonWs: unknown, ws: unknown, allWs?: unknown[]): boolean => {
  const dws = normWs(daemonWs);
  return !dws || [ws, ...(Array.isArray(allWs) ? allWs : [])].map(normWs).filter(Boolean).some((w) => w === dws || w.startsWith(`${dws}/`) || dws.startsWith(`${w}/`));
};
export const getHero = (snap: ContextSnapshotData | null): SessionItem | null => {
  const m = (snap?.sessions || []).filter((x) => !x[K_AR]);
  return m.find((x) => x.is_active) || m[0] || null;
};
export const findSession = (snap: ContextSnapshotData | null, cid: string): SessionItem | undefined =>
  snap ? (snap.sessions || []).flatMap((s) => [s, ...(s[K_SA] || [])]).concat(snap.orphan_subagents || []).find((x) => x.id === cid) : undefined;
export const canDirectCid = (snap: ContextSnapshotData | null, canMessage: boolean, ownerCid: string, cid: string | undefined, ws: unknown, allWs?: unknown[]): boolean =>
  !canMessage || !cid ? false : ownerCid ? ownerCid === cid : !!(getHero(snap)?.id === cid && sameWs(snap?.[K_DW], ws, allWs) && num(snap?.summary?.running_main_count) <= 1);
export const getLiveDot = (it: SessionItem | null | undefined): string => (it?.live_status ? DOT_CLS[it.live_status] : undefined) || (it?.is_active ? "run" : "idle");
export const getLivePhaseBadge = (it: SessionItem | null | undefined, l: LangCode): { cls: string; text: string } | null => {
  const s = it?.live_status, p = it?.live_phase, sec = M.max(0, fl(num(it?.live_elapsed_sec))), el = sec > 0 ? ` · ${fmtDur(sec, l)}` : "";
  return p === "compacting" ? { cls: s === "waiting" ? "wn" : "in", text: `${tr("Compacting|正在压缩", l)}${el}` } : s === "waiting" ? { cls: "wn", text: `${L(38, l)}${el}` } : s === "error" ? { cls: "er", text: L(19, l) } : null;
};
export const getCold = ({ cold_cache_breakdown: c, mid_loop_breakdown: mb, turn_start_cold_count: t, mid_loop_cold_count: m, post_compact_cold_count: p }: SessionItem) =>
  ({ t: num(c?.turn_start_cold ?? t), m: num(c?.[K_MLC] ?? m), p: num(c?.[K_PCC] ?? p), s: num(mb?.slow_turn_self_expiry), r: num(mb?.replica_spillover), w: num(mb?.model_switch_cold) });
export const coldKind = (t: TurnItem, l: LangCode): string => {
  const k = t.cold_cache_kind, sr = t.cold_cache_sub_reason;
  return k === K_MLC ? tr((sr ? SUB_L[sr] : undefined) || (t.is_partial_cold ? "Partly reused|部分复用" : "Lost mid-turn|中途失效"), l) : tr(k === K_PCC ? "After compact|压缩后重建" : "New-turn miss|新一轮未命中", l);
};
export const isLowCache = (it: SessionItem): boolean => num(it.turns) > 0 && it.cache_hit_rate != null && num(it.cache_hit_rate) < 75;
export const getTriage = (it: SessionItem, l: LangCode) => {
  const lvl = safeLvl(it.level), ctx = num(it[K_LCT]), [w, cmp, crit] = thrs(it), lowCache = isLowCache(it), zh = l === "zh-CN";
  const tier: "critical" | "compact" | "warn" | "ok" = ctx >= crit || lvl === "critical" ? "critical" : ctx >= cmp || it[K_SC] ? "compact" : ctx >= w || lvl === "warn" ? "warn" : "ok";
  const tone: LevelTone = tier === "critical" ? "er" : tier === "compact" || tier === "warn" ? "wn" : "ok";
  const gap = M.max(0, cmp - ctx), over = M.max(0, ctx - cmp), overCrit = M.max(0, ctx - crit);
  const pill = it.just_compacted ? tr("Compacted|已压缩", l) : tier === "critical" ? tr("Critical|临界", l) : tier === "compact" ? tr("Compact|建议压缩", l) : tier === "warn" ? tr("Watch|关注", l) : tr("Healthy|健康", l);
  const verdict = tier === "critical"
    ? (zh ? `已达 ${fmtK(crit)} 临界压缩线（超出 ${fmtK(overCrit)}）：请先保存接续或热点笔记并立即执行 /compact。` : `Reached ${fmtK(crit)} critical line (over by ${fmtK(overCrit)}): save handoff or hotspots and run /compact now.`)
    : tier === "compact"
      ? (zh ? `已超 ${fmtK(cmp)} 建议压缩线 ${fmtK(over)}，先看热点再接续。` : `Over ${fmtK(cmp)} compact line by ${fmtK(over)} — inspect hotspots or prepare handoff.`)
      : tier === "warn"
        ? (zh ? `接近预警区（超 ${fmtK(w)} 预警线，距 ${fmtK(cmp)} 建议压缩线尚余 ${fmtK(gap)}），可查看高占比热点。` : `Approaching compact line (above ${fmtK(w)} warn mark, ${fmtK(gap)} left to ${fmtK(cmp)}).`)
        : (zh ? `距建议压缩线还有 ${fmtK(gap)}，无需操作。` : `${fmtK(gap)} to the compact line. Nothing to do.`);
  return { warn: w, cmp, crit, ctx, tier, tone, pill, verdict, lowCache, needsAttention: tier !== "ok" || lowCache, gap, over };
};
export const extractRelayCid = (r: UiMessageResponse | null | undefined): string => {
  const meta = r?._meta?.[AG_M] as { conversationId?: unknown } | undefined;
  return S(meta?.conversationId || "").trim();
};

export function createDomKit(doc: Document) {
  const NS = doc.documentElement?.namespaceURI?.replace("1999/xhtml", "2000/svg") || "";
  const h = <K extends keyof HTMLElementTagNameMap>(t: K, c?: string, a?: AttrMap, ...ch: DomChild[]): HTMLElementTagNameMap[K] => {
    const n = doc.createElement(t);
    if (c) n.className = c;
    if (a) for (const k in a) {
      const v = a[k]; if (v == null || v === false) continue;
      if (k === "h") n.hidden = true;
      else if (k === "s") n.style.cssText = S(v);
      else {
        n.setAttribute(k, v === true ? "" : S(v));
        if (k.startsWith("data-") && n.dataset) n.dataset[k.slice(5)] = S(v);
      }
    }
    const add = (x: DomChild): void => { if (x != null && x !== false) Array.isArray(x) ? x.forEach(add) : n.appendChild(typeof x === "object" ? x : doc.createTextNode(S(x))); };
    add(ch);
    return n;
  };
  const dv = (c: string, ...x: DomChild[]): HTMLDivElement => h("div", c, 0, ...x);
  const sp = (c: string, ...x: DomChild[]): HTMLSpanElement => h("span", c, 0, ...x);
  const hd0 = <K extends keyof HTMLElementTagNameMap>(t: K, c: string, ...x: DomChild[]): HTMLElementTagNameMap[K] => h(t, c, { h: 1 }, ...x);
  const hdv = (c = "", ...x: DomChild[]): HTMLDivElement => hd0("div", c, ...x);
  const bt = (c: string, a: string, tx: DomChild, id?: string, ex?: Record<string, string | number | boolean | null | undefined>): HTMLButtonElement =>
    h("button", c, { type: "button", "data-a": a, ...(id ? { "data-i": id } : {}), ...ex }, tx);
  const mkB = (c: string, a: string, tx: DomChild, id?: string, ex?: Record<string, string | number | boolean | null | undefined>): HTMLButtonElement =>
    bt(`bt${c ? ` ${c}` : ""}`, a, tx, id, ex);
  const sv = (z: number, ps: string[], c0?: boolean | number): SVGSVGElement => {
    const mk = (t: string, a: Record<string, string | number>): SVGElement => { const n = doc.createElementNS(NS, t) as SVGElement; for (const k in a) n.setAttribute(k, S(a[k])); return n; };
    const s = mk("svg", { width: z, height: z, viewBox: "0 0 16 16", fill: "none", stroke: "currentColor", "stroke-width": 1.5, "stroke-linecap": "round", "aria-hidden": 1 }) as SVGSVGElement;
    ps.forEach((d, i) => s.appendChild(mk("path", c0 && i === 1 ? { d, opacity: .55 } : { d })));
    if (c0) s.appendChild(mk("circle", { cx: 8, cy: 8, r: 1, fill: "currentColor", stroke: "none" }));
    return s;
  };
  const mkEmb = (dc?: string | 0, big?: boolean | number): [HTMLSpanElement, HTMLSpanElement] => {
    const d = sp(`dt ${dc || "idle"}`);
    return [h("span", "eb", big ? { s: "width:32px;height:32px;border-radius:8px" } : 0, sv(big ? 18 : 14, ["M3.2 12.8A6.5 6.5 0 1 1 13.4 4.4", "M5.6 10.4A3.4 3.4 0 1 1 10.8 5.9", "M8 8l4.4-4.4"], 1), d), d];
  };
  return { h, dv, sp, hd0, hdv, bt, mkB, sv, mkEmb };
}

export const setCh = (e: HTMLElement, a: Array<Node | null | undefined | false>): void => { while (e.firstChild) e.firstChild.remove(); a.forEach((n) => n && e.appendChild(n)); };
export const setCls = (e: Element | null | undefined, c: string): void => { if (e && e.className !== c) e.className = c; };
export const setTxt = (e: Node | null | undefined, v: unknown): void => { const s = S(v ?? ""); if (e && e.textContent !== s) e.textContent = s; };
export const sa = (e: Element | null | undefined, k: string, v: unknown): void => { const s = S(v); if (e && e.getAttribute?.(k) !== s) e.setAttribute(k, s); };
export const ar = (e: Element | null | undefined, k: string, v: unknown): void => sa(e, `aria-${k}`, v);
export const hd = (e: HTMLElement | null | undefined, b: unknown): void => { if (e) e.hidden = !!b; };
export const cl = (e: Element | null | undefined, c: string, b: unknown): void => { e?.classList?.toggle?.(c, !!b); };
export const pc0 = (p: boolean): string => `${p ? "p" : "s"} ${CM}`;

export function buildRelayHelpers(kit: ReturnType<typeof createDomKit>) {
  const { dv, sp, bt, mkB } = kit;
  const idTxt = (id: string, l: LangCode, copiedId: string | null, cmp?: boolean | number): string => copiedId === id ? L(1, l) : cmp ? L(11, l) : shortId(id);
  const mkId = (id: string | undefined, l: LangCode, copiedId: string | null, cmp?: boolean | number): HTMLButtonElement | null =>
    id ? bt(`id${copiedId === id ? " ok" : ""}`, "ci", idTxt(id, l, copiedId, cmp), id, { title: id }) : null;
  const wr = (lb: string, v: string | undefined, l: LangCode): HTMLDivElement | "" | undefined => v && dv("wr", `${tr(lb, l)} ${v}`);
  const relayNotes = (g: PendingGrant, l: LangCode, copiedId: string | null, sl?: string): HTMLElement[] =>
    [g[K_HCID] && dv("ac", sp("", tr("New chat:|新会话：", l)), mkId(g[K_HCID], l, copiedId)), wr("Keep:|保留：", g.preserve_points, l), wr("Next:|下一步：", g.resume_task, l), wr("Notes:|要点：", sl, l)].filter((x): x is HTMLDivElement => Boolean(x));
  const relayBtns = (g: PendingGrant, l: LangCode, isIn: boolean, canC: boolean, canN: boolean, id?: string): HTMLButtonElement[] => {
    const p = canC && g.kind === "compact";
    return [g[K_CC] ? mkB("s", isIn ? "ccc" : "cpc", L(2, l), id) : null, canC ? mkB(pc0(p), isIn ? "c0" : "c1", L(22, l), id) : null, canN ? mkB(pc0(!p), isIn ? "r0" : "r1", L(12, l), id) : null].filter((x): x is HTMLButtonElement => x !== null);
  };
  return { idTxt, mkId, relayNotes, relayBtns };
}

export function canAutoRelayGrant(params: {
  p: PendingGrant | null | undefined;
  isInline: boolean;
  canMessage: boolean;
  canCallTools: boolean;
  hidden: boolean;
  snapshot: ContextSnapshotData | null;
  ownerCid: string;
  allowAutoHandoff: boolean;
  attemptedGrants: Set<string>;
}): string {
  const { p, isInline, canMessage, canCallTools, hidden, snapshot, ownerCid, allowAutoHandoff, attemptedGrants } = params;
  if (!p?.[K_GID] || !canMessage || !canCallTools || hidden) return "";
  const isCmp = p.kind === "compact", gid = p[K_GID], cid = p[K_CID];
  if (isCmp ? (!p[K_CC] || p.acp_proxy_active) : !p[K_HP]) return "";
  if (!isInline && (isCmp ? !canDirectCid(snapshot, canMessage, ownerCid, cid, p[K_WS], p[K_WSS]) : (!sameWs(snapshot?.[K_DW], p[K_WS], p[K_WSS]) || (ownerCid ? ownerCid !== cid : (!snapshot?.[K_DW] || num(snapshot?.summary?.running_main_count) > 1))))) return "";
  if (!(isInline ? !!p[K_AAH] : !!(allowAutoHandoff && p[K_AAH] !== false)) || p.auto_fire === false || p.claimed || p[K_HCID] || p[K_CS] || attemptedGrants.has(gid)) return "";
  return isCmp ? "auto_compact" : "auto_handoff";
}

export async function dispatchGrantRelay(params: {
  grant: PendingGrant;
  claimMode: string;
  isInline: boolean;
  isCmp: boolean;
  lang: LangCode;
  canMessage: boolean;
  canCallTools: boolean;
  ownerCid: string;
  snapshot: ContextSnapshotData | null;
  callTool: ContextViewHost["callTool"];
  sendMessage?: ContextViewHost["sendMessage"];
  copyText: ContextViewHost["copyText"];
  flash: (msg: string, tone?: "ok" | "er" | "wn") => void;
  onClaimed?: (gid: string) => void;
  onInlineState?: (status: string, hcid?: string) => void;
  onDone?: () => void;
}): Promise<void> {
  const { grant: p, claimMode, isInline, isCmp, lang, canMessage, canCallTools, ownerCid, snapshot, callTool, sendMessage, copyText, flash, onClaimed, onInlineState, onDone } = params;
  const gid = p[K_GID] || "", cmd = p[K_CC] || "/compact", cid = p[K_CID] || "", ws = p[K_WS] || "", dws = snapshot?.[K_DW], txt = isCmp ? cmd : p[K_HP] || "", isMan = claimMode.startsWith("manual");
  if (!txt) return;
  const lAt = (i: number) => L(i, lang);
  const cpCmp = () => copyText(cmd, `${lAt(1)} /compact`);
  const fail = (m: string): void => { if (isInline) onInlineState?.("manual"); m ? flash(m, "wn") : onDone?.(); };
  const mf = (m: string): void => fail(isMan ? m : ""), ow = lAt(23);
  if (!canMessage || (isCmp && !isInline && !canDirectCid(snapshot, canMessage, ownerCid, cid, ws, p[K_WSS]))) { if (isMan) await cpCmp(); return fail(""); }
  if (!isInline && !sameWs(dws, ws, p[K_WSS])) { if (isMan) await copyText(cmd); return mf(ow); }
  if (!canCallTools || !gid) { if (isMan) await cpCmp(); return mf(lAt(14)); }
  try {
    const sc = (await callTool("claim_grant", { [K_GID]: gid, [K_CID]: cid, [K_WS]: isInline ? ws || dws : dws || ws, claim_mode: claimMode }))?.[K_SC2] as ClaimGrantPayload | undefined;
    if (!sc?.claimed) {
      const r = sc?.reason || "";
      if (isInline) {
        if (sc?.[K_HCID]) { p[K_HCID] = sc[K_HCID]; onInlineState?.("sent", sc[K_HCID]); }
        else onInlineState?.(/^(already_|session_adv)/.test(r) ? "old" : "manual");
        return onDone?.();
      }
      return mf(r.endsWith("mismatch") ? ow : lAt(14));
    }
  } catch { return mf(lAt(27)); }
  onClaimed?.(gid);
  const rc = (st0: string): Promise<unknown> | 0 => canCallTools && gid ? callTool(K_RC, { [K_GID]: gid, status: st0 }).catch(() => {}) : 0;
  const failCmp = async (st0: string, m: string): Promise<void> => { if (isCmp) { await rc(st0); p[K_CS] = st0; await cpCmp(); } fail(m); };
  const clip = (v: unknown): string => S(v || "").trim().slice(0, 120);
  try {
    if (!sendMessage) return await failCmp("fallback_copied:no_send_message", `${lAt(1)} /compact`);
    const res = await sendMessage(txt, isCmp ? undefined : { [AG_M]: { target: "new" } });
    if (res?.[K_ERR]) { const d = clip(res?.content?.[0]?.text || res?.error?.message); return await failCmp(`fallback_copied${d ? `:${d}` : ""}`, `${lAt(1)} /compact`); }
    const newCid = isCmp ? "" : extractRelayCid(res);
    await (isCmp ? rc("sent") : callTool("record_relay", { [K_GID]: gid, [K_HCID]: newCid }).catch(() => {}));
    p[isCmp ? K_CS : K_HCID] = isCmp ? "sent" : newCid;
    if (!isInline) p.claimed = true;
    if (isInline) onInlineState?.(isCmp ? "compacted" : "sent", newCid);
    flash(lAt(isCmp ? 16 : 15), "ok");
  } catch (err: unknown) { await failCmp(`error:${clip((err as { message?: unknown } | null)?.message || err || "failed")}`, lAt(27)); }
  finally { onDone?.(); }
}

export function mountContextView(root: HTMLElement, host: ContextViewHost): ContextViewHandle {
  const doc = host.doc;
  const win = host.win ?? (typeof window === "undefined" ? undefined : window);
  const kit = createDomKit(doc);
  const { h, dv, sp, hd0, hdv, bt, mkB, sv, mkEmb } = kit;
  const { idTxt, mkId, relayNotes, relayBtns } = buildRelayHelpers(kit);
  const st = (fn: () => void, ms: number): TimerHandle => setTimeout(fn, ms);
  const ct = (i: TimerHandle | null | undefined): void => { if (i != null) clearTimeout(i); };
  const al = (v: string): Record<string, string> => ({ "aria-label": v });
  const subTxt = (n: number): string => (lang === "zh-CN" ? `${n} 个子代理` : `${n} subagent${n === 1 ? "" : "s"}`);
  const subRunTxt = (n: number): string => (lang === "zh-CN" ? `${n} 个子代理运行中` : `${n} subagent${n === 1 ? "" : "s"} running`);

  let lang: LangCode = "en";
  let snapshot: ContextSnapshotData | null = null;
  let errorText = "";
  let loadingInitial = true;
  let canCallTools = false;
  let canMessage = false;
  let ownerCid = "";
  let themePref: ThemePreference = "system";
  let currencyCode = "auto";
  let filterTab: FilterTab = "active";
  let allowAutoHandoff = true;
  let busyGrantId: string | null = null;
  let copiedId: string | null = null;
  let confirmSendId: string | null = null;
  let userSelectedId: string | null = null;
  let inspectorDismissed = false;
  let loadingKey = "";
  let subTrayRev = 0;
  let bnrPri = false;
  let attentionOnly = false;
  let settingsOpen = false;
  let settingsSaving = false;
  let settingsSig = "";
  let themeSeq = 0;
  let themeLocked = 0;
  let destroyed = false;
  let busyToken = 0;
  let copiedTimer: TimerHandle | null = null;
  let autoCmpTimer: TimerHandle | null = null;

  const openTrays = new Map<string, TrayTab>();
  const preloadedOvRev = new Map<string, string>();
  const inFlightHero = new Set<string>();
  const heroFailCounts = new Map<string, number>();
  const cTurns = new Map<string, TurnsPayload>();
  const cHot = new Map<string, HotspotsPayload>();
  const cDist = new Map<string, DistillPayload>();
  const cAdv = new Map<string, AdvicePayload>();
  const trayMap: Record<"turns" | "hotspots" | "advice", Map<string, unknown>> = { turns: cTurns, hotspots: cHot, advice: cAdv };
  const dsReqSeq: Record<"turns" | "hotspots" | "advice", Map<string, number>> = { turns: new Map(), hotspots: new Map(), advice: new Map() };
  const dsCommitSeq: Record<"turns" | "hotspots" | "advice", Map<string, number>> = { turns: new Map(), hotspots: new Map(), advice: new Map() };
  const attemptedGrants = new Set<string>();
  const rowNodes = new Map<string, RowEntry>();
  const pinNodes = new Map<string, RowEntry>();
  const subCaches = new WeakMap<HTMLElement, SubCache>();

  const pg = (): PendingGrant | undefined => snapshot?.pending_grant;
  const isZh = (): boolean => lang === "zh-CN";
  const lAt = (i: number): string => L(i, lang);
  const trS = (e: string): string => tr(e, lang);
  const cancelAutoCmp = (): void => { if (autoCmpTimer !== null) { ct(autoCmpTimer); autoCmpTimer = null; } };
  const patchId = (el: HTMLElement, cid: string | undefined, show: boolean, cmp = true): void => {
    if (!show || !cid) return hd(el, 1);
    hd(el, 0); el.dataset.i = cid; setCls(el, `id${copiedId === cid ? " ok" : ""}`); setTxt(el, idTxt(cid, lang, copiedId, cmp)); el.title = cid;
  };
  const mkDetails = (raw: string): HTMLDetailsElement => h("details", "edet", 0, h("summary", "", 0, lAt(36)), h("code", "", 0, raw));
  const mkSw = (lbl = ""): HTMLButtonElement => bt(`sw ${CM}${allowAutoHandoff ? " on" : ""}`, "aho", [sp("tk", sp("th")), sp("", lbl)], "", { role: "switch", "aria-checked": S(allowAutoHandoff), title: lAt(7) });
  const resolveInspectTarget = (): SessionItem | null => {
    if (userSelectedId) { const f = findSession(snapshot, userSelectedId); if (f) return f; }
    return inspectorDismissed ? null : getHero(snapshot);
  };
  const canDirectMsg = (it: SessionItem | null | undefined): boolean => !!(it && !it[K_IS] && canDirectCid(snapshot, canMessage, ownerCid, it.id, it[K_WS], it[K_WSS]));

  // Build stable view shell inside .cr-scope
  const bDt = sp("dt"), bTt = sp("b e"), bId = bt("id", "ci", ""), bBg = sp("cr-pill in"), bDs = bt("ib cr-x", "dis", "×", "", al(lAt(21))), bBd = hdv("c g4 t2"), bAc = hdv("cr-call-acts");
  const bnr = h("div", "cr-call in", { h: 1 }, dv("jb f", dv("r f", bDt, bTt, bId), dv("r k", bBg, bDs)), bBd, bAc);
  const uB: BannerState = [bnr, bDt, bTt, bId, bBg, bDs, bBd, bAc, ""];
  const uSet = hdv("cd");

  let uEmbBar: HTMLElement | null = null;
  let uEmbSw: HTMLButtonElement | null = null;
  let uEmbGear: HTMLButtonElement | null = null;
  if (host.embedded) {
    uEmbSw = mkSw(lAt(6));
    uEmbGear = mkB("", "cfg", [sv(14, ["M8 5a3 3 0 1 0 0 6 3 3 0 0 0 0-6Z", "M8 1.5v1.8M8 12.7v1.8M1.5 8h1.8M12.7 8h1.8"]), sp("", lAt(31))]);
    uEmbBar = dv("cr-emb-bar ct0", uEmbSw, uEmbGear);
  }

  let uThBtns: HTMLButtonElement[] = [];
  const tabs = FIDS.map((f, i) => bt("", "tab", "", f, { role: "tab", "aria-selected": S(i === 0) }));
  const seg = h("div", "cr-seg", { role: "tablist" }, ...tabs);
  const attM = sp(""), attB = bt("cr-link", "att", ""), att = h("p", "cr-att", { h: 1 }, attM, " · ", attB);
  const uF: FilterState = [seg, tabs, att, attM, attB];
  const mkG = (): [HTMLElement, HTMLElement, HTMLElement] => { const gh = h("h3", "cr-grp-hd", { h: 1 }), ls = dv("cr-list"); return [hdv("cr-grp", gh, ls), gh, ls]; };
  const [uPG, uPGh, uPLs] = mkG(), [uRG, uRGh, uLs] = mkG();
  const uCap = hdv("cf"); uRG.appendChild(uCap);
  const uRail = h("aside", "cr-rail", { "aria-label": trS("Sessions|会话") }, dv("cr-rail-hd", seg, att), uPG, uRG);

  const iDt = sp("dt"), iTt = h("h2", "cr-ih-tt"), iPill = sp("cr-pill ok"), iX = bt("ib cr-x", "cls", "✕", "", al(lAt(21))), iSub = h("p", "cr-ih-sub");
  const figV = sp("cr-fig-v"), figOf = sp("cr-fig-of"), figPct = sp("cr-fig-pct"), figRem = sp("cr-fig-rem");
  const gtF = h("i", "cr-gt-f"), tks = [sp("cr-tk warn"), sp("cr-tk cmp"), sp("cr-tk crit")];
  const gt = h("div", "cr-gt", { role: "progressbar", "aria-valuemin": 0, "aria-valuemax": 100, "aria-label": lAt(28) }, gtF, ...tks);
  const legend = h("p", "cr-legend"), diagSlot = dv("c g4"), errSlot = dv("c g4");
  const kpis: Array<[HTMLElement, HTMLElement, HTMLElement]> = [];
  const kpiDl = h("dl", "cr-kpi", 0, ...KPI_LABELS.map((lb) => {
    const dtEl = h("dt", "", 0, trS(lb)), v = h("dd"), s = h("dd", "sub");
    kpis.push([v, s, dtEl]);
    return h("div", "", 0, dtEl, v, s);
  }));
  const tabBtns = TABS.map((tb, i) => bt("", `t-${tb}`, trS(INSP_TAB_LABELS[i]), "", { role: "tab", "aria-selected": S(i === 0) }));
  const pane = h("div", "cr-pane", { role: "tabpanel" });
  const secInsp = h("section", "cr-insp", { "aria-label": trS("Session details|会话详情"), "data-tone": "ok" },
    h("header", "cr-ih", 0, iDt, iTt, iPill, iX, iSub),
    dv("cr-gauge", dv("cr-fig", figV, figOf, figPct, figRem), gt, legend, diagSlot, errSlot),
    kpiDl,
    h("div", "cr-seg cr-tabs ct0", { role: "tablist" }, ...tabBtns),
    pane
  );
  const uInsp: InspState = [secInsp, iDt, iTt, iPill, iSub, figV, figOf, figPct, figRem, gt, gtF, tks, legend, diagSlot, errSlot, kpis, tabBtns, pane, "", ""];
  const uMain = h("div", "cr-main", { "data-insp": "1" }, uRail, secInsp);
  const emP = dv(""), emB = mkB("s", "ref", lAt(20)), em = hdv("cd em", mkEmb(0, 1)[0], emP, emB);
  const uEm: EmptyState = [em, emP, emB];
  const scopeRoot = dv("cr-scope", uEmbBar, bnr, uSet, uMain, em);
  root.replaceChildren ? root.replaceChildren(scopeRoot) : setCh(root, [scopeRoot]);

  const flashMicro = (msg: string, tone: "ok" | "er" | "wn" = "ok"): void => {
    if (!msg) return;
    host.onMicroMsg?.(msg);
    if (host.embedded) host.notifyFlash?.(msg, tone);
  };
  const copyText = async (text: string, okMsg?: string): Promise<boolean> => {
    const ok = await host.copyText(text, okMsg);
    if (!ok) flashMicro(lAt(27), "er");
    else if (okMsg) host.onMicroMsg?.(okMsg);
    return ok;
  };
  const cpCompact = (cmd = "/compact"): Promise<boolean> => copyText(cmd, `${lAt(1)} /compact`);
  const copyCid = async (cid: string): Promise<void> => {
    if (await copyText(cid, `${lAt(1)} ID`)) {
      copiedId = cid; render();
      ct(copiedTimer);
      copiedTimer = st(() => { if (!destroyed && copiedId === cid) { copiedId = null; render(); } }, 1500);
    }
  };

  const renderHsRows = (hs: HotspotItem[], maxRows: number): HTMLElement[] => {
    const list = hs.slice(0, maxRows), mx = M.max(1, ...list.map((x) => num(x.delta_tokens)));
    return list.length ? list.map((x) => {
      const dl = num(x.delta_tokens), pct = M.max(8, rd((dl / mx) * 100));
      return h("div", "cr-li hs", { title: fmtK(x.context_after) }, sp("k", `#${num(x.turn)}`), sp("c", `s${num(x.step_idx)} · ${x.cause || "—"}`), sp("bar", h("i", "", { s: `width:${pct}%` })), sp("v", `+${fmtK(dl)}`));
    }) : [h("p", "t3 s", 0, trS("No records yet|暂无记录"))];
  };

  const renderTurnRows = (ts: TurnItem[], pk: boolean | undefined, maxRows: number, full: boolean): HTMLElement[] => {
    const list = ts.slice(0, maxRows);
    if (!list.length) return [h("p", "t3 s", 0, trS("No records yet|暂无记录"))];
    return list.map((t) => {
      const { is_checkpoint: ck, thinking_tokens: tk, response_tokens: rk, stream_tps: stp, e2e_tps: etp } = t;
      const hr = fx(t.cache_hit_rate), k = num(tk), r = num(rk), s0 = num(stp), e0 = num(etp), tt = fmtMs(t.ttft_ms);
      const money = fmtMoney(t.cost_usd, t.cost_cny, lang, snapshot, 2, pk, currencyCode);
      if (!full) {
        return h("div", "cr-li tn", 0,
          sp("k", `#${num(t.turn)} ${fmtClock(t.time_iso)}`),
          sp("c", `${fmtK(t[K_CT])} · ${hr}%`, t.is_cold_cache ? sp("cold", ` · ${trS("Miss|失配")}`) : ""),
          sp("v", `${tt} · ${money}`)
        );
      }
      const tkTxt = k > 0 ? (r > 0 ? ` · ${trS("T|思")}${rd((k / (k + r)) * 100)}%` : ` · ${trS("thinking|思考")} ${fmtK(k)}`) : "";
      const spdTxt = ck ? trS("Checkpoint|压缩点") : s0 > 0 ? `${tt} · ${fx(s0)}${e0 > 0 ? `/${fx(e0)}` : ""}` : tt;
      return h("div", "cr-li tn", 0,
        sp("k", `#${num(t.turn)}${ck ? "·C" : ""} ${fmtClock(t.time_iso)}`),
        sp("c", `${fmtK(t[K_CT])}${tkTxt} · ${hr}%`, t.is_cold_cache ? sp("cold", ` · ${coldKind(t, lang)}`) : ""),
        sp("v", `${spdTxt} · ${money}`)
      );
    });
  };

  const buildSubTray = (it: SessionItem): HTMLDivElement => {
    const cid = it.id, tab = openTrays.get(cid) || "overview", pk = it[K_PK];
    if (loadingKey === `${tab}:${cid}`) return dv("t2 s", lAt(0));
    if (tab === "overview") {
      const ts = cTurns.get(cid)?.turns || [], hs = cHot.get(cid)?.[K_HS] || [];
      const colL = dv("c g4", dv("cr-sec-hd", h("h3", "", 0, trS("Top Hotspots|高占比热点")), bt("cr-link", `t-${K_HS}`, trS("All →|全部 →"), cid)), ...renderHsRows(hs, 3));
      const colR = dv("c g4", dv("cr-sec-hd", h("h3", "", 0, trS("Recent Turns|近期轮次")), bt("cr-link", "t-turns", trS("Turns →|逐轮 →"), cid)), ...renderTurnRows(ts, pk, 3, false));
      return dv("cr-ov", colL, colR);
    }
    if (tab === "turns") {
      const d = cTurns.get(cid);
      if (!d?.turns?.length) return dv("t3 s", trS("No data|暂无数据"));
      const ts = d.turns, ch = ts.slice(0, 24).reverse(), mx = M.max(1, ...ch.map((t) => num(t[K_CT])));
      return dv("c g8",
        dv("jb s t3", sp("", `${ch.length}/${num(d.total_turns)} ${trS("turns|轮")}`)),
        dv("sk", ch.map((t) => h("span", `sr${t.is_checkpoint ? " in" : t.is_cold_cache ? " er" : ""}`, { s: `height:${M.max(12, rd((num(t[K_CT]) / mx) * 100))}%`, title: `#${num(t.turn)} · ${fmtK(t[K_CT])}` }))),
        dv("c", ...renderTurnRows(ts, pk, 10, true))
      );
    }
    if (tab === K_HS) {
      const d = cHot.get(cid);
      if (!d?.found) return dv("t3 s", d?.error || trS("No data|暂无数据"));
      const list = (d[K_HS] || []).slice(0, 5), rec = d.recommended_distill_range, spath = cDist.get(cid)?.[K_SN], busy = loadingKey === `distill:${cid}`;
      const lead = rec?.length === 2 ? (isZh() ? `建议精简第 ${rec[0]}–${rec[1]} 步` : `Recommended steps ${rec[0]}–${rec[1]}`) : "";
      return dv("c",
        ...renderHsRows(list, 5),
        spath ? h("p", "ok tc s", 0, "✓ ", h("code", "m", 0, spath)) : null,
        dv("cr-acts ct0",
          lead ? sp("lead", lead) : sp("lead", ""),
          mkB("s", "dst", busy ? lAt(0) : trS("Save digest|保存要点"), cid, { disabled: busy }),
          spath ? mkB("", "cdp", trS("Copy path|复制路径"), cid) : null
        )
      );
    }
    const d = cAdv.get(cid);
    if (!d?.found) return dv("t3 s", d?.reason || "—");
    const ok = !!d.gate_allowed, rs = num(it[K_RSC]), ds = loadingKey === `handoff:${cid}`, tg = getTriage(it, lang), dm = canDirectMsg(it), jc = !!it.just_compacted;
    const actionBtns: HTMLButtonElement[] = [
      mkB("", "cc", lAt(2)),
      ok ? mkB("s", "up", lAt(ds ? 0 : 22), cid, { disabled: ds }) : null,
      ok && canMessage && sameWs(snapshot?.[K_DW], it[K_WS], it[K_WSS]) ? mkB(pc0(ok && !bnrPri), "ul", lAt(12), cid, { disabled: ds }) : null,
      (it[K_SC] || tg.tier === "critical") && !jc && it[K_IS] ? mkB("s", "csr", trS("Copy handoff note|复制接续说明"), cid) : null,
      (it[K_SC] || tg.tier === "critical") && !jc && !it[K_IS] && dm ? (
        confirmSendId === cid ? mkB(pc0(!bnrPri), "yes", trS("Confirm|确认"), cid) : mkB(`s ${CM}`, "ask", trS("Remind|提醒"), cid)
      ) : null,
      (it[K_SC] || tg.tier === "critical") && !jc && !it[K_IS] && !dm ? mkB("", "crm", trS("Copy reminder|复制提醒"), cid) : null,
    ].filter((x): x is HTMLButtonElement => Boolean(x));
    return dv("c g6",
      h("p", `b ${ok ? "ok tc" : "wn tc"}`, 0, `${lAt(ok ? 4 : 3)} · ${subTxt(rs)}`),
      d.headline ? h("p", "wr", 0, d.headline) : null,
      ...(d.gate_reasons || []).map((r) => h("p", "t2 s wr", 0, `· ${r}`)),
      h("p", "t3 s", 0, `${thrs(it).map((v, i) => `${((num(v) || DEF_T[i]) / 1e3) | 0}k`).join("/")} · >=${num(d.break_even_turns)}${trS("t| 轮")}${d[K_PK] !== false ? ` · ${fmtMoney(d.compact_overhead_usd, d.compact_overhead_cny, lang, snapshot, 2, true, currencyCode)} / -${fmtMoney(d.per_turn_saving_usd, d.per_turn_saving_cny, lang, snapshot, 3, true, currencyCode)}/${trS("t|轮")}` : ""}`),
      dv("cr-acts ct0", dv("lead", mkSw(lAt(6))), ...actionBtns)
    );
  };

  const patchInspector = (it: SessionItem | null, cwN = 0, showCw = false): void => {
    if (!it) return hd(secInsp, 1);
    hd(secInsp, 0);
    const cid = it.id || "", lim = getLim(it, snapshot), ctx = num(it[K_LCT]), pct = clp((ctx / lim) * 100), cpct = fx(it.context_pct ?? pct, 1);
    const rem = num(it.remaining_context_tokens ?? M.max(0, lim - ctx)), pkVal = num(it.peak_context_tokens);
    const tg = getTriage(it, lang), ts = thrs(it), rs = num(it[K_RSC]), pk = it[K_PK], ckc = num(it.checkpoint_count);

    sa(secInsp, "data-tone", tg.tone);
    ar(secInsp, "label", trS("Session details|会话详情"));
    ar(gt, "label", lAt(28));
    setCls(iDt, `dt ${getLiveDot(it)}`);
    setTxt(iTt, it.title); iTt.title = `${it.title} (${cid})`;
    setCls(iPill, `cr-pill ${it.just_compacted ? "ok" : tg.tone}`);
    setTxt(iPill, tg.pill);

    const metaParts = [it.model_short || it.model_display || "", `${num(it.turns)} ${trS("turns|轮")}`, rs > 0 || it[K_SA]?.length ? subTxt(rs || num(it[K_SA]?.length)) : "", ckc ? `C×${ckc}` : ""].filter(Boolean).join(" · ");
    setCh(iSub, [
      metaParts ? sp("", metaParts) : null,
      showCw ? sp("wn", `${metaParts ? " · " : ""}${isZh() ? `并行 ${cwN}` : `${cwN} parallel`}`) : null,
      cid ? sp("", `${metaParts || showCw ? " · " : ""}`) : null,
      cid ? bt(`cr-id${copiedId === cid ? " ok tc" : ""}`, "ci", copiedId === cid ? lAt(1) : shortId(cid), cid, { title: cid }) : null,
    ]);

    setTxt(figV, fmtK(ctx)); setTxt(figOf, `/ ${fmtK(lim)}`); setTxt(figPct, `${cpct}%`);
    const remTxt = isZh() ? `剩余 ${fmtK(rem)}` : `${fmtK(rem)} left`;
    setTxt(figRem, pkVal > ctx ? `${trS("Peak|峰值")} ${fmtK(pkVal)} · ${remTxt}` : remTxt);
    ar(gt, "valuenow", rd(pct));
    gtF.style.width = `${fx(pct, 1)}%`;
    ts.forEach((n, i) => { tks[i].style.left = `${fx(M.min(100, (n / lim) * 100), 1)}%`; tks[i].title = `${(n / 1e3) | 0}k`; });
    setTxt(legend, `${trS("Warn|预警")} ${(ts[0] / 1e3) | 0}k · ${trS("Compact|建议压缩")} ${(ts[1] / 1e3) | 0}k · ${trS("Critical|临界")} ${(ts[2] / 1e3) | 0}k`);

    const dSig = S([lang, cid, tg.tier, tg.tone, tg.verdict, it.live_error, it.cross_model_compact]);
    if (dSig !== uInsp[19]) {
      uInsp[19] = dSig;
      if (tg.tier === "ok") setCh(diagSlot, [h("p", "cr-diag", 0, tg.verdict)]);
      else if (tg.tier === "warn") setCh(diagSlot, [dv("cr-call wn", h("p", "", 0, tg.verdict), mkB("s", `t-${K_HS}`, trS("Inspect hotspots|查看热点"), cid))]);
      else setCh(diagSlot, [dv(`cr-call ${tg.tone}`, h("p", "", 0, tg.verdict), mkB("p", "t-advice", trS("Prepare handoff|准备接续"), cid))]);
      const rawEm = S(it.live_error || "").trim(), xmod = it.cross_model_compact ? trS("Compacting with a different model can't reuse cache.|换模型压缩无法复用缓存。") : "";
      const rawEn = rawEm && isZh() && !/[\u4e00-\u9fff]/.test(rawEm), stepF = /^(A step failed\.|Step error)$/.test(rawEm);
      const errNodes: HTMLElement[] = [];
      if (rawEm) errNodes.push(dv("cr-call er", h("p", "", 0, stepF || rawEn ? trS("A step failed.|有一步执行失败。") : rawEm), rawEn && !stepF ? mkDetails(rawEm) : null));
      if (xmod) errNodes.push(dv("cr-call wn", h("p", "", 0, xmod)));
      setCh(errSlot, errNodes);
    }

    const m0 = (a: keyof SessionItem, b: keyof SessionItem): number => num(it[a]) || num(it[b]);
    const chr = clp(num(it.cache_hit_rate)), c = getCold(it), cN = num(it.cold_cache_count);
    const ttft = m0("latest_ttft_ms", "median_ttft_ms"), stps = m0("median_stream_tps", "latest_stream_tps"), etps = num(it.e2e_tps);
    const sp0 = stps > 0 ? (etps > 0 ? `${fx(stps)}/${fx(etps)}` : fx(stps)) : "", spd = sp0 ? `${sp0} tok/s` : "—";
    const cost = fmtMoney(it.cost_usd, it.cost_cny, lang, snapshot, 2, pk, currencyCode);
    const ls = num(it.last_loop_steps), loopSub = ls > 0 ? `${isZh() ? "本轮 " : "Turn "}${fmtMoney(it.last_loop_cost_usd, it.last_loop_cost_cny, lang, snapshot, 2, pk, currencyCode)} · ${ls}${trS(" step| 步")}${!isZh() && ls !== 1 ? "s" : ""}` : "—";
    const thk = num(it.total_thinking_tokens), outT = thk + num(it.total_response_tokens), tp = rd(num(it.thinking_share_pct ?? (outT > 0 ? (thk / outT) * 100 : 0)));

    KPI_LABELS.forEach((lb, i) => setTxt(kpis[i][2], trS(lb)));
    setTxt(kpis[0][0], `${fx(chr, 1)}%`);
    setTxt(kpis[0][1], cN ? `${cN}${trS(" miss| 次失配")}${!isZh() && cN !== 1 ? "es" : ""}` : `0${trS(" misses| 次失配")}`);
    setCls(kpis[0][1], `sub${cN && c.m > 0 ? " er" : ""}`);
    setTxt(kpis[1][0], spd); setTxt(kpis[1][1], `${trS("TTFT |首字 ")}${fmtMs(ttft)}`);
    setTxt(kpis[2][0], cost); setTxt(kpis[2][1], loopSub);
    setTxt(kpis[3][0], outT > 0 ? fmtK(outT) : "—"); setTxt(kpis[3][1], thk > 0 ? `${trS("Thinking |思考 ")}${tp}%` : "—");

    const cur = openTrays.get(cid) || "overview";
    tabBtns.forEach((b, i) => { b.dataset.i = cid; setTxt(b, trS(INSP_TAB_LABELS[i])); ar(b, "selected", S(cur === TABS[i])); });

    const ovSig = S([
      ctx, pkVal, it.cache_hit_rate, it.cold_cache_count, it.cost_usd, it.turns, tg.cmp, tg.tier,
      it[K_SC], it.just_compacted, it[K_IS], it[K_RSC],
      cTurns.get(cid)?.turns?.length ?? 0, cHot.get(cid)?.hotspots?.length ?? 0,
      cHot.get(cid)?.recommended_distill_range?.join("-") ?? "",
      cDist.get(cid)?.[K_SN] ?? "", cAdv.get(cid)?.found ?? "", cAdv.get(cid)?.gate_allowed ?? "", currencyCode,
    ]);
    const pSig = S([lang, cid, cur, loadingKey, subTrayRev, rs, allowAutoHandoff, canMessage, bnrPri, confirmSendId === cid, copiedId === cid, ovSig]);
    if (pSig !== uInsp[18]) { uInsp[18] = pSig; setCh(pane, [buildSubTray(it)]); }
  };

  const patchBannerSlot = (): void => {
    bnrPri = false;
    const g = !errorText && pg();
    if (!errorText && (!g || !sameWs(snapshot?.[K_DW], g[K_WS], g[K_WSS]))) return hd(bnr, 1);
    const setK = (k: string): void => { hd(bnr, 0); setCls(bnr, `cr-call ${k}`); ar(bDs, "label", lAt(21)); };
    if (errorText) {
      setK("er"); setCls(bDt, "dt err"); const mp = errTxt(errorText, lang); setTxt(bTt, mp); setCls(bBg, "cr-pill er"); setTxt(bBg, lAt(19)); bDs.dataset.i = ""; hd(bId, 1); hd(bAc, 1);
      const sig = `e:${lang}:${errorText}`;
      if (sig !== uB[8]) { uB[8] = sig; const sd = errorText !== mp; hd(bBd, !sd); setCh(bBd, sd ? [mkDetails(errorText)] : []); }
      return;
    }
    if (!g) return;
    const gid = g[K_GID] || "", nc = g[K_HCID] || "", cs = g[K_CS] || "", cid = g[K_CID], isCmp = g.kind === "compact";
    const busy = busyGrantId === gid, rs = num(g[K_RSC]), cDone = cs === "sent" || cs === "acp_compacted", done = !!(nc || cDone);
    const canN = !done && !busy && canCallTools && !!gid, canC = canN && !!g[K_CC] && canDirectCid(snapshot, canMessage, ownerCid, cid, g[K_WS], g[K_WSS]);
    bnrPri = canC || canN; setK(done ? "ok" : "in"); setCls(bDt, "dt run");
    setTxt(bTt, lAt(nc ? 15 : cDone ? 16 : isCmp ? 17 : 18)); patchId(bId, cid, !!cid, true);
    setCls(bBg, `cr-pill ${done ? "ok" : rs > 0 ? "in" : "ok"}`); setTxt(bBg, done ? lAt(39) : busy ? lAt(isCmp ? 10 : 5) : rs > 0 ? subRunTxt(rs) : lAt(4));
    bDs.dataset.i = gid;
    const sig = S([lang, gid, nc, cs, busy, rs, canC, canN, copiedId, g.preserve_points, g.resume_task]);
    if (sig !== uB[8]) { uB[8] = sig; const ls = relayNotes(g, lang, copiedId), bs = relayBtns(g, lang, false, canC, canN, gid); hd(bBd, !ls.length); setCh(bBd, ls); hd(bAc, !bs.length); setCh(bAc, bs); }
  };

  const mkSel = (k: string, opts: Array<[string | number, string]>, cur: string | number): HTMLSelectElement => {
    const s = h("select", "si", { "data-s": k }, ...opts.map(([v, t]) => h("option", "", { value: v }, t)));
    s.value = S(cur);
    return s;
  };
  const numI = (k: string, v: number, stp: number, mn: number, mx: number): HTMLInputElement =>
    h("input", "si", { "data-s": k, type: "number", step: stp, min: mn, max: mx, value: S(v) });
  const syncThemeUi = (): void => {
    if (!uThBtns.length) return;
    uThBtns.forEach((b, i) => { const on = themePref === THS[i]; cl(b, "on", on); ar(b, "checked", S(on)); sa(b, "tabindex", on ? 0 : -1); });
  };
  const patchSettingsDrawer = (): void => {
    hd(uSet, !settingsOpen);
    if (uEmbGear) { cl(uEmbGear, "on", settingsOpen); ar(uEmbGear, "expanded", S(settingsOpen)); }
    if (!settingsOpen) return;
    const u = snapshot?.[K_US] || {}, spath = snapshot?.settings_path || "", serr = snapshot?.settings_error || "";
    const { [K_TH]: _t, [K_LHT]: _l, ...uForm } = u;
    const sig = S([host.embedded, lang, settingsSaving, spath, serr, JSON.stringify(uForm), allowAutoHandoff, canCallTools]);
    if (sig === settingsSig) { syncThemeUi(); return; }
    settingsSig = sig;
    const fd = (lb: string, c: HTMLElement): HTMLLabelElement => h("label", "sf", 0, sp("s t2", trS(lb)), c);
    const dOpt = (v: number): [number, string] => [v, v < 0 ? trS("Paused|暂停") : v ? fmtDur(v, lang) : lAt(37)];
    const z = isZh();
    let themeBlock: HTMLElement | null = null;
    if (!host.embedded) {
      uThBtns = THS.map((th, i) => bt("", "thm", trS(["Follow Agy|跟随 Agy", "Light|浅色", "Dark|深色"][i]), th, { role: "radio", "aria-checked": S(themePref === th), tabindex: themePref === th ? 0 : -1 }));
      themeBlock = dv("sf", sp("s t2", trS("Theme|外观")), h("div", "cr-seg", { role: "radiogroup", "aria-label": trS("Theme|外观") }, ...uThBtns));
      syncThemeUi();
    } else uThBtns = [];

    const sels: Array<[string, string, Array<[string | number, string]>, string | number]> = host.embedded ? [
      [K_PI, "Refresh rate|刷新频率", [0, 2, 5, 10, 30].map(dOpt), num(u[K_PI])],
      [K_BP, "Background refresh|后台刷新", [0, 5, 15, 30, 60, -1].map(dOpt), u[K_BP] ?? 0],
    ] : [
      ["lang", "Language|语言", [["auto", lAt(37)], ["en", "English"], ["zh-CN", "简体中文"]], u.lang || "auto"],
      [K_CC2, "Currency|货币", [["auto", lAt(37)], ["USD", "USD $"], ["CNY", "CNY ¥"]], u[K_CC2] || "auto"],
      [K_PI, "Refresh rate|刷新频率", [0, 2, 5, 10, 30].map(dOpt), num(u[K_PI])],
      [K_BP, "Background refresh|后台刷新", [0, 5, 15, 30, 60, -1].map(dOpt), u[K_BP] ?? 0],
    ];
    setCh(uSet, [
      dv("jb", sp("wm", lAt(31)), bt("ib cr-x", "cfg", "×", "", al(lAt(21)))),
      serr ? dv("cr-call wn", h("p", "", 0, trS("settings.json has an error. Using your last good settings.|配置文件有误，暂时沿用上次的有效设置。"))) : null,
      themeBlock,
      dv("sgr", ...sels.map(([k, lb, o, c]) => fd(lb, mkSel(k, o, c))),
        fd("FX rate (1 USD)|汇率（1 USD）", numI(K_FX, u[K_FX] || 7.2, .01, .01, 1e3)),
        fd("Suggest /compact (K Tokens)|建议 /compact 阈值（万 Token）", numI(K_CTH, rd((u[K_CTH] || 36e4) / (z ? 1e4 : 1e3)), z ? 1 : 10, z ? 10 : 100, z ? 200 : 2e3))),
      h("label", "r", 0, h("input", "", { "data-s": K_AAH, type: "checkbox", ...((u[K_AAH] ?? allowAutoHandoff) ? { checked: 1 } : {}) }), sp("b", lAt(6)), sp("s t3", lAt(7))),
      dv("jb bt0 w", spath ? bt("id", "csp", spath, spath, { title: spath }) : sp(""), mkB("p", "svs", lAt(settingsSaving ? 33 : 32), "", { disabled: settingsSaving || !canCallTools })),
    ]);
  };

  const createRowEntry = (cid: string): RowEntry => {
    const dt = sp("dt"), tt = sp("cr-row-tt"), tok = sp("cr-row-tok"), meta = sp("cr-row-meta"), age = sp("cr-row-age"), gtFill = h("i"), gt = h("span", "cr-row-gt", { "aria-hidden": "true" }, gtFill);
    const row = h("div", "cr-row", { role: "button", tabindex: 0, "data-a": "row", "data-i": cid }, dt, tt, tok, meta, age);
    const subs = hdv("cr-subs"), subFoot = hdv("cr-sub-foot");
    return [dv("cr-item", row, subs, subFoot, gt), row, [dt, tt, tok, meta, age, gtFill, subFoot], subs];
  };

  const patchRowList = (box: HTMLElement, items: SessionItem[], map: Map<string, RowEntry>, activeId: string | null, showSubsTree: boolean, isGrid = false): void => {
    hd(box, !items.length);
    const seen = new Set<string>();
    items.forEach((it, i) => {
      const cid = it.id; seen.add(cid);
      let rec = map.get(cid); if (!rec) { rec = createRowEntry(cid); map.set(cid, rec); }
      const [itemEl, r, [dt, tt, tok, meta, age, gtFill, subFoot], subsEl] = rec;
      const lim = getLim(it, snapshot), ctx = num(it[K_LCT]), pct = clp(it.context_pct ?? (ctx / lim) * 100), tg = getTriage(it, lang), pb = getLivePhaseBadge(it, lang);
      sa(itemEl, "data-tone", tg.tone); sa(r, "data-tone", tg.tone); ar(r, "current", S(activeId === cid));
      setCls(dt, `dt ${getLiveDot(it)}`);
      setTxt(tt, it.is_subagent ? `${it.is_side_question ? `${lAt(30)} · ` : ""}${it.agent_name || it.title}` : it.title);
      tt.title = `${it.title} (${cid})`; setTxt(tok, fmtK(ctx)); gtFill.style.width = `${fx(pct, 1)}%`;

      const modelLbl = it.model_short || it.model_display || "", hasCache = num(it.turns) > 0 && it.cache_hit_rate != null;
      const cachePct = hasCache ? `${rd(clp(num(it.cache_hit_rate)))}%` : "", metaParts: HTMLElement[] = [];
      const addMeta = (cls: string, text: string): void => { if (text) metaParts.push(sp(cls, `${metaParts.length ? "· " : ""}${text}`)); };
      addMeta("cr-meta-m", modelLbl);
      addMeta("cr-meta-k", `${fx(pct, 1)}%`);
      if (hasCache) addMeta(tg.lowCache ? "wn cr-meta-k" : "cr-meta-k", tg.lowCache ? `${trS("Low cache|缓存偏低")} ${cachePct}` : `${trS("Cache|缓存")} ${cachePct}`);
      addMeta("cr-meta-k", fmtMoney(it.cost_usd, it.cost_cny, lang, snapshot, 2, it[K_PK], currencyCode));
      if (it.just_compacted) addMeta("cr-meta-k", trS("Compacted|已压缩"));
      if (pb) addMeta(pb.cls === "er" ? "er cr-meta-k" : "wn cr-meta-k", pb.text);
      setCh(meta, metaParts);
      setTxt(age, fmtAge(it.sidebar_sort_ts || it.effective_last_active_ts || it.last_active_ts, lang));

      let sc = subCaches.get(subsEl); if (!sc) { sc = { map: new Map(), more: null }; subCaches.set(subsEl, sc); }
      const actSubs = showSubsTree && !it.is_subagent ? (it[K_SA] || []).filter((x) => x.is_active) : [];
      hd(subsEl, isGrid || !actSubs.length); hd(subFoot, !isGrid || !actSubs.length);
      if (isGrid && actSubs.length) {
        const hasErr = actSubs.some((x) => x.live_status === "error"), waitN = actSubs.filter((x) => x.live_status === "waiting").length;
        const subPctOf = (x: SessionItem): number => clp(x.context_pct ?? (num(x[K_LCT]) / getLim(x, snapshot)) * 100);
        let topSub = actSubs[0], topPct = subPctOf(topSub), topTok = num(topSub[K_LCT]);
        for (const s of actSubs.slice(1)) { const p = subPctOf(s), tk = num(s[K_LCT]); if (p > topPct || (p === topPct && tk > topTok)) { topSub = s; topPct = p; topTok = tk; } }
        setCh(subFoot, [
          sp(`dt ${hasErr ? "err" : waitN > 0 ? "wait" : "run"}`), sp("k", subTxt(actSubs.length)),
          sp("t3", `· ${hasErr ? lAt(19) : waitN > 0 ? (isZh() ? `${waitN} 等待` : `${waitN} waiting`) : trS("Running|运行中")}`),
          topTok > 0 ? sp("m", `${fmtK(topTok)} · ${rd(topPct)}%`) : null,
        ]);
      }
      const activeEl = doc.activeElement as HTMLElement | null;
      const focusedSub = activeEl && subsEl.contains?.(activeEl) && activeEl.dataset?.a === "row" ? activeEl.dataset.i : undefined;
      const seenSub = new Set<string>(), shown = !isGrid ? actSubs.slice(0, 3) : [], extra = !isGrid ? actSubs.length - shown.length : 0;
      shown.forEach((sub, si) => {
        seenSub.add(sub.id);
        let sRec = sc!.map.get(sub.id);
        if (!sRec) {
          const sDt = sp("dt"), sTt = sp("cr-sub-tt"), sSt = sp("cr-sub-st"), sTok = sp("cr-sub-tok");
          sRec = [h("div", "cr-sub", { role: "button", tabindex: 0, "data-a": "row", "data-i": sub.id }, sDt, sTt, sSt, sTok), sDt, sTt, sSt, sTok];
          sc!.map.set(sub.id, sRec);
        }
        const [sRow, sDt, sTt, sSt, sTok] = sRec, spb = getLivePhaseBadge(sub, lang);
        ar(sRow, "current", S(activeId === sub.id)); setCls(sDt, `dt ${getLiveDot(sub)}`);
        setTxt(sTt, `${sub.is_side_question ? `${lAt(30)} · ` : ""}${sub.agent_name || sub.title}`);
        setCls(sSt, `cr-sub-st${spb?.cls === "er" ? " er" : spb?.cls === "wn" ? " wn" : ""}`);
        setTxt(sSt, spb ? spb.text : sub.is_active ? trS("Running|运行中") : trS("Idle|空闲"));
        setTxt(sTok, fmtK(sub[K_LCT]));
        if (subsEl.children[si] !== sRow) subsEl.insertBefore(sRow, subsEl.children[si] || null);
      });
      for (const [sid, sRec] of sc.map) if (!seenSub.has(sid)) { sRec[0].remove(); sc.map.delete(sid); }
      if (focusedSub && !seenSub.has(focusedSub)) r.focus?.();
      if (extra > 0) {
        const mTxt = isZh() ? `另外 ${extra} 个子代理` : `${extra} more subagent${extra === 1 ? "" : "s"}`;
        if (!sc.more) sc.more = bt("cr-link cr-sub-more", "tab", mTxt, "subs"); else setTxt(sc.more, mTxt);
        if (subsEl.children[shown.length] !== sc.more) subsEl.insertBefore(sc.more, subsEl.children[shown.length] || null);
      } else if (sc.more) { sc.more.remove(); sc.more = null; }
      if (box.children[i] !== itemEl) box.insertBefore(itemEl, box.children[i] || null);
    });
    for (const [k, rec] of map) if (!seen.has(k)) { rec[0].remove(); map.delete(k); }
  };

  function render(): void {
    if (destroyed) return;
    sa(scopeRoot, "data-can-msg", S(+canMessage));
    sa(scopeRoot, "data-ct", S(+canCallTools));
    if (uEmbSw) {
      cl(uEmbSw, "on", allowAutoHandoff);
      ar(uEmbSw, "checked", S(allowAutoHandoff));
      uEmbSw.title = lAt(7);
      const lbl = uEmbSw.lastElementChild;
      if (lbl) setTxt(lbl, lAt(6));
    }
    if (uEmbGear) {
      const spLbl = uEmbGear.lastElementChild;
      if (spLbl) setTxt(spLbl, lAt(31));
    }
    patchBannerSlot();
    patchSettingsDrawer();
    const snap = snapshot;
    if (!snap) {
      hd(uMain, 1); hd(em, 0);
      setTxt(emP, lAt(loadingInitial ? 0 : 24)); setTxt(emB, lAt(20)); hd(emB, loadingInitial);
      return;
    }
    hd(uMain, 0);
    const s = snap.summary || {}, mains = snap.sessions || [], isAct = filterTab === "active", showSubs = filterTab === "subs", isArch = filterTab === K_AR;
    const inspectTarget = isAct ? resolveInspectTarget() : (userSelectedId ? findSession(snapshot, userSelectedId) ?? null : null);
    const cwN = num(s.active_carbon_count);
    sa(uMain, "data-insp", inspectTarget ? "1" : "0");
    patchInspector(inspectTarget, cwN, !!(s.carbon_concurrency_warning && cwN >= 3));

    const pinItems: SessionItem[] = [], recItems: SessionItem[] = [], subItems: SessionItem[] = [];
    let arN = 0;
    for (const m of mains) {
      if (m[K_AR]) arN++;
      if (isAct) { if (!m[K_AR]) (m.pinned ? pinItems : recItems).push(m); }
      else if (showSubs) { if (!m[K_AR]) (m[K_SA] || []).forEach((x) => subItems.push(x)); }
      else if (m[K_AR]) recItems.push(m);
    }
    if (!isArch) (snap.orphan_subagents || []).forEach((x) => (showSubs ? subItems : recItems).push(x));

    ar(seg, "label", trS("Filter|筛选")); ar(uRail, "label", trS("Sessions|会话"));
    const subTot = s.total_subagent_count ?? num(s.shown_subagent_count) + num(s.history_subagents_hidden_count);
    const archTot = s.total_archived_count ?? (arN || s.archived_hidden_count);
    const cnts = [s.total_main_count ?? (arN ? mains.length - arN : s.shown_main_count), subTot, archTot];
    ["Sessions|会话", "Subagents|子代理", "Archived|已归档"].forEach((lb, i) => {
      const k = num(cnts[i]);
      ar(tabs[i], "selected", S(filterTab === FIDS[i]));
      setCh(tabs[i], [sp("", trS(lb)), k ? sp("n", ` ${k}`) : null]);
    });

    const baseList = showSubs ? subItems : [...pinItems, ...recItems];
    const attRows = baseList.filter((it) => getTriage(it, lang).needsAttention);
    if (!attRows.length && attentionOnly) attentionOnly = false;
    hd(att, !attRows.length);
    if (attRows.length) {
      setTxt(attM, isZh() ? `${attRows.length} 个会话需关注` : `${attRows.length} need attention`);
      setTxt(attB, attentionOnly ? trS("Show all|显示全部") : trS("Filter|仅看需关注"));
    }
    const fPin = attentionOnly ? pinItems.filter((it) => getTriage(it, lang).needsAttention) : pinItems;
    const fRec = attentionOnly ? (showSubs ? subItems : recItems).filter((it) => getTriage(it, lang).needsAttention) : (showSubs ? subItems : recItems);
    const activeId = inspectTarget?.id || null, isGrid = !inspectTarget, showPinGrp = isAct && fPin.length > 0, split = showPinGrp && fRec.length > 0;
    hd(uPG, !showPinGrp); hd(uPGh, !showPinGrp);
    if (showPinGrp) setCh(uPGh, [sp("", lAt(25)), sp("n", S(fPin.length))]);
    patchRowList(uPLs, showPinGrp ? fPin : [], pinNodes, activeId, isAct, isGrid);
    hd(uRG, !fRec.length); hd(uRGh, !split);
    if (split) setCh(uRGh, [sp("", lAt(26)), sp("n", S(fRec.length))]);
    patchRowList(uLs, fRec, rowNodes, activeId, isAct, isGrid);

    const capShown = showSubs ? num(s.shown_subagent_count) : isArch ? arN : 0, capTotal = num(showSubs ? subTot : isArch ? archTot : 0);
    hd(uCap, !(capTotal > capShown && capShown > 0));
    if (capTotal > capShown && capShown > 0) setTxt(uCap, isZh() ? `显示最近 ${capShown} 个，共 ${capTotal} 个` : `Showing latest ${capShown} of ${capTotal}`);

    const anyVisible = showPinGrp || fRec.length > 0;
    hd(em, anyVisible || !!inspectTarget);
    if (!em.hidden) { setTxt(emP, [lAt(24), trS("No subagents|暂无子代理"), trS("Nothing archived|暂无归档")][FIDS.indexOf(filterTab)]); setTxt(emB, lAt(20)); hd(emB, 0); }
  }

  async function executeDispatch(p: PendingGrant, claimMode: string, isCmp = false): Promise<void> {
    cancelAutoCmp();
    await dispatchGrantRelay({
      grant: p, claimMode, isInline: false, isCmp, lang, canMessage, canCallTools, ownerCid, snapshot,
      callTool: host.callTool, sendMessage: host.sendMessage, copyText, flash: flashMicro,
      onClaimed: (gid) => { busyGrantId = gid || "pending"; render(); },
      onDone: () => { busyGrantId = null; render(); },
    });
  }

  function maybeAutoRelay(p: PendingGrant | null | undefined): void {
    const mode = canAutoRelayGrant({ p, isInline: false, canMessage, canCallTools, hidden: host.isHidden(), snapshot, ownerCid, allowAutoHandoff, attemptedGrants });
    if (!mode || !p?.[K_GID]) return;
    const gid = p[K_GID], isCmp = mode === "auto_compact";
    attemptedGrants.add(gid);
    if (!isCmp) return void executeDispatch(p, mode, false);
    cancelAutoCmp();
    autoCmpTimer = st(() => {
      autoCmpTimer = null;
      const cur = pg();
      if (destroyed || !cur || cur[K_GID] !== gid || cur.claimed || cur[K_CS] || cur[K_HCID]) return;
      if (host.isHidden()) { attemptedGrants.delete(gid); return; }
      void executeDispatch(cur, mode, true);
    }, 2000);
  }

  const withBusy = async (key: string, fn: () => Promise<void>): Promise<void> => {
    if (!canCallTools) return;
    const token = ++busyToken; loadingKey = key; render();
    try { await fn(); } catch { flashMicro(lAt(27), "er"); } finally { if (!destroyed && token === busyToken) { loadingKey = ""; render(); } }
  };
  const nextDsSeq = (ds: "turns" | "hotspots" | "advice", cid: string): number => { const n = (dsReqSeq[ds].get(cid) ?? 0) + 1; dsReqSeq[ds].set(cid, n); return n; };
  const isResErr = (res: ContextToolResult | null | undefined): boolean => !res || !!res[K_ERR] || !res[K_SC2];
  const errFromRes = (res: ContextToolResult | null | undefined): string =>
    (res?.[K_SC2] as { error?: string } | undefined)?.error || res?.content?.[0]?.text || lAt(27);
  const commitDs = (ds: "turns" | "hotspots" | "advice", cid: string, seq: number, res: ContextToolResult | null | undefined): boolean => {
    if (isResErr(res) || seq <= (dsCommitSeq[ds].get(cid) ?? 0)) return false;
    dsCommitSeq[ds].set(cid, seq); trayMap[ds].set(cid, res![K_SC2]); return true;
  };
  const fetchOverviewDatasets = async (cid: string, background = false): Promise<{ changed: boolean; failed: boolean }> => {
    const callOpts = background ? { background: true } : undefined;
    const tSeq = nextDsSeq("turns", cid);
    let tRes: ContextToolResult | null = null, hRes: ContextToolResult | null = null;
    try { tRes = await host.callTool("turns", { [K_CID]: cid, limit: 24 }, callOpts); } catch {}
    const tChanged = commitDs("turns", cid, tSeq, tRes);
    if (destroyed) return { changed: tChanged, failed: false };
    const hSeq = nextDsSeq(K_HS, cid);
    try { hRes = await host.callTool(K_HS, { [K_CID]: cid, mode: K_HS, top_k: 5 }, callOpts); } catch {}
    const hChanged = commitDs(K_HS, cid, hSeq, hRes);
    return { changed: tChanged || hChanged, failed: (isResErr(tRes) && tSeq === dsReqSeq.turns.get(cid)) || (isResErr(hRes) && hSeq === dsReqSeq[K_HS].get(cid)) };
  };
  const preloadHero = (): void => {
    if (destroyed || !canCallTools) return;
    const target = resolveInspectTarget();
    const cid = target?.id;
    if (!cid || inFlightHero.has(cid)) return;
    const rev = `${num(target.turns)}:${num(target[K_LCT])}`;
    if (preloadedOvRev.get(cid) === rev) return;
    if ((heroFailCounts.get(cid) ?? 0) >= 3) return;
    inFlightHero.add(cid);
    void fetchOverviewDatasets(cid, true).then(({ changed, failed }) => {
      inFlightHero.delete(cid);
      if (destroyed) return;
      if (!failed) { preloadedOvRev.set(cid, rev); heroFailCounts.delete(cid); }
      else { heroFailCounts.set(cid, (heroFailCounts.get(cid) ?? 0) + 1); }
      if (changed) { subTrayRev += 1; render(); }
    }).catch(() => {
      inFlightHero.delete(cid);
      if (!destroyed) heroFailCounts.set(cid, (heroFailCounts.get(cid) ?? 0) + 1);
    });
  };
  const loadTrayData = (cid: string, tab: TrayTab): Promise<void> | void => {
    if (tab === "overview") return withBusy(`overview:${cid}`, async () => {
      const { changed, failed } = await fetchOverviewDatasets(cid);
      if (changed) subTrayRev += 1;
      if (failed) flashMicro(lAt(27), "er");
    });
    const cfg: Record<"turns" | "hotspots" | "advice", [ContextLogicalTool, Record<string, unknown>]> = {
      turns: ["turns", { limit: 24 }], [K_HS]: [K_HS, { mode: K_HS, top_k: 5 }], advice: ["prepare_handoff", { estimated_remaining_turns: 12 }],
    };
    const [m, a] = cfg[tab];
    return withBusy(`${tab}:${cid}`, async () => {
      const seq = nextDsSeq(tab, cid);
      let res: ContextToolResult | null = null;
      try { res = await host.callTool(m, { [K_CID]: cid, ...a }); } catch {}
      if (commitDs(tab, cid, seq, res)) subTrayRev += 1;
      else if (isResErr(res) && seq === dsReqSeq[tab].get(cid)) flashMicro(errFromRes(res), "er");
    });
  };
  const openTray = (cid: string, tab: TrayTab): Promise<void> | void => { openTrays.set(cid, tab); render(); return loadTrayData(cid, tab); };
  const runDistill = (cid: string): Promise<void> | "" => cid && withBusy(`distill:${cid}`, async () => {
    const rec = cHot.get(cid)?.recommended_distill_range;
    const res = await host.callTool("distill_slice", { [K_CID]: cid, ...(rec?.length === 2 ? { start_step: rec[0], end_step: rec[1] } : {}) });
    const sc = res?.[K_SC2] as DistillPayload | undefined;
    if (!res?.[K_ERR] && sc?.[K_SN]) { cDist.set(cid, sc); subTrayRev += 1; flashMicro(lAt(34), "ok"); } else flashMicro(sc?.error || res?.content?.[0]?.text || lAt(27), "er");
  });
  const prepareOrLaunch = (cid: string, launchNow: boolean): Promise<void> | "" => cid && withBusy(`handoff:${cid}`, async () => {
    const sn = cDist.get(cid)?.[K_SN];
    const sc = (await host.callTool("create_handoff", { kind: launchNow ? "handoff" : "compact", [K_CID]: cid, auto_fire: false, estimated_remaining_turns: 12, ...(sn ? { scratch_note_path: sn } : {}) }))?.[K_SC2] as CreateHandoffPayload | undefined;
    if (!sc || sc.blocked || sc.mode === "handoff_blocked") return flashMicro(sc?.reasons?.[0] || lAt(13), "wn");
    if (snapshot) snapshot.pending_grant = sc;
    subTrayRev += 1;
    if (launchNow) { loadingKey = ""; await executeDispatch(sc, "manual_handoff", false); } else await cpCompact(sc[K_CC]);
  });
  const toggleAutoHandoff = async (): Promise<void> => {
    const prev = allowAutoHandoff, next = !prev;
    allowAutoHandoff = next; if (!next) cancelAutoCmp(); render(); if (!canCallTools) return;
    try {
      const res = await host.callTool(K_SP, { [K_AAH]: next }), v = (res?.[K_SC2] as SetPrefsPayload | undefined)?.settings?.[K_AAH];
      if (res?.[K_ERR] || typeof v !== "boolean") throw new Error(res?.content?.[0]?.text || lAt(27));
      allowAutoHandoff = v; flashMicro(trS(v ? "✓ On|✓ 已开启" : "✓ Off|✓ 已关闭"), "ok");
      const curPg = pg(); if (v && curPg) { curPg[K_AAH] = true; maybeAutoRelay(curPg); }
      render();
    } catch (e: unknown) { allowAutoHandoff = prev; flashMicro((e as { message?: string } | null)?.message || lAt(27), "er"); render(); }
  };
  const saveSettings = async (): Promise<void> => {
    if (!canCallTools || settingsSaving) return;
    const val = (k: string): string => (uSet.querySelector<HTMLInputElement | HTMLSelectElement>(`[data-s="${k}"]`)?.value || "").trim();
    const p: Record<string, unknown> = {
      [K_FX]: num(val(K_FX)), [K_PI]: num(val(K_PI)), [K_BP]: Number(val(K_BP)),
      [K_AAH]: !!uSet.querySelector<HTMLInputElement>(`[data-s="${K_AAH}"]`)?.checked,
      [K_CTH]: rd(num(val(K_CTH)) * (isZh() ? 1e4 : 1e3)),
    };
    if (!host.embedded) { p.lang = val("lang"); p[K_CC2] = val(K_CC2); }
    settingsSaving = true; settingsSig = ""; render();
    try {
      const res = await host.callTool(K_SP, p), sc = res?.[K_SC2] as SetPrefsPayload | undefined;
      if (res?.[K_ERR] || !sc?.[K_US]) throw new Error(res?.content?.[0]?.text || lAt(35));
      if (snapshot) Object.assign(snapshot, sc);
      allowAutoHandoff = !!sc[K_US][K_AAH];
      settingsOpen = false;
      host.onSettingsToggle?.(false);
      host.onPrefsSaved?.(sc);
      flashMicro(lAt(34), "ok");
      void host.requestRefresh(true);
    } catch (e: unknown) { flashMicro((e as { message?: string } | null)?.message || lAt(35), "er"); }
    finally { settingsSaving = false; settingsSig = ""; render(); }
  };
  const setFilterTab = (next: FilterTab, focus = false): void => {
    if (filterTab === next) return;
    filterTab = next; render();
    if (focus) scopeRoot.querySelector<HTMLElement>(`[data-a="tab"][data-i="${next}"]`)?.focus();
    host.onFilterChange?.(next);
    void host.requestRefresh(true);
  };
  const buildReminder = (it: SessionItem): string => `${lAt(28)} "${it.title}" ${fmtK(it[K_LCT])}/${fmtK(getLim(it, snapshot))} (>${((num(it[K_RCT]) || 31e4) / 1e3) | 0}k); ${trS("Context nearly full — wrap up or run /compact.|上下文接近上限，请收尾或执行 /compact。")}`;

  const ACT: Record<string, (id: string, ev: MouseEvent) => unknown> = {
    ci: (id, ev) => { ev.preventDefault(); return copyCid(id); },
    ref: () => void host.requestRefresh(true),
    cfg: () => { settingsOpen = !settingsOpen; settingsSig = ""; host.onSettingsToggle?.(settingsOpen); render(); },
    cls: () => { inspectorDismissed = true; userSelectedId = null; render(); },
    thm: (id) => {
      const next = parseTheme(id);
      const revert = (): void => { themePref = parseTheme(snapshot?.[K_US]?.[K_TH]); host.onThemeChange?.(themePref); syncThemeUi(); flashMicro(lAt(35), "er"); };
      themePref = next; host.onThemeChange?.(next); syncThemeUi();
      if (!canCallTools) return;
      const g = ++themeSeq; themeLocked = g;
      void host.callTool(K_SP, { [K_TH]: next }).then((r) => {
        const sc = r?.[K_SC2] as SetPrefsPayload | undefined;
        if (r?.[K_ERR] || !sc?.[K_US]) { if (themeSeq === g) revert(); return; }
        if (snapshot) { const curUs = snapshot[K_US] || (snapshot[K_US] = {}); curUs[K_TH] = sc[K_US][K_TH] ?? next; }
      }).catch(() => { if (themeSeq === g) revert(); }).finally(() => { if (themeLocked === g) themeLocked = 0; });
    },
    att: () => { attentionOnly = !attentionOnly; render(); },
    svs: saveSettings, csp: (p) => p && copyText(p, lAt(1)), tab: (id) => id && setFilterTab(id as FilterTab), aho: toggleAutoHandoff,
    row: (id) => {
      if (!id) return;
      userSelectedId = id; inspectorDismissed = false;
      if (!openTrays.has(id)) openTrays.set(id, "overview");
      render();
      if (win && win.innerWidth < 960) {
        const rm = typeof win.matchMedia === "function" && win.matchMedia("(prefers-reduced-motion:reduce)")?.matches;
        secInsp.scrollIntoView?.({ block: "start", behavior: rm ? "auto" : "smooth" });
      }
      preloadHero();
    },
    dst: runDistill, cdp: (id) => ACT.csp(cDist.get(id)?.[K_SN] || "", {} as MouseEvent),
    up: (id) => prepareOrLaunch(id, false), ul: (id) => prepareOrLaunch(id, true),
    dis: (id) => {
      if (!id) { errorText = ""; host.onClearError?.(); return render(); }
      cancelAutoCmp();
      if (snapshot && pg()?.[K_GID] === id) { delete snapshot.pending_grant; render(); }
      if (canCallTools) void host.callTool("dismiss_grant", { [K_GID]: id }).catch(() => {});
    },
    ask: (id) => { confirmSendId = id || null; render(); },
  };

  const onClick = async (ev: Event): Promise<void> => {
    const el = (ev.target as Element | null)?.closest?.<HTMLElement>("[data-a]");
    if (!el || !scopeRoot.contains(el)) return;
    ev.stopPropagation();
    const { a = "", i: id = "" } = el.dataset;
    if (a.startsWith("t-") && id) return void openTray(id, a.slice(2) as TrayTab);
    if (ACT[a]) return void ACT[a](id, ev as MouseEvent);
    if (/^c[cp]?c$/.test(a)) { const m = a === "cc" ? "/compact" : pg()?.[K_CC]; return void (m && cpCompact(m)); }
    if (/^[cr][01]$/.test(a)) { const isCmp = a[0] === "c", g = pg(); return void (g && executeDispatch(g, isCmp ? "manual_compact" : "manual_handoff", isCmp)); }
    const it = findSession(snapshot, id); if (!it) return;
    if (a === "crm") void copyText(buildReminder(it), lAt(8));
    else if (a === "csr") void copyText(`${lAt(it.is_side_question ? 30 : 29)} ${it.agent_name || it.title} (${id}) ${fmtK(it[K_LCT])}: ${trS("Context nearly full — start a new chat with handoff note.|上下文接近上限，请携带接续说明开启新会话。")}`, lAt(1));
    else if (a === "yes" && !it[K_IS]) {
      confirmSendId = null; const msg = buildReminder(it);
      if (canDirectMsg(it) && host.sendMessage) try { if (!(await host.sendMessage(msg))?.[K_ERR]) return flashMicro(trS("✓ Sent|✓ 已发送"), "ok"); } catch {}
      await copyText(msg, lAt(8)); render();
    }
  };
  const onKeyDown = (ev: Event): void => {
    const kev = ev as KeyboardEvent;
    if (kev.key === "Escape") {
      if (settingsOpen) { settingsOpen = false; host.onSettingsToggle?.(false); render(); return; }
      if (confirmSendId || userSelectedId || !inspectorDismissed) { confirmSendId = userSelectedId = null; inspectorDismissed = true; render(); }
      return;
    }
    const el = (kev.target as Element | null)?.closest?.<HTMLElement>("[data-a]"); if (!el) return;
    if (/^(Enter| )$/.test(kev.key) && el.dataset.a === "row") { kev.preventDefault(); ACT.row(el.dataset.i || "", {} as MouseEvent); }
    else if (/^Arrow(Left|Right)$/.test(kev.key) && el.dataset.a === "tab") { kev.preventDefault(); setFilterTab(FIDS[(FIDS.indexOf(filterTab) + (kev.key === "ArrowRight" ? 1 : 2)) % 3], true); }
    else if (/^Arrow(Left|Right|Up|Down)$/.test(kev.key) && el.dataset.a === "thm") {
      kev.preventDefault();
      const idx = M.max(0, THS.indexOf(parseTheme(el.dataset.i))), nIdx = (idx + (/^Arrow(Right|Down)$/.test(kev.key) ? 1 : 2)) % 3;
      ACT.thm(THS[nIdx], {} as MouseEvent); uThBtns[nIdx]?.focus?.();
    }
  };
  scopeRoot.addEventListener("click", onClick);
  scopeRoot.addEventListener("keydown", onKeyDown);

  return {
    update(state: ContextViewState) {
      if (destroyed) return;
      lang = state.lang;
      canCallTools = state.canCallTools;
      canMessage = state.canMessage;
      ownerCid = state.ownerCid ?? "";
      errorText = state.childError ?? "";
      loadingInitial = state.loadingInitial ?? !state.snapshot;
      if (state.currencyCode !== undefined) currencyCode = state.currencyCode;
      if (!themeLocked && state.themePref) themePref = state.themePref;
      if (state.snapshot && !state.snapshot.unchanged) {
        snapshot = state.snapshot;
        heroFailCounts.clear();
        if (typeof snapshot.settings?.[K_AAH] === "boolean") allowAutoHandoff = snapshot.settings[K_AAH];
        if (!themeLocked && snapshot[K_US]?.[K_TH]) themePref = parseTheme(snapshot[K_US][K_TH]);
        maybeAutoRelay(snapshot.pending_grant);
      } else if (state.snapshot === null) {
        snapshot = null;
      }
      render();
      preloadHero();
    },
    getSnapshotArgs: () => ({ limit: filterTab === K_AR ? 50 : 25, show_history: filterTab === "subs", include_archived: filterTab === K_AR }),
    toggleSettings: () => { settingsOpen = !settingsOpen; settingsSig = ""; host.onSettingsToggle?.(settingsOpen); render(); },
    closeTransient: () => {
      if (settingsOpen) { settingsOpen = false; host.onSettingsToggle?.(false); render(); return true; }
      if (confirmSendId || userSelectedId || !inspectorDismissed) { confirmSendId = userSelectedId = null; inspectorDismissed = true; render(); return true; }
      return false;
    },
    kickRelay: () => { if (pg()) maybeAutoRelay(pg()); },
    preloadHero,
    destroy() {
      if (destroyed) return;
      destroyed = true;
      cancelAutoCmp(); ct(copiedTimer);
      scopeRoot.removeEventListener("click", onClick);
      scopeRoot.removeEventListener("keydown", onKeyDown);
      rowNodes.clear(); pinNodes.clear();
      root.replaceChildren ? root.replaceChildren() : setCh(root, []);
    },
  };
}
