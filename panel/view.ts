import {
  App,
  type HostContext,
  type ThemePreference,
  type ToolCallOptions,
  type ToolCallResult,
} from "./kit/bridge.ts";

interface ColdBreakdown {
  turn_start_cold?: number;
  mid_loop_cold?: number;
  post_compact_cold?: number;
}

interface MidLoopBreakdown {
  slow_turn_self_expiry?: number;
  replica_spillover?: number;
  model_switch_cold?: number;
}

interface SessionItem {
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

interface PendingGrant {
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

interface SummaryData {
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

interface UiSettings {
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

interface SnapshotData {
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

interface TurnItem {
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

interface TurnsPayload {
  total_turns?: number;
  turns?: TurnItem[];
}

interface HotspotItem {
  turn?: number;
  step_idx?: number;
  delta_tokens?: number;
  context_after?: number;
  cause?: string;
}

interface HotspotsPayload {
  found?: boolean;
  error?: string;
  recommended_distill_range?: [number, number] | number[];
  hotspots?: HotspotItem[];
}

interface AdvicePayload {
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

interface DistillPayload {
  saved_note_path?: string;
  error?: string;
}

interface ClaimGrantPayload {
  claimed?: boolean;
  reason?: string;
  handoff_conversation_id?: string;
}

interface CreateHandoffPayload extends PendingGrant {
  blocked?: boolean;
  mode?: string;
  reasons?: string[];
}

interface SetPrefsPayload {
  settings?: UiSettings;
  ui_settings?: UiSettings;
}

interface UiMessageResponse {
  isError?: boolean;
  content?: Array<{ text?: string }>;
  error?: { message?: string };
  _meta?: { [key: string]: unknown };
}

type TrayTab = "overview" | "hotspots" | "turns" | "advice";
type FilterTab = "active" | "subs" | "archived";
type LevelTone = "ok" | "wn" | "er";
type SafeLevel = "ok" | "warn" | "critical";
type TimerHandle = ReturnType<typeof setTimeout>;
type BootWindow = Window & { __CONTEXT_RADAR_BOOT__?: SnapshotData | null };

interface DomChildArray extends Array<DomChild> {}
type DomChild = Node | string | number | boolean | null | undefined | DomChildArray;
type AttrMap = Record<string, string | number | boolean | null | undefined> | 0 | null | undefined;

type RowEntry = [HTMLElement, HTMLElement, HTMLElement[], HTMLElement];
type SubEntry = [HTMLElement, HTMLElement, HTMLElement, HTMLElement, HTMLElement];
type SubCache = { map: Map<string, SubEntry>; more: HTMLButtonElement | null };
type BannerState = [HTMLElement, HTMLElement, HTMLElement, HTMLElement, HTMLElement, HTMLElement, HTMLElement, HTMLElement, string];
type InspState = [
  HTMLElement, // 0 section.cr-insp
  HTMLElement, // 1 dt
  HTMLElement, // 2 h2.cr-ih-tt
  HTMLElement, // 3 pill
  HTMLElement, // 4 sub meta line
  HTMLElement, // 5 figV
  HTMLElement, // 6 figOf
  HTMLElement, // 7 figPct
  HTMLElement, // 8 figRem
  HTMLElement, // 9 gt
  HTMLElement, // 10 gtFill
  HTMLElement[], // 11 ticks
  HTMLElement, // 12 legend
  HTMLElement, // 13 diag/call slot
  HTMLElement, // 14 err slot
  Array<[HTMLElement, HTMLElement, HTMLElement]>, // 15 kpis [v, sub, dt]
  HTMLElement[], // 16 tab buttons
  HTMLElement, // 17 tabpanel pane
  string, // 18 pane sig
  string, // 19 diag sig
];
type FilterState = [HTMLElement, HTMLElement[], HTMLElement, HTMLElement, HTMLButtonElement];
type EmptyState = [HTMLElement, HTMLElement, HTMLElement];

const D = document, DE = D.documentElement, M = Math;
const st = (fn: (...a: unknown[]) => void, ms?: number): TimerHandle => setTimeout(fn, ms);
const ct = (i: TimerHandle | null | undefined): void => { if (i != null) clearTimeout(i); };
const now = Date.now, S = String;
const onD = <K extends keyof DocumentEventMap>(e: K, f: (ev: DocumentEventMap[K]) => void, o?: AddEventListenerOptions): void => D.addEventListener(e, f, o);
const bridge = App({ name: "context-radar-mcp", version: "1.0.0" }, {}, { autoResize: true });
const boot = typeof window < "u" ? (window as BootWindow).__CONTEXT_RADAR_BOOT__ ?? null : null;
const NS = DE.namespaceURI?.replace("1999/xhtml", "2000/svg") || "";

// Shared DOM builder: pure createElement / textContent only
const rd = M.round, fl = M.floor;
const h = <K extends keyof HTMLElementTagNameMap>(t: K, c?: string, a?: AttrMap, ...ch: DomChild[]): HTMLElementTagNameMap[K] => {
  const n = D.createElement(t);
  if (c) n.className = c;
  if (a) for (const k in a) {
    const v = a[k]; if (v == null || v === false) continue;
    k === "h" ? (n.hidden = true) : k === "s" ? (n.style.cssText = S(v)) : (n.setAttribute(k, v === true ? "" : S(v)), k[4] === "-" && k[0] === "d" && n.dataset && (n.dataset[k.slice(5)] = S(v)));
  }
  const add = (x: DomChild): void => { if (x != null && x !== false) Array.isArray(x) ? x.forEach(add) : n.appendChild(typeof x === "object" ? x : D.createTextNode(S(x))); };
  add(ch); return n;
};
const dv = (c: string, ...x: DomChild[]): HTMLDivElement => h("div", c, 0, ...x);
const sp = (c: string, ...x: DomChild[]): HTMLSpanElement => h("span", c, 0, ...x);
const hd0 = <K extends keyof HTMLElementTagNameMap>(t: K, c: string, ...x: DomChild[]): HTMLElementTagNameMap[K] => h(t, c, { h: 1 }, ...x);
const hdv = (c = "", ...x: DomChild[]): HTMLDivElement => hd0("div", c, ...x);
const al = (v: string): Record<string, string> => ({ "aria-label": v });
const bt = (c: string, a: string, tx: DomChild, id?: string, ex?: Record<string, string | number | boolean | null | undefined>): HTMLButtonElement => h("button", c, { "data-a": a, ...(id ? { "data-i": id } : {}), ...ex }, tx);
const setCh = (e: HTMLElement, a: Array<Node | null | undefined | false>): void => { while (e.firstChild) e.firstChild.remove(); a.forEach((n) => n && e.appendChild(n)); };
const sv = (z: number, ps: string[], c0?: boolean | number): SVGSVGElement => {
  const mk = (t: string, a: Record<string, string | number>): SVGElement => { const n = D.createElementNS(NS, t) as SVGElement; for (const k in a) n.setAttribute(k, S(a[k])); return n; };
  const s = mk("svg", { width: z, height: z, viewBox: "0 0 16 16", fill: "none", stroke: "currentColor", "stroke-width": 1.5, "stroke-linecap": "round", "aria-hidden": 1 }) as SVGSVGElement;
  ps.forEach((d, i) => s.appendChild(mk("path", c0 && i === 1 ? { d, opacity: .55 } : { d })));
  if (c0) s.appendChild(mk("circle", { cx: 8, cy: 8, r: 1, fill: "currentColor", stroke: "none" }));
  return s;
};
const mkEmb = (dc?: string | 0, big?: boolean | number): [HTMLSpanElement, HTMLSpanElement] => { const d = sp(`dt ${dc || "idle"}`); return [h("span", "eb", big ? { s: "width:32px;height:32px;border-radius:8px" } : 0, sv(big ? 18 : 14, ["M3.2 12.8A6.5 6.5 0 1 1 13.4 4.4", "M5.6 10.4A3.4 3.4 0 1 1 10.8 5.9", "M8 8l4.4-4.4"], 1), d), d]; };

const I18N = `Loading…|正在加载…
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

const K_SN0 = "snapshot", K_SP = "set_prefs", K_ERR = "isError", K_DIG = "digest", K_SM = "server_ms", K_HP = "handoff_prompt", K_RC = "record_compact", K_HS = "hotspots", K_MLC = "mid_loop_cold", K_PCC = "post_compact_cold";
const ls0 = (v?: string): string | null | undefined => { try { if (v) localStorage.setItem("cr_lang", v); else return localStorage.getItem("cr_lang"); } catch {} return undefined; };
const parseLoc = (r: unknown): string => { const s = S(r || "").trim().toLowerCase(); return !s || s === "auto" ? "" : s.startsWith("zh") ? "zh-CN" : "en"; };
const p0 = ls0(), pLang = p0 === "en" || p0 === "zh-CN" ? p0 : "";
let langLocked = !!(pLang || boot?.settings?.lang), lang = pLang || parseLoc(boot?.settings?.lang) || parseLoc(typeof navigator < "u" ? navigator.language : "") || parseLoc(boot?.lang) || "en";
DE.lang = lang;

const isZh = (): boolean => lang === "zh-CN", L = (i: number): string => I18N[i][+isZh()], tr = (e: string): string => e.split("|")[+isZh()];
const subTxt = (n: number): string => (isZh() ? `${n} 个子代理` : `${n} subagent${n === 1 ? "" : "s"}`);
const subRunTxt = (n: number): string => (isZh() ? `${n} 个子代理运行中` : `${n} subagent${n === 1 ? "" : "s"} running`);

const CM = "cr-cap-msg", HC = "handoff_card", HB = "handoff_blocked", DB = "dashboard", AG_M = "com.google.antigravity/message";
const K_CID = "conversation_id", K_HCID = "handoff_conversation_id", K_AAH = "allow_auto_handoff", K_RSC = ["running", "subagent", "count"].join("_") as "running_subagent_count", K_LCT = "latest_context_tokens";
const K_CC = "compact_command", K_CS = "compact_status", K_SC = "suggest_compact", K_IS = "is_subagent";
const K_SC2 = "structuredContent", K_GID = "grant_id", K_SN = "saved_note_path", K_SA = "subagents", K_AR = "archived";
const K_WS = "workspace", K_WSS = "workspaces", K_CT = "context_tokens", K_RCT = "recommend_compact_tokens";
const K_ST = "settings", K_US = "ui_settings", K_ACT = "is_active", K_PG = "pending_grant", K_DW = "daemon_workspace", K_GA = "generated_at", K_PK = "pricing_known", K_PF = "context_radar_";
const K_CC2 = "currency_code", K_FX = "fx_rate", K_PI = "poll_interval_sec", K_BP = "bg_poll_interval_sec", K_CTH = "compact_threshold", K_TH = "theme", K_LHT = "last_host_theme";
const THS: readonly ThemePreference[] = ["system", "light", "dark"];
const parseTheme = (v: unknown): ThemePreference => (v === "light" || v === "dark" ? v : "system");
const parseHostTheme = (v: unknown): "light" | "dark" => (v === "light" ? "light" : "dark");
const DEF_T: [number, number, number] = [30e4, 36e4, 43e4];
const thrs = (it: SessionItem): [number, number, number] => [num(it.min_compact_tokens) || DEF_T[0], num(it[K_RCT]) || DEF_T[1], num(it.urgent_compact_tokens) || DEF_T[2]];
const TABS: readonly TrayTab[] = ["overview", K_HS, "turns", "advice"], FIDS: readonly FilterTab[] = ["active", "subs", K_AR];

let viewMode: string = boot?.view === "handoff" ? HC : DB;
interface CachedSnap { v: number; savedAt: number; data: SnapshotData; }
const K_SNAP_LS = "cr_snap_v1";
const loadCachedSnap = (): CachedSnap | null => {
  try {
    const raw = typeof localStorage < "u" ? localStorage.getItem(K_SNAP_LS) : null;
    if (!raw) return null;
    const p = JSON.parse(raw) as Partial<CachedSnap>;
    const d = p?.data;
    const validSess = (x: unknown): boolean => !!x && typeof x === "object" && typeof (x as SessionItem).id === "string" && typeof (x as SessionItem).title === "string";
    if (p?.v === 1 && typeof p.savedAt === "number" && Number.isFinite(p.savedAt) && d && typeof d === "object" && d.mode === K_SN0 && Array.isArray(d.sessions) && d.sessions.every(validSess) && (!d.orphan_subagents || Array.isArray(d.orphan_subagents))) {
      return p as CachedSnap;
    }
  } catch {}
  return null;
};
const saveCachedSnap = (snap: SnapshotData | null, ts = now()): void => {
  if (viewMode !== DB || !snap || snap.mode !== K_SN0) return;
  try {
    if (typeof localStorage < "u") {
      const rest: SnapshotData = { ...snap };
      delete rest[K_PG];
      if (snap[K_PG]) delete rest[K_DIG];
      localStorage.setItem(K_SNAP_LS, JSON.stringify({ v: 1, savedAt: ts, data: rest }));
    }
  } catch {}
};
const cachedBoot = viewMode === DB ? loadCachedSnap() : null;
const bootOverridden = !!(viewMode === DB && cachedBoot && (!boot || boot.mode !== K_SN0 || cachedBoot.savedAt > (boot.bootTs ?? 0)));
let snapshot: SnapshotData | null = bootOverridden ? cachedBoot!.data : boot?.mode === K_SN0 ? boot : null, lastDigest = snapshot?.[K_DIG] || "";
let handoffCard: PendingGrant | null = null, handoffStatus = "pending", loadingInitial = viewMode === DB ? !snapshot : true;
let refreshing = false, autoRefresh = true, filterTab: FilterTab = "active", allowAutoHandoff = snapshot?.[K_ST]?.[K_AAH] ?? true;
let busyGrantId: string | null = null, errorText = "", canMessage = false, ownerCid = "", copiedId: string | null = null, confirmSendId: string | null = null, microMsg = "";
let ewmaRttMs: number | null = null, serverMs: number | null = snapshot?.[K_SM] ?? null, pollMs = 1e3, unchangedHits = 0, pollErrors = 0;
let lastSyncTs = !bootOverridden && boot?.mode === K_SN0 ? now() : 0, lastForceTs = 0, spinTimer: TimerHandle | null = null, showSpinner = false;
let userSelectedId: string | null = null, inspectorDismissed = false, loadingKey = "", subTrayRev = 0, bnrPri = false, mountedMode = "", ui: { insp: HTMLElement | null } | null = null, lastHandoffSig = "", attentionOnly = false;
let settingsOpen = false, settingsSaving = false, settingsSig = "";
let themePref: ThemePreference = parseTheme(snapshot?.[K_US]?.[K_TH] ?? (boot as { theme?: unknown } | null)?.theme), lastHostTheme: "light" | "dark" = parseHostTheme(snapshot?.[K_US]?.[K_LHT] ?? (boot as { lastHostTheme?: unknown } | null)?.lastHostTheme), themeLocked = 0, themeSeq = 0, hostThemeLocked = 0, hostThemeSeq = 0;
const openTrays = new Map<string, TrayTab>(), preloadedOvRev = new Map<string, string>(), cTurns = new Map<string, TurnsPayload>(), cHot = new Map<string, HotspotsPayload>(), cDist = new Map<string, DistillPayload>(), cAdv = new Map<string, AdvicePayload>(), attemptedGrants = new Set<string>(), rowNodes = new Map<string, RowEntry>(), pinNodes = new Map<string, RowEntry>();
const trayMap: Record<"turns" | "hotspots" | "advice", Map<string, unknown>> = { turns: cTurns, hotspots: cHot, advice: cAdv };
let canCallTools = false, inFlightPoll = false, queuedForce = false, pollSeq = 0, inFlightSeq = 0, pollTimer: TimerHandle | null = null, microTimer: TimerHandle | null = null, copiedTimer: TimerHandle | null = null, autoCmpTimer: TimerHandle | null = null;
let uDot!: HTMLElement, uSwp!: HTMLElement, uMi!: HTMLElement, uMt!: HTMLElement, uAb!: HTMLElement, uGear!: HTMLElement, uRb!: HTMLElement, uRi!: SVGSVGElement, uB!: BannerState, uSet!: HTMLElement, uThInd!: HTMLElement, uThBtns: HTMLButtonElement[] = [], uInsp!: InspState, uF!: FilterState, uMain!: HTMLElement, uRail!: HTMLElement, uPG!: HTMLElement, uPGh!: HTMLElement, uPLs!: HTMLElement, uRG!: HTMLElement, uRGh!: HTMLElement, uLs!: HTMLElement, uCap!: HTMLElement, uEm!: EmptyState, uHl!: HTMLElement;
const pg = (): PendingGrant | undefined => snapshot?.[K_PG], cancelAutoCmp = (): void => { if (autoCmpTimer !== null) { ct(autoCmpTimer); autoCmpTimer = null; } };

const callTool = <T = ToolCallResult>(name: string, args: Record<string, unknown>, opts?: ToolCallOptions): Promise<T> => bridge.callServerTool<T>({ name, arguments: args }, opts);
const uiAct = (args: Record<string, unknown>): Promise<ToolCallResult & { isError?: boolean; content?: Array<{ text?: string }> }> => callTool(`${K_PF}ui_action`, args);
const uiSc = async <T = Record<string, unknown>>(a: Record<string, unknown>): Promise<T | undefined> => (await uiAct(a))?.[K_SC2] as T | undefined;
const sendTxt = (text: string, meta?: Record<string, unknown> | 0): Promise<UiMessageResponse> => bridge.request<UiMessageResponse>("ui/message", { role: "user", content: [{ type: "text", text }], ...(meta ? { _meta: meta } : {}) }, { timeoutMs: 3e4 });
const num = (v: unknown): number => Number(v) || 0, fx = (n: unknown, d = 0): string => num(n).toFixed(d), clm = (v: number, a: number, b: number): number => M.min(b, M.max(a, v)), clp = (v: number): number => clm(v, 0, 100);
const safeLvl = (l: unknown): SafeLevel => (l === "critical" || l === "warn" ? l : "ok"), lvlTone = (l: SafeLevel): LevelTone => (l === "critical" ? "er" : l === "warn" ? "wn" : "ok");
const setCls = (e: Element | null | undefined, c: string): void => { if (e && e.className !== c) e.className = c; };
const setTxt = (e: Node | null | undefined, v: unknown): void => { const s = S(v ?? ""); if (e && e.textContent !== s) e.textContent = s; };
const sa = (e: Element | null | undefined, k: string, v: unknown): void => { const s = S(v); if (e && e.getAttribute?.(k) !== s) e.setAttribute(k, s); };
const setViewAttr = (v: string): void => { if (DE.dataset) DE.dataset.view = v; sa(DE, "data-view", v); };
if (viewMode === HC) setViewAttr("handoff");
const ar = (e: Element | null | undefined, k: string, v: unknown): void => sa(e, `aria-${k}`, v);
const hd = (e: HTMLElement | null | undefined, b: unknown): void => { if (e) e.hidden = !!b; };
const hdA = (...a: Array<HTMLElement | null | undefined>): void => a.forEach((e) => hd(e, 1));
const cl = (e: Element | null | undefined, c: string, b: unknown): void => { e?.classList?.toggle(c, !!b); };

const fmtK = (n: unknown): string => { const v = num(n); return v >= 1e6 ? `${fx(v / 1e6, 2)}M` : v >= 1e3 ? `${fx(v / 1e3, 1)}k` : S(v); };
const fmtMs = (v: unknown): string => { const n = num(v); return !n ? "—" : n >= 1e3 ? `${fx(n / 1e3, 1)}s` : `${n}ms`; };
const fmtClock = (iso: unknown): string => { const d = iso ? new Date(S(iso)) : null; return !d || Number.isNaN(d.getTime()) ? "—" : d.toTimeString().slice(0, 8); };
const fmtDur = (sec: unknown): string => {
  const s = M.max(0, fl(num(sec))), m = fl(s / 60), hr = fl(m / 60), p = (a: number, ua: string, b: number, ub: string): string => `${a}${tr(ua)}${b ? ` ${b}${tr(ub)}` : ""}`;
  return s < 60 ? `${s}${tr("s| 秒")}` : m < 60 ? `${m}${tr("m| 分钟")}` : hr < 24 ? p(hr, "h| 小时", m % 60, "m| 分") : p(fl(hr / 24), "d| 天", hr % 24, "h| 小时");
};
const fmtAge = (ts: unknown): string => {
  if (!ts) return tr("Idle|空闲");
  const d = M.max(0, fl(now() / 1e3 - num(ts)));
  if (d < 60) return isZh() ? "刚刚" : `${d}s ago`;
  const [n, u]: [number, string] = d < 3600 ? [fl(d / 60), "m| 分钟"] : d < 86400 ? [fl(d / 3600), "h| 小时"] : [fl(d / 86400), "d| 天"];
  return `${n}${tr(u)}${tr(" ago|前")}`;
};
const fmtMoney = (u: unknown, c: unknown, d = 2, k = true): string => { const s = snapshot, z = isZh(); return k === false && !num(u) && !num(c) ? tr("Unpriced|未定价") : s?.currency_explicit ? `${s.currency_symbol || "$"}${fx(S(s[K_CC2]).toUpperCase() === "USD" ? u : c, d)}` : `${z ? "¥" : "$"}${fx(z ? c : u, d)}`; };
const shortId = (id: string): string => (id.length > 12 ? `${id.slice(0, 6)}…${id.slice(-4)}` : id), jDot = (a: string, b: string): string => (a && b ? `${a} · ${b}` : a || b);

const normWs = (r: unknown): string => { let s = S(r || "").trim(); if (s.startsWith("file://")) { s = s.slice(7); try { s = decodeURIComponent(s); } catch {} } return s.length > 1 ? s.replace(/\/+$/, "") : s; };
const sameWs = (ws: unknown, allWs?: unknown[]): boolean => { const dws = normWs(snapshot?.[K_DW]); return !dws || [ws, ...(Array.isArray(allWs) ? allWs : [])].map(normWs).filter(Boolean).some((w) => w === dws || w.startsWith(`${dws}/`) || dws.startsWith(`${w}/`)); };
const getHero = (): SessionItem | null => { const m = (snapshot?.sessions || []).filter((x) => !x[K_AR]); return m.find((x) => x[K_ACT]) || m[0] || null; };
const findSession = (cid: string): SessionItem | undefined => snapshot ? (snapshot.sessions || []).flatMap((s) => [s, ...(s[K_SA] || [])]).concat(snapshot.orphan_subagents || []).find((x) => x.id === cid) : undefined;
const resolveInspectTarget = (): SessionItem | null => {
  if (userSelectedId) { const found = findSession(userSelectedId); if (found) return found; }
  return inspectorDismissed ? null : getHero();
};
const canDirectCid = (cid: string | undefined, ws: unknown, allWs?: unknown[]): boolean => !canMessage || !cid ? false : ownerCid ? ownerCid === cid : !!(getHero()?.id === cid && sameWs(ws, allWs) && num(snapshot?.summary?.running_main_count) <= 1);
const canDirectMsg = (it: SessionItem | null | undefined): boolean => !!(it && !it[K_IS] && canDirectCid(it.id, it[K_WS], it[K_WSS]));
const getCold = ({ cold_cache_breakdown: c, mid_loop_breakdown: mb, turn_start_cold_count: t, mid_loop_cold_count: m, post_compact_cold_count: p }: SessionItem): { t: number; m: number; p: number; s: number; r: number; w: number } =>
  ({ t: num(c?.turn_start_cold ?? t), m: num(c?.[K_MLC] ?? m), p: num(c?.[K_PCC] ?? p), s: num(mb?.slow_turn_self_expiry), r: num(mb?.replica_spillover), w: num(mb?.model_switch_cold) });

const isLowCache = (it: SessionItem): boolean => num(it.turns) > 0 && it.cache_hit_rate != null && num(it.cache_hit_rate) < 75;
const getTriage = (it: SessionItem) => {
  const lvl = safeLvl(it.level), ctx = num(it[K_LCT]), [w, cmp, crit] = thrs(it), lowCache = isLowCache(it);
  const tier: "critical" | "compact" | "warn" | "ok" = ctx >= crit || lvl === "critical" ? "critical" : ctx >= cmp || it[K_SC] ? "compact" : ctx >= w || lvl === "warn" ? "warn" : "ok";
  const tone: LevelTone = tier === "critical" ? "er" : tier === "compact" || tier === "warn" ? "wn" : "ok";
  const gap = M.max(0, cmp - ctx), over = M.max(0, ctx - cmp), overCrit = M.max(0, ctx - crit);
  const pill = it.just_compacted ? tr("Compacted|已压缩") : tier === "critical" ? tr("Critical|临界") : tier === "compact" ? tr("Compact|建议压缩") : tier === "warn" ? tr("Watch|关注") : tr("Healthy|健康");
  const verdict = tier === "critical"
    ? (isZh() ? `已达 ${fmtK(crit)} 临界压缩线（超出 ${fmtK(overCrit)}）：请先保存接续或热点笔记并立即执行 /compact。` : `Reached ${fmtK(crit)} critical line (over by ${fmtK(overCrit)}): save handoff or hotspots and run /compact now.`)
    : tier === "compact"
      ? (isZh() ? `已超 ${fmtK(cmp)} 建议压缩线 ${fmtK(over)}，先看热点再接续。` : `Over ${fmtK(cmp)} compact line by ${fmtK(over)} — inspect hotspots or prepare handoff.`)
      : tier === "warn"
        ? (isZh() ? `接近预警区（超 ${fmtK(w)} 预警线，距 ${fmtK(cmp)} 建议压缩线尚余 ${fmtK(gap)}），可查看高占比热点。` : `Approaching compact line (above ${fmtK(w)} warn mark, ${fmtK(gap)} left to ${fmtK(cmp)}).`)
        : (isZh() ? `距建议压缩线还有 ${fmtK(gap)}，无需操作。` : `${fmtK(gap)} to the compact line. Nothing to do.`);
  return { warn: w, cmp, crit, ctx, tier, tone, pill, verdict, lowCache, needsAttention: tier !== "ok" || lowCache, gap, over };
};

const DOT_CLS: Record<string, string> = { running: "run", waiting: "wait", error: "err", ready: "idle" };
const getLiveDot = (it: SessionItem | null | undefined): string => (it?.live_status ? DOT_CLS[it.live_status] : undefined) || (it?.[K_ACT] ? "run" : "idle");
const getLivePhaseBadge = (it: SessionItem | null | undefined): { cls: string; text: string } | null => {
  const s = it?.live_status, p = it?.live_phase, sec = M.max(0, fl(num(it?.live_elapsed_sec))), el = sec > 0 ? ` · ${fmtDur(sec)}` : "";
  return p === "compacting" ? { cls: s === "waiting" ? "wn" : "in", text: `${tr("Compacting|正在压缩")}${el}` } : s === "waiting" ? { cls: "wn", text: `${L(38)}${el}` } : s === "error" ? { cls: "er", text: L(19) } : null;
};

const SUB_L: Record<string, string> = { slow_turn_self_expiry: "Cache expired|缓存过期", replica_spillover: "Cache dropped|缓存被清", model_switch_cold: "Model switched|换了模型" };
const coldKind = (t: TurnItem): string => { const k = t.cold_cache_kind, sr = t.cold_cache_sub_reason; return k === K_MLC ? tr((sr ? SUB_L[sr] : undefined) || (t.is_partial_cold ? "Partly reused|部分复用" : "Lost mid-turn|中途失效")) : tr(k === K_PCC ? "After compact|压缩后重建" : "New-turn miss|新一轮未命中"); };

const mkB = (c: string, a: string, tx: DomChild, id?: string, ex?: Record<string, string | number | boolean | null | undefined>): HTMLButtonElement => bt(`bt${c ? ` ${c}` : ""}`, a, tx, id, ex), pc0 = (p: boolean): string => `${p ? "p" : "s"} ${CM}`, idTxt = (id: string, cmp?: boolean | number): string => copiedId === id ? L(1) : cmp ? L(11) : shortId(id);
const mkId = (id: string | undefined, cmp?: boolean | number): HTMLButtonElement | null => id ? bt(`id${copiedId === id ? " ok" : ""}`, "ci", idTxt(id, cmp), id, { title: id }) : null;
const mkSw = (lbl = ""): HTMLButtonElement => bt(`sw ${CM}${allowAutoHandoff ? " on" : ""}`, "aho", [sp("tk", sp("th")), sp("", lbl)], "", { role: "switch", "aria-checked": S(allowAutoHandoff), title: L(7) });
const wr = (l: string, v: string | undefined): HTMLDivElement | "" | undefined => v && dv("wr", `${tr(l)} ${v}`);
const relayNotes = (g: PendingGrant, sl?: string): HTMLElement[] => [g[K_HCID] && dv("ac", sp("", tr("New chat:|新会话：")), mkId(g[K_HCID])), wr("Keep:|保留：", g.preserve_points), wr("Next:|下一步：", g.resume_task), wr("Notes:|要点：", sl)].filter((x): x is HTMLDivElement => Boolean(x));
const relayBtns = (g: PendingGrant, isIn: boolean, canC: boolean, canN: boolean, id?: string): HTMLButtonElement[] => {
  const p = canC && g.kind === "compact";
  return [g[K_CC] ? mkB("s", isIn ? "ccc" : "cpc", L(2), id) : null, canC ? mkB(pc0(p), isIn ? "c0" : "c1", L(22), id) : null, canN ? mkB(pc0(!p), isIn ? "r0" : "r1", L(12), id) : null].filter((x): x is HTMLButtonElement => x !== null);
};
const patchId = (el: HTMLElement, cid: string | undefined, show: boolean, cmp = true): void => { if (!show || !cid) return hd(el, 1); hd(el, 0); el.dataset.i = cid; setCls(el, `id${copiedId === cid ? " ok" : ""}`); setTxt(el, idTxt(cid, cmp)); el.title = cid; };

const mkDetails = (raw: string): HTMLDetailsElement => h("details", "edet", 0, h("summary", "", 0, L(36)), h("code", "", 0, raw));
const ERRS: Array<[RegExp, string]> = [
  [/^(Closed|Not con)/i, "Lost connection to Antigravity.|与 Antigravity 的连接已断开。"],
  [/^(Timeout:|ui\/|tools\/)/i, "Antigravity didn't respond. Try again.|Antigravity 没有响应，请重试。"],
  [/^(Bad |Unsup|Parent |Init:)/i, "Couldn't start the panel. Reopen it.|面板启动失败，请重新打开。"],
  [/^No (server|tool)/i, "This panel can't run actions here.|当前环境不支持面板操作。"],
];
const errTxt = (raw: unknown): string => tr(ERRS.find(([r]) => r.test(S(raw || "").trim()))?.[1] || "Something went wrong. Try again.|操作失败，请重试。");

const renderHsRows = (hs: HotspotItem[], cid: string, maxRows: number): HTMLElement[] => {
  const list = hs.slice(0, maxRows), mx = M.max(1, ...list.map((x) => num(x.delta_tokens)));
  return list.length ? list.map((x) => {
    const dl = num(x.delta_tokens), pct = M.max(8, rd((dl / mx) * 100));
    return h("div", "cr-li hs", { title: fmtK(x.context_after) }, sp("k", `#${num(x.turn)}`), sp("c", `s${num(x.step_idx)} · ${x.cause || "—"}`), sp("bar", h("i", "", { s: `width:${pct}%` })), sp("v", `+${fmtK(dl)}`));
  }) : [h("p", "t3 s", 0, tr("No records yet|暂无记录"))];
};

const renderTurnRows = (ts: TurnItem[], pk: boolean | undefined, maxRows: number, full: boolean): HTMLElement[] => {
  const list = ts.slice(0, maxRows);
  if (!list.length) return [h("p", "t3 s", 0, tr("No records yet|暂无记录"))];
  return list.map((t) => {
    const { is_checkpoint: ck, thinking_tokens: tk, response_tokens: rk, stream_tps: stp, e2e_tps: etp } = t;
    const hr = fx(t.cache_hit_rate), k = num(tk), r = num(rk), s0 = num(stp), e0 = num(etp), tt = fmtMs(t.ttft_ms);
    if (!full) {
      return h("div", "cr-li tn", 0,
        sp("k", `#${num(t.turn)} ${fmtClock(t.time_iso)}`),
        sp("c", `${fmtK(t[K_CT])} · ${hr}%`, t.is_cold_cache ? sp("cold", ` · ${tr("Miss|失配")}`) : ""),
        sp("v", `${tt} · ${fmtMoney(t.cost_usd, t.cost_cny, 2, pk)}`)
      );
    }
    const tkTxt = k > 0 ? (r > 0 ? ` · ${tr("T|思")}${rd((k / (k + r)) * 100)}%` : ` · ${tr("thinking|思考")} ${fmtK(k)}`) : "";
    const spdTxt = ck ? tr("Checkpoint|压缩点") : s0 > 0 ? `${tt} · ${fx(s0)}${e0 > 0 ? `/${fx(e0)}` : ""}` : tt;
    return h("div", "cr-li tn", 0,
      sp("k", `#${num(t.turn)}${ck ? "·C" : ""} ${fmtClock(t.time_iso)}`),
      sp("c", `${fmtK(t[K_CT])}${tkTxt} · ${hr}%`, t.is_cold_cache ? sp("cold", ` · ${coldKind(t)}`) : ""),
      sp("v", `${spdTxt} · ${fmtMoney(t.cost_usd, t.cost_cny, 2, pk)}`)
    );
  });
};

const buildSubTray = (it: SessionItem): HTMLDivElement => {
  const cid = it.id, tab = openTrays.get(cid) || "overview", pk = it[K_PK];
  if (loadingKey === `${tab}:${cid}`) return dv("t2 s", tr("Loading…|正在加载…"));
  if (tab === "overview") {
    const ts = cTurns.get(cid)?.turns || [], hs = cHot.get(cid)?.[K_HS] || [];
    const colL = dv("c g4", dv("cr-sec-hd", h("h3", "", 0, tr("Top Hotspots|高占比热点")), bt("cr-link", `t-${K_HS}`, tr("All →|全部 →"), cid)), ...renderHsRows(hs, cid, 3));
    const colR = dv("c g4", dv("cr-sec-hd", h("h3", "", 0, tr("Recent Turns|近期轮次")), bt("cr-link", "t-turns", tr("Turns →|逐轮 →"), cid)), ...renderTurnRows(ts, pk, 3, false));
    return dv("cr-ov", colL, colR);
  }
  if (tab === "turns") {
    const d = cTurns.get(cid);
    if (!d?.turns?.length) return dv("t3 s", tr("No data|暂无数据"));
    const ts = d.turns, ch = ts.slice(0, 24).reverse(), mx = M.max(1, ...ch.map((t) => num(t[K_CT])));
    return dv("c g8",
      dv("jb s t3", sp("", `${ch.length}/${num(d.total_turns)} ${tr("turns|轮")}`)),
      dv("sk", ch.map((t) => h("span", `sr${t.is_checkpoint ? " in" : t.is_cold_cache ? " er" : ""}`, { s: `height:${M.max(12, rd((num(t[K_CT]) / mx) * 100))}%`, title: `#${num(t.turn)} · ${fmtK(t[K_CT])}` }))),
      dv("c", ...renderTurnRows(ts, pk, 10, true))
    );
  }
  if (tab === K_HS) {
    const d = cHot.get(cid);
    if (!d?.found) return dv("t3 s", d?.error || tr("No data|暂无数据"));
    const list = (d[K_HS] || []).slice(0, 5), rec = d.recommended_distill_range, spath = cDist.get(cid)?.[K_SN], busy = loadingKey === `distill:${cid}`;
    const lead = rec?.length === 2 ? (isZh() ? `建议精简第 ${rec[0]}–${rec[1]} 步` : `Recommended steps ${rec[0]}–${rec[1]}`) : "";
    return dv("c",
      ...renderHsRows(list, cid, 5),
      spath ? h("p", "ok tc s", 0, "✓ ", h("code", "m", 0, spath)) : null,
      dv("cr-acts ct0",
        lead ? sp("lead", lead) : sp("lead", ""),
        mkB("s", "dst", busy ? L(0) : tr("Save digest|保存要点"), cid, { disabled: busy }),
        spath ? mkB("", "cdp", tr("Copy path|复制路径"), cid) : null
      )
    );
  }
  const d = cAdv.get(cid);
  if (!d?.found) return dv("t3 s", d?.reason || "—");
  const ok = !!d.gate_allowed, rs = num(it[K_RSC]), ds = loadingKey === `handoff:${cid}`, tg = getTriage(it), dm = canDirectMsg(it), jc = !!it.just_compacted;
  const actionBtns: HTMLButtonElement[] = [
    mkB("", "cc", L(2)),
    ok ? mkB("s", "up", L(ds ? 0 : 22), cid, { disabled: ds }) : null,
    ok && canMessage && sameWs(it[K_WS], it[K_WSS]) ? mkB(pc0(ok && !bnrPri), "ul", L(12), cid, { disabled: ds }) : null,
    (it[K_SC] || tg.tier === "critical") && !jc && it[K_IS] ? mkB("s", "csr", tr("Copy handoff note|复制接续说明"), cid) : null,
    (it[K_SC] || tg.tier === "critical") && !jc && !it[K_IS] && dm ? (
      confirmSendId === cid ? mkB(pc0(!bnrPri), "yes", tr("Confirm|确认"), cid) : mkB(`s ${CM}`, "ask", tr("Remind|提醒"), cid)
    ) : null,
    (it[K_SC] || tg.tier === "critical") && !jc && !it[K_IS] && !dm ? mkB("", "crm", tr("Copy reminder|复制提醒"), cid) : null,
  ].filter((x): x is HTMLButtonElement => Boolean(x));
  return dv("c g6",
    h("p", `b ${ok ? "ok tc" : "wn tc"}`, 0, `${L(ok ? 4 : 3)} · ${subTxt(rs)}`),
    d.headline ? h("p", "wr", 0, d.headline) : null,
    ...(d.gate_reasons || []).map((r) => h("p", "t2 s wr", 0, `· ${r}`)),
    h("p", "t3 s", 0, `${thrs(it).map((v, i) => `${((num(v) || DEF_T[i]) / 1e3) | 0}k`).join("/")} · >=${num(d.break_even_turns)}${tr("t| 轮")}${d[K_PK] !== false ? ` · ${fmtMoney(d.compact_overhead_usd, d.compact_overhead_cny)} / -${fmtMoney(d.per_turn_saving_usd, d.per_turn_saving_cny, 3)}/${tr("t|轮")}` : ""}`),
    dv("cr-acts ct0", dv("lead", mkSw(L(6))), ...actionBtns)
  );
};

const getLim = (it: SessionItem): number => num(it.context_limit || snapshot?.thresholds?.max) || 512e3;

const KPI_LABELS = ["Cache hit|缓存命中", "Speed|速度", "Cost|费用", "Output|输出"] as const;
const INSP_TAB_LABELS = ["Overview|概览", "Hotspots|热点", "Turns|逐轮", "Handoff|接续"] as const;

const mountInspector = (): InspState => {
  const dt = sp("dt"), tt = h("h2", "cr-ih-tt"), pill = sp("cr-pill ok"), xBtn = bt("ib cr-x", "cls", "✕", "", al(L(21))), sub = h("p", "cr-ih-sub");
  const ih = h("header", "cr-ih", 0, dt, tt, pill, xBtn, sub);

  const figV = sp("cr-fig-v"), figOf = sp("cr-fig-of"), figPct = sp("cr-fig-pct"), figRem = sp("cr-fig-rem");
  const gtF = h("i", "cr-gt-f"), tks = [sp("cr-tk warn"), sp("cr-tk cmp"), sp("cr-tk crit")];
  const gt = h("div", "cr-gt", { role: "progressbar", "aria-valuemin": 0, "aria-valuemax": 100, "aria-label": L(28) }, gtF, ...tks);
  const legend = h("p", "cr-legend"), diagSlot = dv("c g4"), errSlot = dv("c g4");
  const gauge = dv("cr-gauge", dv("cr-fig", figV, figOf, figPct, figRem), gt, legend, diagSlot, errSlot);

  const kpis: Array<[HTMLElement, HTMLElement, HTMLElement]> = [];
  const kpiDl = h("dl", "cr-kpi", 0, ...KPI_LABELS.map((lb) => {
    const dtEl = h("dt", "", 0, tr(lb)), v = h("dd"), s = h("dd", "sub");
    kpis.push([v, s, dtEl]);
    return h("div", "", 0, dtEl, v, s);
  }));

  const tabBtns = TABS.map((tb, i) => bt("", `t-${tb}`, tr(INSP_TAB_LABELS[i]), "", { role: "tab", "aria-selected": S(i === 0) }));
  const tabList = h("div", "cr-seg cr-tabs ct0", { role: "tablist" }, ...tabBtns);
  const pane = h("div", "cr-pane", { role: "tabpanel" });
  const sec = h("section", "cr-insp", { "aria-label": tr("Session details|会话详情"), "data-tone": "ok" }, ih, gauge, kpiDl, tabList, pane);
  return [sec, dt, tt, pill, sub, figV, figOf, figPct, figRem, gt, gtF, tks, legend, diagSlot, errSlot, kpis, tabBtns, pane, "", ""];
};

const patchInspector = (ins: InspState, it: SessionItem | null, cwN = 0, showCw = false): void => {
  const [sec, dt, tt, pill, sub, figV, figOf, figPct, figRem, gt, gtF, tks, legend, diagSlot, errSlot, kpis, tabBtns, pane] = ins;
  if (!it) return hd(sec, 1);
  hd(sec, 0);
  const cid = it.id || "", lim = getLim(it), ctx = num(it[K_LCT]), pct = clp((ctx / lim) * 100), cpct = fx(it.context_pct ?? pct, 1);
  const rem = num(it.remaining_context_tokens ?? M.max(0, lim - ctx)), pkVal = num(it.peak_context_tokens);
  const tg = getTriage(it), ts = thrs(it), rs = num(it[K_RSC]), pk = it[K_PK], ckc = num(it.checkpoint_count);

  sa(sec, "data-tone", tg.tone);
  ar(sec, "label", tr("Session details|会话详情"));
  ar(gt, "label", L(28));
  setCls(dt, `dt ${getLiveDot(it)}`);
  setTxt(tt, it.title); tt.title = `${it.title} (${cid})`;
  setCls(pill, `cr-pill ${it.just_compacted ? "ok" : tg.tone}`);
  setTxt(pill, tg.pill);

  const metaParts = [
    it.model_short || it.model_display || "",
    `${num(it.turns)} ${tr("turns|轮")}`,
    rs > 0 || it[K_SA]?.length ? subTxt(rs || num(it[K_SA]?.length)) : "",
    ckc ? `C×${ckc}` : "",
  ].filter(Boolean).join(" · ");
  setCh(sub, [
    metaParts ? sp("", metaParts) : null,
    showCw ? sp("wn", `${metaParts ? " · " : ""}${isZh() ? `并行 ${cwN}` : `${cwN} parallel`}`) : null,
    cid ? sp("", `${metaParts || showCw ? " · " : ""}`) : null,
    cid ? bt(`cr-id${copiedId === cid ? " ok tc" : ""}`, "ci", copiedId === cid ? L(1) : shortId(cid), cid, { title: cid }) : null,
  ]);

  setTxt(figV, fmtK(ctx)); setTxt(figOf, `/ ${fmtK(lim)}`); setTxt(figPct, `${cpct}%`);
  const remTxt = isZh() ? `剩余 ${fmtK(rem)}` : `${fmtK(rem)} left`;
  setTxt(figRem, pkVal > ctx ? `${tr("Peak|峰值")} ${fmtK(pkVal)} · ${remTxt}` : remTxt);
  ar(gt, "valuenow", rd(pct));
  gtF.style.width = `${fx(pct, 1)}%`;
  ts.forEach((n, i) => { tks[i].style.left = `${fx(M.min(100, (n / lim) * 100), 1)}%`; tks[i].title = `${(n / 1e3) | 0}k`; });
  setTxt(legend, `${tr("Warn|预警")} ${(ts[0] / 1e3) | 0}k · ${tr("Compact|建议压缩")} ${(ts[1] / 1e3) | 0}k · ${tr("Critical|临界")} ${(ts[2] / 1e3) | 0}k`);

  const dSig = S([lang, cid, tg.tier, tg.tone, tg.verdict, it.live_error, it.cross_model_compact]);
  if (dSig !== ins[19]) {
    ins[19] = dSig;
    if (tg.tier === "ok") {
      setCh(diagSlot, [h("p", "cr-diag", 0, tg.verdict)]);
    } else if (tg.tier === "warn") {
      setCh(diagSlot, [dv("cr-call wn", h("p", "", 0, tg.verdict), mkB("s", `t-${K_HS}`, tr("Inspect hotspots|查看热点"), cid))]);
    } else {
      setCh(diagSlot, [dv(`cr-call ${tg.tone}`, h("p", "", 0, tg.verdict), mkB("p", "t-advice", tr("Prepare handoff|准备接续"), cid))]);
    }
    const rawEm = S(it.live_error || "").trim(), xmod = it.cross_model_compact ? tr("Compacting with a different model can't reuse cache.|换模型压缩无法复用缓存。") : "";
    const rawEn = rawEm && isZh() && !/[\u4e00-\u9fff]/.test(rawEm), stepF = /^(A step failed\.|Step error)$/.test(rawEm);
    const errNodes: HTMLElement[] = [];
    if (rawEm) {
      const msg = stepF || rawEn ? tr("A step failed.|有一步执行失败。") : rawEm;
      errNodes.push(dv("cr-call er", h("p", "", 0, msg), rawEn && !stepF ? mkDetails(rawEm) : null));
    }
    if (xmod) errNodes.push(dv("cr-call wn", h("p", "", 0, xmod)));
    setCh(errSlot, errNodes);
  }

  // 4-cell KPI strip (each number appears strictly once)
  const m0 = (a: keyof SessionItem, b: keyof SessionItem): number => num(it[a]) || num(it[b]);
  const chr = clp(num(it.cache_hit_rate)), c = getCold(it), cN = num(it.cold_cache_count);
  const ttft = m0("latest_ttft_ms", "median_ttft_ms"), stps = m0("median_stream_tps", "latest_stream_tps"), etps = num(it.e2e_tps);
  const sp0 = stps > 0 ? (etps > 0 ? `${fx(stps)}/${fx(etps)}` : fx(stps)) : "", spd = sp0 ? `${sp0} tok/s` : "—";
  const cost = fmtMoney(it.cost_usd, it.cost_cny, 2, pk);
  const ls = num(it.last_loop_steps), loopSub = ls > 0 ? `${isZh() ? "本轮 " : "Turn "}${fmtMoney(it.last_loop_cost_usd, it.last_loop_cost_cny, 2, pk)} · ${ls}${tr(" step| 步")}${!isZh() && ls !== 1 ? "s" : ""}` : "—";
  const thk = num(it.total_thinking_tokens), outT = thk + num(it.total_response_tokens), tp = rd(num(it.thinking_share_pct ?? (outT > 0 ? (thk / outT) * 100 : 0)));

  KPI_LABELS.forEach((lb, i) => setTxt(kpis[i][2], tr(lb)));
  setTxt(kpis[0][0], `${fx(chr, 1)}%`);
  setTxt(kpis[0][1], cN ? `${cN}${tr(" miss| 次失配")}${!isZh() && cN !== 1 ? "es" : ""}` : `0${tr(" misses| 次失配")}`);
  setCls(kpis[0][1], `sub${cN && c.m > 0 ? " er" : ""}`);
  setTxt(kpis[1][0], spd); setTxt(kpis[1][1], `${tr("TTFT |首字 ")}${fmtMs(ttft)}`);
  setTxt(kpis[2][0], cost); setTxt(kpis[2][1], loopSub);
  setTxt(kpis[3][0], outT > 0 ? fmtK(outT) : "—"); setTxt(kpis[3][1], thk > 0 ? `${tr("Thinking |思考 ")}${tp}%` : "—");

  const cur = openTrays.get(cid) || "overview";
  tabBtns.forEach((b, i) => { b.dataset.i = cid; setTxt(b, tr(INSP_TAB_LABELS[i])); ar(b, "selected", S(cur === TABS[i])); });

  const ovSig = S([
    ctx, pkVal, it.cache_hit_rate, it.cold_cache_count, it.cost_usd, it.turns, tg.cmp, tg.tier,
    it[K_SC], it.just_compacted, it[K_IS], it[K_RSC],
    cTurns.get(cid)?.turns?.length ?? 0, cHot.get(cid)?.hotspots?.length ?? 0,
    cHot.get(cid)?.recommended_distill_range?.join("-") ?? "",
    cDist.get(cid)?.[K_SN] ?? "", cAdv.get(cid)?.found ?? "", cAdv.get(cid)?.gate_allowed ?? "",
  ]);
  const pSig = S([lang, cid, cur, loadingKey, subTrayRev, rs, allowAutoHandoff, canMessage, bnrPri, confirmSendId === cid, copiedId === cid, ovSig]);
  if (pSig !== ins[18]) { ins[18] = pSig; setCh(pane, [buildSubTray(it)]); }
};

const clearMaps = (): void => { rowNodes.clear(); pinNodes.clear(); };

const ensureDashboardMount = (root: HTMLElement): void => {
  setViewAttr(DB);
  if (mountedMode === DB && ui) return;
  clearMaps(); mountedMode = DB;
  const [emb, dot] = mkEmb();
  uDot = dot; uSwp = hdv("swp"); uMi = hd0("span", "mi e"); uMt = sp("s t3 e"); uAb = bt("id ct0", "aut", "");
  uGear = bt("ib ct0", "cfg", sv(14, ["M8 5a3 3 0 1 0 0 6 3 3 0 0 0 0-6Z", "M8 1.5v1.8M8 12.7v1.8M1.5 8h1.8M12.7 8h1.8"]));
  uRi = sv(14, ["M13 8a5 5 0 1 1-1.3-3.4M13 2.5v2.6h-2.6"]); uRb = bt("ib", "ref", uRi);
  const hdEl = h("header", "hd", 0, emb, h("h1", "wm", 0, "Context Radar"), dv("r f", uMi, uMt), dv("r k", uAb, uGear, uRb), uSwp);

  const bDt = sp("dt"), bTt = sp("b e"), bId = bt("id", "ci", ""), bBg = sp("cr-pill in"), bDs = bt("ib cr-x", "dis", "×", "", al(L(21))), bBd = hdv("c g4 t2"), bAc = hdv("cr-call-acts");
  const bnr = h("div", "cr-call in", { h: 1 }, dv("jb f", dv("r f", bDt, bTt, bId), dv("r k", bBg, bDs)), bBd, bAc);
  uB = [bnr, bDt, bTt, bId, bBg, bDs, bBd, bAc, ""];
  uSet = hdv("cd");

  const tabs = FIDS.map((f, i) => bt("", "tab", "", f, { role: "tab", "aria-selected": S(i === 0) }));
  const seg = h("div", "cr-seg", { role: "tablist" }, ...tabs);
  const attM = sp(""), attB = bt("cr-link", "att", ""), att = h("p", "cr-att", { h: 1 }, attM, " · ", attB);
  uF = [seg, tabs, att, attM, attB];

  const mkG = (): [HTMLElement, HTMLElement, HTMLElement] => { const gh = h("h3", "cr-grp-hd", { h: 1 }), ls = dv("cr-list"); return [hdv("cr-grp", gh, ls), gh, ls]; };
  [uPG, uPGh, uPLs] = mkG(); [uRG, uRGh, uLs] = mkG(); uCap = hdv("cf"); uRG.appendChild(uCap);
  uRail = h("aside", "cr-rail", { "aria-label": tr("Sessions|会话") }, dv("cr-rail-hd", seg, att), uPG, uRG);
  uInsp = mountInspector();
  uMain = h("div", "cr-main", { "data-insp": "1" }, uRail, uInsp[0]);

  const emP = dv(""), emB = mkB("s", "ref", L(20)), em = hdv("cd em", mkEmb(0, 1)[0], emP, emB);
  uEm = [em, emP, emB];
  setCh(root, [dv("c sh", hdEl, bnr, uSet, uMain, em)]);
  ui = { insp: uInsp[0] };
};

const ensureHandoffMount = (root: HTMLElement): void => { setViewAttr("handoff"); if (mountedMode === HC && ui) return; clearMaps(); lastHandoffSig = ""; mountedMode = HC; uHl = dv("cr-ho"); setCh(root, [uHl]); ui = { insp: null }; };

const patchBannerSlot = (): void => {
  const [bnr, bDt, bTt, bId, bBg, bDs, bBd, bAc] = uB;
  bnrPri = false;
  const g = !errorText && pg();
  if (!errorText && (!g || !sameWs(g[K_WS], g[K_WSS]))) return hd(bnr, 1);
  const setK = (k: string): void => { hd(bnr, 0); setCls(bnr, `cr-call ${k}`); ar(bDs, "label", L(21)); };
  if (errorText) {
    setK("er"); setCls(bDt, "dt err"); const mp = errTxt(errorText); setTxt(bTt, mp); setCls(bBg, "cr-pill er"); setTxt(bBg, L(19)); bDs.dataset.i = ""; hdA(bId, bAc);
    const sig = `e:${lang}:${errorText}`;
    if (sig !== uB[8]) { uB[8] = sig; const sd = errorText !== mp; hd(bBd, !sd); setCh(bBd, sd ? [mkDetails(errorText)] : []); }
    return;
  }
  if (!g) return;
  const gid = g[K_GID] || "", nc = g[K_HCID] || "", cs = g[K_CS] || "", cid = g[K_CID], isCmp = g.kind === "compact";
  const busy = busyGrantId === gid, rs = num(g[K_RSC]), cDone = cs === "sent" || cs === "acp_compacted", done = !!(nc || cDone);
  const canN = !done && !busy && canCallTools && !!gid, canC = canN && !!g[K_CC] && canDirectCid(cid, g[K_WS], g[K_WSS]);
  bnrPri = canC || canN; setK(done ? "ok" : "in"); setCls(bDt, "dt run");
  setTxt(bTt, L(nc ? 15 : cDone ? 16 : isCmp ? 17 : 18)); patchId(bId, cid, !!cid, true);
  setCls(bBg, `cr-pill ${done ? "ok" : rs > 0 ? "in" : "ok"}`); setTxt(bBg, done ? L(39) : busy ? L(isCmp ? 10 : 5) : rs > 0 ? subRunTxt(rs) : L(4));
  bDs.dataset.i = gid;
  const sig = S([lang, gid, nc, cs, busy, rs, canC, canN, copiedId, g.preserve_points, g.resume_task]);
  if (sig !== uB[8]) { uB[8] = sig; const ls = relayNotes(g), bs = relayBtns(g, false, canC, canN, gid); hd(bBd, !ls.length); setCh(bBd, ls); hd(bAc, !bs.length); setCh(bAc, bs); }
};

const mkSel = (k: string, opts: Array<[string | number, string]>, cur: string | number): HTMLSelectElement => { const s = h("select", "si", { "data-s": k }, ...opts.map(([v, t]) => h("option", "", { value: v }, t))); s.value = S(cur); return s; };
const numI = (k: string, v: number, stp: number, mn: number, mx: number): HTMLInputElement => h("input", "si", { "data-s": k, type: "number", step: stp, min: mn, max: mx, value: S(v) });
const syncThemeUi = (): void => {
  if (!uThBtns.length) return;
  uThBtns.forEach((b, i) => { const on = themePref === THS[i]; cl(b, "on", on); ar(b, "checked", S(on)); sa(b, "tabindex", on ? 0 : -1); });
};
const patchSettingsDrawer = (): void => {
  if (!uSet) return;
  hd(uSet, !settingsOpen); cl(uGear, "on", settingsOpen); ar(uGear, "label", L(31)); ar(uGear, "expanded", S(settingsOpen));
  if (!settingsOpen) return;
  const u = snapshot?.[K_US] || {}, spath = snapshot?.settings_path || "", serr = snapshot?.settings_error || "";
  const { [K_TH]: _t, [K_LHT]: _l, ...uForm } = u;
  const sig = S([lang, settingsSaving, spath, serr, JSON.stringify(uForm), allowAutoHandoff, canCallTools]);
  if (sig === settingsSig) { syncThemeUi(); return; }
  settingsSig = sig;
  const fd = (l: string, c: HTMLElement): HTMLLabelElement => h("label", "sf", 0, sp("s t2", tr(l)), c), dOpt = (v: number): [number, string] => [v, v < 0 ? tr("Paused|暂停") : v ? fmtDur(v) : L(37)], z = isZh();
  const thBtns = THS.map((th, i) => bt("", "thm", tr(["Follow Agy|跟随 Agy", "Light|浅色", "Dark|深色"][i]), th, { role: "radio", "aria-checked": S(themePref === th), tabindex: themePref === th ? 0 : -1 }));
  const tsg = h("div", "cr-seg", { role: "radiogroup", "aria-label": tr("Theme|外观") }, ...thBtns);
  uThBtns = thBtns; syncThemeUi();
  const sels: Array<[string, string, Array<[string | number, string]>, string | number]> = [
    ["lang", "Language|语言", [["auto", L(37)], ["en", "English"], ["zh-CN", "简体中文"]], u.lang || "auto"],
    [K_CC2, "Currency|货币", [["auto", L(37)], ["USD", "USD $"], ["CNY", "CNY ¥"]], u[K_CC2] || "auto"],
    [K_PI, "Refresh rate|刷新频率", [0, 2, 5, 10, 30].map(dOpt), num(u[K_PI])],
    [K_BP, "Background refresh|后台刷新", [0, 5, 15, 30, 60, -1].map(dOpt), u[K_BP] ?? 0],
  ];
  setCh(uSet, [
    dv("jb", sp("wm", L(31)), bt("ib cr-x", "cfg", "×", "", al(L(21)))),
    serr ? dv("cr-call wn", h("p", "", 0, tr("settings.json has an error. Using your last good settings.|配置文件有误，暂时沿用上次的有效设置。"))) : null,
    dv("sf", sp("s t2", tr("Theme|外观")), tsg),
    dv("sgr", ...sels.map(([k, l, o, c]) => fd(l, mkSel(k, o, c))),
      fd("FX rate (1 USD)|汇率（1 USD）", numI(K_FX, u[K_FX] || 7.2, .01, .01, 1e3)),
      fd("Suggest /compact (K Tokens)|建议 /compact 阈值（万 Token）", numI(K_CTH, rd((u[K_CTH] || 36e4) / (z ? 1e4 : 1e3)), z ? 1 : 10, z ? 10 : 100, z ? 200 : 2e3))),
    h("label", "r", 0, h("input", "", { "data-s": K_AAH, type: "checkbox", ...((u[K_AAH] ?? allowAutoHandoff) ? { checked: 1 } : {}) }), sp("b", L(6)), sp("s t3", L(7))),
    dv("jb bt0 w", spath ? bt("id", "csp", spath, spath, { title: spath }) : sp(""), mkB("p", "svs", L(settingsSaving ? 33 : 32), "", { disabled: settingsSaving || !canCallTools })),
  ]);
};

const createRowEntry = (cid: string): RowEntry => {
  const dt = sp("dt"), tt = sp("cr-row-tt"), tok = sp("cr-row-tok"), meta = sp("cr-row-meta"), age = sp("cr-row-age"), gtFill = h("i"), gt = h("span", "cr-row-gt", { "aria-hidden": "true" }, gtFill);
  const row = h("div", "cr-row", { role: "button", tabindex: 0, "data-a": "row", "data-i": cid }, dt, tt, tok, meta, age);
  const subs = hdv("cr-subs"), subFoot = hdv("cr-sub-foot");
  return [dv("cr-item", row, subs, subFoot, gt), row, [dt, tt, tok, meta, age, gtFill, subFoot], subs];
};

const subCaches = new WeakMap<HTMLElement, SubCache>();

const patchRowList = (box: HTMLElement | null | undefined, items: SessionItem[], map: Map<string, RowEntry>, activeId: string | null, showSubsTree: boolean, isGrid = false): void => {
  if (!box) return;
  hd(box, !items.length);
  const seen = new Set<string>();
  items.forEach((it, i) => {
    const cid = it.id; seen.add(cid);
    let rec = map.get(cid); if (!rec) { rec = createRowEntry(cid); map.set(cid, rec); }
    const [itemEl, r, [dt, tt, tok, meta, age, gtFill, subFoot], subsEl] = rec;
    const lim = getLim(it), ctx = num(it[K_LCT]), pct = clp(it.context_pct ?? (ctx / lim) * 100), tg = getTriage(it), pb = getLivePhaseBadge(it);
    sa(itemEl, "data-tone", tg.tone);
    sa(r, "data-tone", tg.tone);
    ar(r, "current", S(activeId === cid));
    setCls(dt, `dt ${getLiveDot(it)}`);
    setTxt(tt, it.is_subagent ? `${it.is_side_question ? `${L(30)} · ` : ""}${it.agent_name || it.title}` : it.title);
    tt.title = `${it.title} (${cid})`;
    setTxt(tok, fmtK(ctx));
    gtFill.style.width = `${fx(pct, 1)}%`;

    const modelLbl = it.model_short || it.model_display || "";
    const hasCache = num(it.turns) > 0 && it.cache_hit_rate != null;
    const cachePct = hasCache ? `${rd(clp(num(it.cache_hit_rate)))}%` : "";
    const metaParts: HTMLElement[] = [];
    const addMeta = (cls: string, text: string): void => {
      if (!text) return;
      metaParts.push(sp(cls, `${metaParts.length ? "· " : ""}${text}`));
    };
    addMeta("cr-meta-m", modelLbl);
    addMeta("cr-meta-k", `${fx(pct, 1)}%`);
    if (hasCache) addMeta(tg.lowCache ? "wn cr-meta-k" : "cr-meta-k", tg.lowCache ? `${tr("Low cache|缓存偏低")} ${cachePct}` : `${tr("Cache|缓存")} ${cachePct}`);
    addMeta("cr-meta-k", fmtMoney(it.cost_usd, it.cost_cny, 2, it[K_PK]));
    if (it.just_compacted) addMeta("cr-meta-k", tr("Compacted|已压缩"));
    if (pb) addMeta(pb.cls === "er" ? "er cr-meta-k" : "wn cr-meta-k", pb.text);
    setCh(meta, metaParts);
    setTxt(age, fmtAge(it.sidebar_sort_ts || it.effective_last_active_ts || it.last_active_ts));

    let sc = subCaches.get(subsEl);
    if (!sc) { sc = { map: new Map(), more: null }; subCaches.set(subsEl, sc); }
    const actSubs = showSubsTree && !it.is_subagent ? (it[K_SA] || []).filter((x) => x[K_ACT]) : [];
    hd(subsEl, isGrid || !actSubs.length);
    hd(subFoot, !isGrid || !actSubs.length);
    if (isGrid && actSubs.length) {
      const hasErr = actSubs.some((x) => x.live_status === "error");
      const waitN = actSubs.filter((x) => x.live_status === "waiting").length;
      const subPctOf = (x: SessionItem): number => clp(x.context_pct ?? (num(x[K_LCT]) / getLim(x)) * 100);
      let topSub = actSubs[0];
      let topPct = subPctOf(topSub);
      let topTok = num(topSub[K_LCT]);
      for (const s of actSubs.slice(1)) {
        const p = subPctOf(s), tk = num(s[K_LCT]);
        if (p > topPct || (p === topPct && tk > topTok)) { topSub = s; topPct = p; topTok = tk; }
      }
      const fDot = hasErr ? "err" : waitN > 0 ? "wait" : "run";
      const stateNote = hasErr ? tr("Error|出错") : waitN > 0 ? (isZh() ? `${waitN} 等待` : `${waitN} waiting`) : tr("Running|运行中");
      setCh(subFoot, [
        sp(`dt ${fDot}`),
        sp("k", subTxt(actSubs.length)),
        sp("t3", `· ${stateNote}`),
        topTok > 0 ? sp("m", `${fmtK(topTok)} · ${rd(topPct)}%`) : null,
      ]);
    }
    const activeEl = D.activeElement as HTMLElement | null;
    const focusedSub = activeEl && subsEl.contains(activeEl) && activeEl.dataset?.a === "row" ? activeEl.dataset.i : undefined;
    const seenSub = new Set<string>();
    const shown = !isGrid ? actSubs.slice(0, 3) : [], extra = !isGrid ? actSubs.length - shown.length : 0;
    shown.forEach((sub, si) => {
      seenSub.add(sub.id);
      let sRec = sc!.map.get(sub.id);
      if (!sRec) {
        const sDt = sp("dt"), sTt = sp("cr-sub-tt"), sSt = sp("cr-sub-st"), sTok = sp("cr-sub-tok");
        const sRow = h("div", "cr-sub", { role: "button", tabindex: 0, "data-a": "row", "data-i": sub.id }, sDt, sTt, sSt, sTok);
        sRec = [sRow, sDt, sTt, sSt, sTok];
        sc!.map.set(sub.id, sRec);
      }
      const [sRow, sDt, sTt, sSt, sTok] = sRec;
      const spb = getLivePhaseBadge(sub), stTxt = spb ? spb.text : sub[K_ACT] ? tr("Running|运行中") : tr("Idle|空闲");
      ar(sRow, "current", S(activeId === sub.id));
      setCls(sDt, `dt ${getLiveDot(sub)}`);
      setTxt(sTt, `${sub.is_side_question ? `${L(30)} · ` : ""}${sub.agent_name || sub.title}`);
      setCls(sSt, `cr-sub-st${spb?.cls === "er" ? " er" : spb?.cls === "wn" ? " wn" : ""}`);
      setTxt(sSt, stTxt);
      setTxt(sTok, fmtK(sub[K_LCT]));
      if (subsEl.children[si] !== sRow) subsEl.insertBefore(sRow, subsEl.children[si] || null);
    });
    for (const [sid, sRec] of sc.map) if (!seenSub.has(sid)) { sRec[0].remove(); sc.map.delete(sid); }
    if (focusedSub && !seenSub.has(focusedSub)) r.focus?.();
    if (extra > 0) {
      const mTxt = isZh() ? `另外 ${extra} 个子代理` : `${extra} more subagent${extra === 1 ? "" : "s"}`;
      if (!sc.more) sc.more = bt("cr-link cr-sub-more", "tab", mTxt, "subs");
      else setTxt(sc.more, mTxt);
      if (subsEl.children[shown.length] !== sc.more) subsEl.insertBefore(sc.more, subsEl.children[shown.length] || null);
    } else if (sc.more) {
      sc.more.remove();
      sc.more = null;
    }
    if (box.children[i] !== itemEl) box.insertBefore(itemEl, box.children[i] || null);
  });
  for (const [k, rec] of map) if (!seen.has(k)) { rec[0].remove(); map.delete(k); }
};

const isHandoffLocked = (): boolean => /^(sen|com|old)/.test(handoffStatus);
const patchHandoffView = (): void => {
  const c = handoffCard, sig = c ? S([lang, c.mode, c.blocked, c[K_GID], handoffStatus, c[K_HCID], c[K_CS], c[K_RSC], copiedId, microMsg, canCallTools]) : lang;
  if (sig === lastHandoffSig) return;
  lastHandoffSig = sig;
  if (!c) return setCh(uHl, [dv("cd em", mkEmb(0, 1)[0], dv("", L(0)))]);
  const card = (dc: string | 0, tt: string, bc: string, bt0: string, ns: DomChild[], as: DomChild[]): HTMLDivElement => dv("cd", dv("jb", dv("r f", mkEmb(dc)[0], sp("wm e", tt), mkId(c[K_CID], 1)), sp(`cr-pill ${bc}`, bt0)), ns.length ? dv("c g4 t2", ...ns) : null, as.length ? dv("ac je bt0 abg", ...as) : null);
  if (c.mode === HB || c.blocked) return setCh(uHl, [card(0, L(13), "in", L(3), (c.reasons || []).map((r) => dv("wr", `· ${r}`)), [])]);
  const rs = num(c[K_RSC]), done = handoffStatus === "sent" || handoffStatus === "compacted", isCmp = c.kind === "compact", rL = L(isCmp ? 10 : 5);
  const [bCls, bTxt] = ({ sending: ["wn", rL], sent: ["ok", L(15)], compacted: ["ok", L(16)], old: ["ok", L(14)] } as Record<string, [string, string]>)[handoffStatus] || ["in", handoffStatus === "pending" && c[K_AAH] ? rL : rs > 0 ? subRunTxt(rs) : L(4)];
  const canA = !c[K_HCID] && !isHandoffLocked() && canCallTools && !!c[K_GID];
  setCh(uHl, [card(done ? "run" : "wait", isCmp ? L(17) : L(42), bCls, bTxt, relayNotes(c, c.scratch_note_path), [...relayBtns(c, true, canA && !!c[K_CC], canA), microMsg && sp("mi", microMsg)].filter(Boolean))]);
};

const render = (): void => {
  const root = D.getElementById("app"); if (!root) return;
  if (viewMode === HC) { ensureHandoffMount(root); return patchHandoffView(); }

  ensureDashboardMount(root);
  const snap = snapshot, pollSec = rd(pollMs / 1e3), [seg, tabs, att, attM, attB] = uF, [em, emP, emB] = uEm;
  const clk = snap ? fmtClock(snap[K_GA]) : loadingInitial ? L(0) : "—";
  ar(uRb, "label", L(20)); hd(uMi, !microMsg); if (microMsg) setTxt(uMi, microMsg);
  setTxt(uMt, clk); uAb.title = uMt.title = uRb.title = `${clk} · ${fmtDur(pollSec)} · ${serverMs ?? "—"}/${ewmaRttMs ?? "—"}ms`; cl(uRi, "spn", showSpinner);
  setTxt(uAb, autoRefresh ? `${L(37)} · ${fmtDur(pollSec)}` : tr("Manual|手动")); cl(uAb, "ac", autoRefresh);
  hd(uSwp, !(loadingInitial || (refreshing && !snap)));

  patchBannerSlot(); patchSettingsDrawer();
  if (!snap) { setCls(uDot, `dt ${errorText ? "err" : "idle"}`); hdA(uMain); hd(em, 0); setTxt(emP, L(loadingInitial ? 0 : 24)); setTxt(emB, L(20)); hd(emB, loadingInitial); return; }
  hd(uMain, 0);

  const s = snap.summary || {}, mains = snap.sessions || [], isAct = filterTab === "active", showSubs = filterTab === "subs", isArch = filterTab === K_AR;
  const hero = getHero(), inspectTarget = isAct ? resolveInspectTarget() : (userSelectedId ? findSession(userSelectedId) ?? null : null);
  const cwN = num(s.active_carbon_count);
  setCls(uDot, `dt ${errorText ? "err" : hero ? getLiveDot(hero) : mains.some((x) => x[K_ACT]) ? "run" : "idle"}`);
  sa(uMain, "data-insp", inspectTarget ? "1" : "0");
  patchInspector(uInsp, inspectTarget, cwN, !!(s.carbon_concurrency_warning && cwN >= 3));

  const pinItems: SessionItem[] = [], recItems: SessionItem[] = [], subItems: SessionItem[] = [];
  let arN = 0;
  for (const m of mains) {
    if (m[K_AR]) arN++;
    if (isAct) {
      if (m[K_AR]) continue;
      (m.pinned ? pinItems : recItems).push(m);
    } else if (showSubs) {
      if (!m[K_AR]) (m[K_SA] || []).forEach((x) => subItems.push(x));
    } else if (m[K_AR]) {
      recItems.push(m);
    }
  }
  if (!isArch) (snap.orphan_subagents || []).forEach((x) => (showSubs ? subItems : recItems).push(x));

  ar(seg, "label", tr("Filter|筛选"));
  const subTot = s.total_subagent_count ?? num(s.shown_subagent_count) + num(s.history_subagents_hidden_count), archTot = s.total_archived_count ?? (arN || s.archived_hidden_count);
  const cnts = [s.total_main_count ?? (arN ? mains.length - arN : s.shown_main_count), subTot, archTot];
  ["Sessions|会话", "Subagents|子代理", "Archived|已归档"].forEach((lb, i) => {
    const k = num(cnts[i]), on = filterTab === FIDS[i];
    ar(tabs[i], "selected", S(on));
    setCh(tabs[i], [sp("", tr(lb)), k ? sp("n", ` ${k}`) : null]);
  });

  const baseList = showSubs ? subItems : [...pinItems, ...recItems];
  const attRows = baseList.filter((it) => getTriage(it).needsAttention);
  if (!attRows.length && attentionOnly) attentionOnly = false;
  hd(att, !attRows.length);
  if (attRows.length) {
    const n = attRows.length;
    setTxt(attM, isZh() ? `${n} 个会话需关注` : `${n} need attention`);
    setTxt(attB, attentionOnly ? tr("Show all|显示全部") : tr("Filter|仅看需关注"));
  }

  const fPin = attentionOnly ? pinItems.filter((it) => getTriage(it).needsAttention) : pinItems;
  const fRec = attentionOnly ? (showSubs ? subItems : recItems).filter((it) => getTriage(it).needsAttention) : (showSubs ? subItems : recItems);
  const activeId = inspectTarget?.id || null;
  const isGrid = !inspectTarget;
  const showPinGrp = isAct && fPin.length > 0;
  const split = showPinGrp && fRec.length > 0;
  hd(uPG, !showPinGrp); hd(uPGh, !showPinGrp);
  if (showPinGrp) setCh(uPGh, [sp("", L(25)), sp("n", S(fPin.length))]);
  patchRowList(uPLs, showPinGrp ? fPin : [], pinNodes, activeId, isAct, isGrid);

  hd(uRG, !fRec.length); hd(uRGh, !split);
  if (split) setCh(uRGh, [sp("", L(26)), sp("n", S(fRec.length))]);
  patchRowList(uLs, fRec, rowNodes, activeId, isAct, isGrid);

  const capShown = showSubs ? num(s.shown_subagent_count) : isArch ? arN : 0, capTotal = num(showSubs ? subTot : isArch ? archTot : 0);
  hd(uCap, !(capTotal > capShown && capShown > 0));
  if (capTotal > capShown && capShown > 0) setTxt(uCap, isZh() ? `显示最近 ${capShown} 个，共 ${capTotal} 个` : `Showing latest ${capShown} of ${capTotal}`);

  const anyVisible = showPinGrp || fRec.length > 0;
  hd(em, anyVisible || !!inspectTarget);
  if (!em.hidden) { setTxt(emP, [L(24), tr("No subagents|暂无子代理"), tr("Nothing archived|暂无归档")][FIDS.indexOf(filterTab)]); setTxt(emB, L(20)); hd(emB, 0); }
};

const flashMicro = (msg: string): void => { if (!msg) return; microMsg = msg; render(); ct(microTimer); microTimer = st(() => { microMsg = ""; render(); }, 2200); };
const copyText = async (text: string, okMsg?: string): Promise<boolean> => {
  let ok = false;
  try { await navigator.clipboard.writeText(text); ok = true; } catch { const ta = h("textarea", "", { s: "position:fixed;opacity:0" }); ta.value = text; D.body.appendChild(ta); ta.select(); try { ok = D.execCommand("copy"); } catch {} ta.remove(); }
  flashMicro(ok ? okMsg || "" : L(27)); return ok;
};
const cpCompact = (cmd = "/compact"): Promise<boolean> => copyText(cmd, `${L(1)} /compact`);
const copyCid = async (cid: string): Promise<void> => { if (await copyText(cid, `${L(1)} ID`)) { copiedId = cid; render(); ct(copiedTimer); copiedTimer = st(() => { if (copiedId === cid) { copiedId = null; render(); } }, 1500); } };
const extractRelayCid = (r: UiMessageResponse | null | undefined): string => {
  const meta = r?._meta?.[AG_M] as { conversationId?: unknown } | undefined;
  return S(meta?.conversationId || "").trim();
};

const recAct = (action: string, gid: string, extra?: Record<string, unknown>): Promise<unknown> | 0 => canCallTools && gid ? uiAct({ action, grant_id: gid, ...extra }).catch(() => {}) : 0;
async function executeDispatch(p: PendingGrant, claimMode: string, isInline: boolean, isCmp = false): Promise<void> {
  cancelAutoCmp();
  const gid = p[K_GID] || "", cmd = p[K_CC] || "/compact", cid = p[K_CID] || "", ws = p[K_WS] || "", dws = snapshot?.[K_DW], txt = isCmp ? cmd : p[K_HP] || "", isMan = claimMode.startsWith("manual");
  if (!txt) return;
  const fail = (m: string): void => { if (isInline) handoffStatus = "manual"; m ? flashMicro(m) : render(); }, mf = (m: string): void => fail(isMan ? m : ""), ow = L(23);
  if (!canMessage || (isCmp && !isInline && !canDirectCid(cid, ws, p[K_WSS]))) { if (isMan) await cpCompact(cmd); return fail(""); }
  if (!isInline && !sameWs(ws, p[K_WSS])) { if (isMan) await copyText(cmd); return mf(ow); }
  if (!canCallTools || !gid) { if (isMan) await cpCompact(cmd); return mf(L(14)); }
  try {
    const sc = await uiSc<ClaimGrantPayload>({ action: "claim_grant", [K_GID]: gid, [K_CID]: cid, [K_WS]: isInline ? ws || dws : dws || ws, claim_mode: claimMode });
    if (!sc?.claimed) {
      const r = sc?.reason || "";
      if (isInline) { if (sc?.[K_HCID] && handoffCard) { handoffCard[K_HCID] = sc[K_HCID]; handoffStatus = "sent"; } else { handoffStatus = /^(already_|session_adv)/.test(r) ? "old" : "manual"; } return render(); }
      return mf(r.endsWith("mismatch") ? ow : L(14));
    }
  } catch { return mf(L(27)); }
  isInline ? (handoffStatus = "sending") : (busyGrantId = gid || "pending"); render();
  const dst = isInline ? handoffCard : pg()?.[K_GID] === gid ? pg() : null, rc = (st0: string): Promise<unknown> | 0 => recAct(K_RC, gid, { status: st0 });
  const failCmp = async (st0: string, m: string): Promise<void> => { if (isCmp) { await rc(st0); if (dst) dst[K_CS] = st0; await cpCompact(cmd); } fail(m); }, clip = (v: unknown): string => S(v || "").trim().slice(0, 120);
  try {
    const res = await sendTxt(txt, isCmp ? 0 : { [AG_M]: { target: "new" } });
    if (res?.[K_ERR]) { const d = clip(res?.content?.[0]?.text || res?.error?.message); return await failCmp(`fallback_copied${d ? `:${d}` : ""}`, `${L(1)} /compact`); }
    const newCid = isCmp ? "" : extractRelayCid(res);
    await (isCmp ? rc("sent") : recAct("record_relay", gid, { [K_HCID]: newCid }));
    if (dst) { dst[isCmp ? K_CS : K_HCID] = isCmp ? "sent" : newCid; if (!isInline) dst.claimed = true; }
    if (isInline) handoffStatus = isCmp ? "compacted" : "sent";
    flashMicro(L(isCmp ? 16 : 15));
  } catch (err: unknown) { await failCmp(`error:${clip((err as { message?: unknown } | null)?.message || err || "failed")}`, L(27)); }
  finally { busyGrantId = null; render(); }
}

function canAutoRelay(p: PendingGrant | null | undefined, isInline: boolean): string {
  if (!p?.[K_GID] || !canMessage || !canCallTools || D.hidden) return "";
  const isCmp = p.kind === "compact", gid = p[K_GID], cid = p[K_CID];
  if (isCmp ? (!p[K_CC] || p.acp_proxy_active) : !p[K_HP]) return "";
  if (!isInline && (isCmp ? !canDirectCid(cid, p[K_WS], p[K_WSS]) : (!sameWs(p[K_WS], p[K_WSS]) || (ownerCid ? ownerCid !== cid : (!snapshot?.[K_DW] || num(snapshot?.summary?.running_main_count) > 1))))) return "";
  if (!(isInline ? !!p[K_AAH] : !!(allowAutoHandoff && p[K_AAH] !== false)) || p.auto_fire === false || p.claimed || p[K_HCID] || p[K_CS] || attemptedGrants.has(gid)) return "";
  return isCmp ? "auto_compact" : "auto_handoff";
}

function maybeAutoRelay(p: PendingGrant | null | undefined, isInline: boolean): void {
  const mode = canAutoRelay(p, isInline);
  if (!mode || !p?.[K_GID]) return;
  const gid = p[K_GID], isCmp = mode === "auto_compact";
  attemptedGrants.add(gid);
  if (!isCmp) return void executeDispatch(p, mode, isInline, false);
  cancelAutoCmp();
  autoCmpTimer = st(() => {
    autoCmpTimer = null;
    const cur = isInline ? handoffCard : pg();
    if (!cur || cur[K_GID] !== gid || cur.claimed || cur[K_CS] || cur[K_HCID] || (isInline && isHandoffLocked())) return;
    if (D.hidden) { attemptedGrants.delete(gid); return; }
    void executeDispatch(cur, mode, isInline, true);
  }, isInline ? 1500 : 2000);
}

function applySnapshot(snap: SnapshotData, persist = true): void {
  if (typeof snap[K_ST]?.[K_AAH] === "boolean") allowAutoHandoff = snap[K_ST][K_AAH];
  if (!langLocked && snap[K_ST]?.lang) { const p = parseLoc(snap[K_ST].lang); if (p) DE.lang = lang = p; }
  if (!themeLocked && snap[K_US]?.[K_TH]) { themePref = parseTheme(snap[K_US][K_TH]); bridge.setThemePreference?.(themePref); }
  if (!hostThemeLocked && snap[K_US]?.[K_LHT]) lastHostTheme = parseHostTheme(snap[K_US][K_LHT]);
  if (snap[K_DIG]) lastDigest = snap[K_DIG];
  snapshot = snap;
  if (persist && viewMode === DB && snap.mode === K_SN0) {
    try {
      if (typeof localStorage < "u") {
        const rest: SnapshotData = { ...snap }; delete rest[K_PG]; if (snap[K_PG]) delete rest[K_DIG];
        localStorage.setItem("cr_snap_v1", JSON.stringify({ v: 1, savedAt: now(), data: rest }));
      }
    } catch {}
  }
  maybeAutoRelay(snap[K_PG], false);
}

const nextPollMs = (): number => {
  if (D.hidden) return 0;
  const f = num(snapshot?.[K_US]?.[K_PI]);
  if (f > 0) return f * 1e3;
  const baseMs = 1000;
  const b = ewmaRttMs !== null ? M.max(baseMs, M.min(15_000, rd(ewmaRttMs * 3))) : baseMs;
  return pollErrors ? M.min(45e3, b << M.min(pollErrors, 3)) : b;
};
const cancelPoll = (): void => { if (pollTimer !== null) { ct(pollTimer); pollTimer = null; } };
const scheduleNextPoll = (): number => {
  cancelPoll();
  if (D.hidden || viewMode !== DB || !autoRefresh || !canCallTools) return 0;
  const nxt = nextPollMs();
  if (nxt) { pollMs = nxt; pollTimer = st(() => { pollTimer = null; void refreshSnapshot(false); }, pollMs); }
  return nxt;
};

async function refreshSnapshot(force = false, showSynced = false): Promise<void> {
  if (viewMode !== DB || !canCallTools) return;
  if (inFlightPoll) { if (force) queuedForce = true; return; }
  cancelPoll(); inFlightPoll = true; const seq = ++pollSeq; inFlightSeq = seq; ct(spinTimer); spinTimer = null;
  if (force || !snapshot) { refreshing = true; spinTimer = st(() => { if (refreshing && inFlightSeq === seq && pollSeq === seq) { showSpinner = true; render(); } }, 150); }
  const t0 = performance.now();
  try {
    const isAr = filterTab === K_AR, args: Record<string, unknown> = { action: K_SN0, limit: isAr ? 50 : 25, show_history: filterTab === "subs", include_archived: isAr };
    if (force) args.fresh = true; else if (lastDigest) args.if_digest = lastDigest;
    const res = await callTool("context_radar_overview", args, { timeout: 15e3 });
    if (seq !== pollSeq) return;
    const rz = (x: number): number => M.max(0, M.round(x)), sc = res?.[K_SC2] as SnapshotData | undefined, srvMs = rz(num(sc?.[K_SM])), netRtt = rz(performance.now() - t0 - srvMs);
    serverMs = srvMs; ewmaRttMs = ewmaRttMs === null ? netRtt : M.round(ewmaRttMs * .65 + netRtt * .35);
    pollErrors = 0; lastSyncTs = now(); ct(spinTimer); spinTimer = null; showSpinner = false;
    const finish = (): void => { refreshing = false; showSynced ? flashMicro(L(39)) : render(); };
    if (res?.[K_ERR]) { errorText = L(27); refreshing = false; render(); }
    else if (sc?.unchanged || (sc?.[K_DIG] && sc[K_DIG] === lastDigest && snapshot)) {
      const hadErr = !!errorText; unchangedHits += 1; errorText = "";
      if (sc?.[K_GA] && snapshot) snapshot[K_GA] = sc[K_GA];
      if (viewMode === DB && snapshot?.mode === K_SN0) {
        try {
          if (typeof localStorage < "u") {
            const rest: SnapshotData = { ...snapshot }; delete rest[K_PG]; if (snapshot[K_PG]) delete rest[K_DIG];
            localStorage.setItem("cr_snap_v1", JSON.stringify({ v: 1, savedAt: now(), data: rest }));
          }
        } catch {}
      }
      if (refreshing) finish(); else if (hadErr) render();
    } else if (sc) { applySnapshot(sc); loadingInitial = false; errorText = ""; finish(); if (typeof maybePreloadHeroOverview === "function") maybePreloadHeroOverview(); }
  } catch (err: unknown) {
    if (seq !== pollSeq) return;
    pollErrors += 1; errorText = `${(err as { message?: unknown } | null)?.message || err}`; ct(spinTimer); spinTimer = null; showSpinner = false; refreshing = false; render();
  } finally {
    if (inFlightSeq === seq) {
      ct(spinTimer); spinTimer = null;
      const hadSpin = refreshing || showSpinner;
      refreshing = false; showSpinner = false;
      if (hadSpin) render();
      inFlightPoll = false;
      queuedForce ? ((queuedForce = false), void refreshSnapshot(true, false)) : scheduleNextPoll();
    }
  }
}

const ERT = { estimated_remaining_turns: 12 };
let busyToken = 0;
const withBusy = async (key: string, fn: () => Promise<void>): Promise<void> => { if (!canCallTools) return; const token = ++busyToken; loadingKey = key; render(); try { await fn(); } catch { flashMicro(L(27)); } finally { if (token === busyToken) loadingKey = ""; render(); } };
type TrayDataset = "turns" | "hotspots" | "advice";
const dsReqSeq: Record<TrayDataset, Map<string, number>> = { turns: new Map(), hotspots: new Map(), advice: new Map() };
const dsCommitSeq: Record<TrayDataset, Map<string, number>> = { turns: new Map(), hotspots: new Map(), advice: new Map() };
const nextDsSeq = (ds: TrayDataset, cid: string): number => { const n = (dsReqSeq[ds].get(cid) ?? 0) + 1; dsReqSeq[ds].set(cid, n); return n; };
const isResErr = (res: ToolCallResult | null | undefined): boolean => !res || !!res[K_ERR] || !res[K_SC2];
const errFromRes = (res: ToolCallResult | null | undefined): string =>
  (res?.[K_SC2] as { error?: string } | undefined)?.error || (res?.content as Array<{ text?: string }> | undefined)?.[0]?.text || L(27);
const commitDs = (ds: TrayDataset, cid: string, seq: number, res: ToolCallResult | null | undefined): boolean => {
  if (isResErr(res) || seq <= (dsCommitSeq[ds].get(cid) ?? 0)) return false;
  dsCommitSeq[ds].set(cid, seq);
  trayMap[ds].set(cid, res![K_SC2]);
  return true;
};
const fetchOverviewDatasets = async (cid: string): Promise<{ changed: boolean; failed: boolean }> => {
  const tSeq = nextDsSeq("turns", cid), hSeq = nextDsSeq(K_HS, cid);
  const [tSettled, hSettled] = await Promise.allSettled([
    callTool(`${K_PF}turns`, { [K_CID]: cid, limit: 24 }),
    callTool(`${K_PF}${K_HS}`, { [K_CID]: cid, mode: K_HS, top_k: 5 }),
  ]);
  const tRes = tSettled.status === "fulfilled" ? tSettled.value : null;
  const hRes = hSettled.status === "fulfilled" ? hSettled.value : null;
  const tChanged = commitDs("turns", cid, tSeq, tRes);
  const hChanged = commitDs(K_HS, cid, hSeq, hRes);
  const tFailed = isResErr(tRes) && tSeq === dsReqSeq.turns.get(cid);
  const hFailed = isResErr(hRes) && hSeq === dsReqSeq[K_HS].get(cid);
  return { changed: tChanged || hChanged, failed: tFailed || hFailed };
};
const preloadOverviewExtras = async (cid: string): Promise<void> => {
  if (!canCallTools) return;
  try { const { changed } = await fetchOverviewDatasets(cid); if (changed) { subTrayRev += 1; render(); } } catch {}
};
const maybePreloadHeroOverview = (): void => {
  if (!canCallTools || viewMode !== DB) return;
  const target = resolveInspectTarget();
  if (!target?.id) return;
  const rev = `${num(target.turns)}:${num(target[K_LCT])}`;
  if (preloadedOvRev.get(target.id) !== rev) {
    preloadedOvRev.set(target.id, rev);
    void preloadOverviewExtras(target.id);
  }
};
const loadTrayData = (cid: string, tab: TrayTab): Promise<void> | void => {
  if (tab === "overview") return withBusy(`overview:${cid}`, async () => {
    const { changed, failed } = await fetchOverviewDatasets(cid);
    if (changed) subTrayRev += 1;
    if (failed) flashMicro(L(27));
  });
  const cfg: Record<TrayDataset, [string, Record<string, unknown>]> = { turns: [`${K_PF}turns`, { limit: 24 }], [K_HS]: [`${K_PF}${K_HS}`, { mode: K_HS, top_k: 5 }], advice: ["radar_prepare_handoff", ERT] };
  const [m, a] = cfg[tab];
  return withBusy(`${tab}:${cid}`, async () => {
    const seq = nextDsSeq(tab, cid);
    let res: ToolCallResult | null = null;
    try { res = await callTool(m, { [K_CID]: cid, ...a }); } catch {}
    if (commitDs(tab, cid, seq, res)) subTrayRev += 1;
    else if (isResErr(res) && seq === dsReqSeq[tab].get(cid)) flashMicro(errFromRes(res));
  });
};
const openTray = (cid: string, tab: TrayTab): Promise<void> | void => {
  openTrays.set(cid, tab);
  render();
  return loadTrayData(cid, tab);
};
const runDistill = (cid: string): Promise<void> | "" => cid && withBusy(`distill:${cid}`, async () => {
  const rec = cHot.get(cid)?.recommended_distill_range, res = await uiAct({ action: "distill_slice", [K_CID]: cid, ...(rec?.length === 2 ? { start_step: rec[0], end_step: rec[1] } : {}) }), sc = res?.[K_SC2] as DistillPayload | undefined;
  if (!res?.[K_ERR] && sc?.[K_SN]) { cDist.set(cid, sc); subTrayRev += 1; flashMicro(L(34)); } else flashMicro(sc?.error || res?.content?.[0]?.text || L(27));
});
const prepareOrLaunch = (cid: string, launchNow: boolean): Promise<void> | "" => cid && withBusy(`handoff:${cid}`, async () => {
  const sn = cDist.get(cid)?.[K_SN], sc = await uiSc<CreateHandoffPayload>({ action: "create_handoff", kind: launchNow ? "handoff" : "compact", [K_CID]: cid, auto_fire: false, ...ERT, ...(sn ? { scratch_note_path: sn } : {}) });
  if (!sc || sc.blocked || sc.mode === HB) return flashMicro(sc?.reasons?.[0] || L(13));
  if (snapshot) snapshot[K_PG] = sc; subTrayRev += 1;
  if (launchNow) { loadingKey = ""; await executeDispatch(sc, "manual_handoff", false, false); } else await cpCompact(sc[K_CC]);
});
const toggleAutoHandoff = async (): Promise<void> => {
  const prev = allowAutoHandoff, next = !prev;
  allowAutoHandoff = next; if (!next) cancelAutoCmp(); render(); if (!canCallTools) return;
  try {
    const res = await uiAct({ action: K_SP, [K_AAH]: next }), v = (res?.[K_SC2] as SetPrefsPayload | undefined)?.[K_ST]?.[K_AAH];
    if (res?.[K_ERR] || typeof v !== "boolean") throw new Error(res?.content?.[0]?.text || L(27));
    allowAutoHandoff = v; flashMicro(tr(v ? "✓ On|✓ 已开启" : "✓ Off|✓ 已关闭"));
    const curPg = pg();
    if (v && curPg) { curPg[K_AAH] = true; maybeAutoRelay(curPg, false); }
    render();
  } catch (e: unknown) { allowAutoHandoff = prev; flashMicro((e as { message?: string } | null)?.message || L(27)); render(); }
};
const saveSettings = async (): Promise<void> => {
  if (!canCallTools || settingsSaving) return;
  const val = (k: string): string => (uSet.querySelector<HTMLInputElement | HTMLSelectElement>(`[data-s="${k}"]`)?.value || "").trim();
  const cth = num(val(K_CTH)), p: Record<string, unknown> = { action: K_SP, lang: val("lang"), [K_CC2]: val(K_CC2), [K_FX]: num(val(K_FX)), [K_PI]: num(val(K_PI)), [K_BP]: Number(val(K_BP)), [K_AAH]: !!uSet.querySelector<HTMLInputElement>(`[data-s="${K_AAH}"]`)?.checked, [K_CTH]: rd(cth * (isZh() ? 1e4 : 1e3)) };
  settingsSaving = true; settingsSig = ""; render();
  try {
    const res = await uiAct(p), sc = res?.[K_SC2] as SetPrefsPayload | undefined;
    if (res?.[K_ERR] || !sc?.[K_US]) throw new Error(res?.content?.[0]?.text || L(35));
    if (snapshot) Object.assign(snapshot, sc);
    allowAutoHandoff = !!sc[K_US][K_AAH];
    const nl = parseLoc(sc[K_US].lang); nl ? ((DE.lang = lang = nl), (langLocked = true), ls0(lang)) : (langLocked = false);
    settingsOpen = false; ++pollSeq; lastDigest = ""; flashMicro(L(34)); scheduleNextPoll(); void refreshSnapshot(true, false);
  } catch (e: unknown) { flashMicro((e as { message?: string } | null)?.message || L(35)); }
  finally { settingsSaving = false; settingsSig = ""; render(); }
};
const buildReminder = (it: SessionItem): string => `${L(28)} "${it.title}" ${fmtK(it[K_LCT])}/${fmtK(getLim(it))} (>${((num(it[K_RCT]) || 31e4) / 1e3) | 0}k); ${tr("Context nearly full — wrap up or run /compact.|上下文接近上限，请收尾或执行 /compact。")}`;
const setFilterTab = (next: FilterTab, focus = false): void => { if (filterTab === next) return; filterTab = next; ++pollSeq; lastDigest = ""; render(); if (focus) D.querySelector<HTMLElement>(`[data-a="tab"][data-i="${next}"]`)?.focus(); void refreshSnapshot(true, false); };

const ACT: Record<string, (id: string, ev: MouseEvent) => unknown> = {
  ci: (id, ev) => { ev.preventDefault(); return copyCid(id); },
  ref: async () => (await ensureConnected()) && void refreshSnapshot(true, true),
  aut: () => { (autoRefresh = !autoRefresh) ? scheduleNextPoll() : cancelPoll(); render(); },
  cfg: () => { settingsOpen = !settingsOpen; settingsSig = ""; render(); },
  cls: () => { inspectorDismissed = true; userSelectedId = null; render(); },
  thm: (id) => {
    const next = parseTheme(id);
    const revert = (): void => {
      const accepted = parseTheme(snapshot?.[K_US]?.[K_TH]);
      themePref = accepted; bridge.setThemePreference?.(accepted); syncThemeUi(); flashMicro(L(35));
    };
    themePref = next; bridge.setThemePreference?.(next); syncThemeUi();
    if (!canCallTools) return;
    const g = ++themeSeq; themeLocked = g;
    void uiAct({ action: K_SP, [K_TH]: next }).then((r) => {
      const sc = r?.[K_SC2] as SetPrefsPayload | undefined;
      if (r?.[K_ERR] || !sc?.[K_US]) { if (themeSeq === g) revert(); return; }
      if (snapshot) { const curUs = snapshot[K_US] || (snapshot[K_US] = {}); curUs[K_TH] = sc[K_US][K_TH] ?? next; }
    }).catch(() => { if (themeSeq === g) revert(); }).finally(() => { if (themeLocked === g) themeLocked = 0; });
  },
  att: () => { attentionOnly = !attentionOnly; render(); },
  svs: saveSettings, csp: (p) => p && copyText(p, L(1)), tab: (id) => id && setFilterTab(id as FilterTab),
  aho: toggleAutoHandoff,
  row: (id) => {
    if (!id) return;
    userSelectedId = id; inspectorDismissed = false;
    if (!openTrays.has(id)) openTrays.set(id, "overview");
    render();
    if (typeof window < "u" && window.innerWidth < 960) {
      const rm = typeof window.matchMedia === "function" && window.matchMedia("(prefers-reduced-motion:reduce)")?.matches;
      ui?.insp?.scrollIntoView?.({ block: "start", behavior: rm ? "auto" : "smooth" });
    }
    maybePreloadHeroOverview();
  },
  dst: runDistill, cdp: (id) => ACT.csp(cDist.get(id)?.[K_SN] || "", {} as MouseEvent),
  up: (id) => prepareOrLaunch(id, false), ul: (id) => prepareOrLaunch(id, true),
  dis: (id) => { if (!id) { errorText = ""; return render(); } cancelAutoCmp(); if (snapshot && pg()?.[K_GID] === id) { delete snapshot[K_PG]; render(); } recAct("dismiss_grant", id, {}); },
  ask: (id) => { confirmSendId = id || null; render(); },
};
onD("click", async (ev) => {
  const el = (ev.target as Element | null)?.closest?.<HTMLElement>("[data-a]"); if (!el) return; ev.stopPropagation();
  const { a = "", i: id = "" } = el.dataset;
  if (a.startsWith("t-") && id) return openTray(id, a.slice(2) as TrayTab);
  if (ACT[a]) return ACT[a](id, ev);
  if (/^c[cp]?c$/.test(a)) { const m = a === "cc" ? "/compact" : (a === "ccc" ? handoffCard : pg())?.[K_CC]; return m && cpCompact(m); }
  if (/^[cr][01]$/.test(a)) { const isIn = a[1] === "0", isCmp = a[0] === "c", g = isIn ? handoffCard : pg(); return g && executeDispatch(g, isCmp ? "manual_compact" : "manual_handoff", isIn, isCmp); }
  const it = findSession(id); if (!it) return;
  if (a === "crm") void copyText(buildReminder(it), L(8));
  else if (a === "csr") void copyText(`${L(it.is_side_question ? 30 : 29)} ${it.agent_name || it.title} (${id}) ${fmtK(it[K_LCT])}: ${tr("Context nearly full — start a new chat with handoff note.|上下文接近上限，请携带接续说明开启新会话。")}`, L(1));
  else if (a === "yes" && !it[K_IS]) {
    confirmSendId = null; const msg = buildReminder(it);
    if (canDirectMsg(it)) try { if (!(await sendTxt(msg))?.[K_ERR]) return flashMicro(tr("✓ Sent|✓ 已发送")); } catch {}
    await copyText(msg, L(8)); render();
  }
});
onD("keydown", (ev) => {
  if (ev.key === "Escape") {
    if (settingsOpen) { settingsOpen = false; render(); return; }
    if (confirmSendId || userSelectedId || !inspectorDismissed) {
      confirmSendId = userSelectedId = null; inspectorDismissed = true; render();
    }
    return;
  }
  const el = (ev.target as Element | null)?.closest?.<HTMLElement>("[data-a]"); if (!el) return;
  if (/^(Enter| )$/.test(ev.key) && el.dataset.a === "row") { ev.preventDefault(); ACT.row(el.dataset.i || "", {} as MouseEvent); }
  else if (/^Arrow(Left|Right)$/.test(ev.key) && el.dataset.a === "tab") { ev.preventDefault(); setFilterTab(FIDS[(FIDS.indexOf(filterTab) + (ev.key === "ArrowRight" ? 1 : 2)) % 3], true); }
  else if (/^Arrow(Left|Right|Up|Down)$/.test(ev.key) && el.dataset.a === "thm") { ev.preventDefault(); const idx = M.max(0, THS.indexOf(parseTheme(el.dataset.i))), nIdx = (idx + (/^Arrow(Right|Down)$/.test(ev.key) ? 1 : 2)) % 3; ACT.thm(THS[nIdx], {} as MouseEvent); uThBtns[nIdx]?.focus?.(); }
});

const canForceDb = (): boolean => !D.hidden && viewMode === DB && canCallTools;
const forceNow = (): void => { const t = now(); if (t - lastForceTs < 250) { if (typeof scheduleNextPoll === "function") scheduleNextPoll(); return; } lastForceTs = t; void refreshSnapshot(true, false); };
const kickRelay = (): void => { if (viewMode === HC) { if (handoffCard && !handoffCard.blocked) maybeAutoRelay(handoffCard, true); } else if (pg()) maybeAutoRelay(pg(), false); };
const syncNow = (): number | void => {
  if (D.hidden) { cancelPoll(); return 0; }
  pollErrors = 0; kickRelay();
  if (viewMode === DB && canCallTools) { pollMs = nextPollMs(); forceNow(); }
};
let obsRo: ResizeObserver | null = null, obsIo: IntersectionObserver | null = null;
function setupRevealObservers(): void {
  onD("visibilitychange", syncNow);
  onD("pointerenter", () => { if (canForceDb() && now() - lastSyncTs > 500) forceNow(); }, { passive: true });
  const dim = (): boolean => DE.clientWidth > 0 && DE.clientHeight > 0;
  let col = !dim(), was = !col;
  if (typeof ResizeObserver < "u") {
    obsRo = new ResizeObserver((es) => { const r = es.at(-1)?.contentRect, vis = r ? r.width > 0 && r.height > 0 : dim(); if (col && vis && canForceDb()) forceNow(); col = !vis; });
    obsRo.observe(DE);
  }
  if (typeof IntersectionObserver < "u") {
    obsIo = new IntersectionObserver((es) => { const vis = !!es.at(-1)?.isIntersecting; if (!was && vis && canForceDb()) forceNow(); was = vis; }, { threshold: 0 });
    obsIo.observe(DE);
  }
}

const syncLoc = (r: unknown): number => { const p = !langLocked && r ? parseLoc(r) : ""; return p && p !== lang ? ((DE.lang = lang = p), 1) : 0; };
bridge.ontoolinput = (p) => { const args = p?.arguments as Record<string, unknown> | undefined; const c = typeof args?.[K_CID] === "string" ? args[K_CID].trim() : ""; if (c) ownerCid = c; if (!snapshot && viewMode === DB) { loadingInitial = true; render(); } };
bridge.ontoolresult = (result) => {
  if (result?.[K_ERR]) { errorText = L(27); loadingInitial = false; return render(); }
  const sc = result?.[K_SC2] as (SnapshotData & PendingGrant) | undefined, m = sc?.mode;
  if (sc && (m === HC || m === HB)) {
    viewMode = HC; handoffCard = sc; if (sc[K_CID]) ownerCid = sc[K_CID]; syncLoc(sc.lang);
    if (typeof sc[K_AAH] === "boolean") allowAutoHandoff = sc[K_AAH];
    handoffStatus = m === HB ? "blocked" : sc[K_AAH] && sc.auto_fire !== false && !sc.acp_proxy_active ? "pending" : "manual";
    loadingInitial = false; cancelPoll(); render(); if (m === HC) maybeAutoRelay(sc, true);
  } else if (sc && m === K_SN0) {
    viewMode = DB; loadingInitial = false; errorText = ""; lastSyncTs = now(); ++pollSeq;
    if (sc[K_SM] !== undefined) serverMs = M.max(0, rd(num(sc[K_SM])));
    scheduleNextPoll(); if (!(sc.unchanged || (sc[K_DIG] && sc[K_DIG] === lastDigest && snapshot))) { applySnapshot(sc); render(); maybePreloadHeroOverview(); }
  }
};

const syncHostContext = (ctx: HostContext | null | undefined): void => { if (syncLoc(ctx?.locale)) render(); };
const persistHostTheme = (ht: "light" | "dark"): void => {
  if (!canCallTools || ht === lastHostTheme) return;
  const prev = lastHostTheme; lastHostTheme = ht;
  const g = ++hostThemeSeq; hostThemeLocked = g;
  void uiAct({ action: K_SP, [K_LHT]: ht })
    .then((r) => { if (r?.[K_ERR] && hostThemeSeq === g) lastHostTheme = prev; })
    .catch(() => { if (hostThemeSeq === g) lastHostTheme = prev; })
    .finally(() => { if (hostThemeLocked === g) hostThemeLocked = 0; });
};
bridge.onhostthemechanged = persistHostTheme;

bridge.onhostcontextchanged = (ctx, fullCtx) => { syncHostContext(fullCtx || ctx); if ((ctx?.containerDimensions || ctx?.displayMode) && canForceDb()) forceNow(); };
bridge.onteardown = () => { cancelPoll(); cancelAutoCmp(); obsRo?.disconnect(); obsIo?.disconnect(); return {}; };

const ensureConnected = async (): Promise<boolean> => {
  if (bridge.isConnected?.()) return canCallTools;
  try {
    await bridge.connect(); syncHostContext(bridge.getHostContext());
    const caps = bridge.getHostCapabilities();
    canMessage = !!caps?.message; canCallTools = !!caps?.serverTools;
    const ht = bridge.getResolvedHostTheme?.(); if (ht) persistHostTheme(ht);
    Object.assign(DE.dataset, { canMsg: S(+canMessage), ct: S(+canCallTools) });
    errorText = ""; render(); scheduleNextPoll(); kickRelay(); maybePreloadHeroOverview(); return canCallTools;
  } catch (err: unknown) { errorText = `${(err as { message?: unknown } | null)?.message || err}`; loadingInitial = false; render(); return false; }
};

const shouldSkipBootRefresh = (): boolean => !bootOverridden && !!(boot && boot.mode === K_SN0 && typeof boot.bootTs === "number" && now() - boot.bootTs < 2500);
const bootPanel = async (): Promise<void> => {
  setupRevealObservers();
  bridge.setThemePreference?.(themePref);
  if (snapshot) applySnapshot(snapshot, false);
  if (!bootOverridden && boot?.mode === K_SN0) saveCachedSnap(boot, typeof boot.bootTs === "number" ? boot.bootTs : now());
  render();
  if ((await ensureConnected()) && viewMode === DB && !shouldSkipBootRefresh()) { await refreshSnapshot(true, false); if (typeof maybePreloadHeroOverview === "function") maybePreloadHeroOverview(); }
};
void bootPanel();
