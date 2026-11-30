// Thin standalone MCP App wrapper for Context Radar (bridge, polling, SWR, header, inline handoff card).
// Delegates the dashboard UI to mountContextView() in ./context-view.ts.

import { App, type HostContext, type ThemePreference, type ToolCallResult } from "./kit/bridge.ts";
import { createHostRpcGate, type HostRpcCallOptions } from "./rpc-gate.ts";
import {
  buildRelayHelpers, canAutoRelayGrant, cl, createDomKit, dispatchGrantRelay, getHero, getLiveDot, hd, L,
  mountContextView, num, parseHostTheme, parseLoc, parseTheme, setCh, setCls, setTxt, tr,
  type ContextLogicalTool, type ContextSnapshotData, type ContextToolResult, type ContextViewHandle,
  type ContextViewHost, type LangCode, type PendingGrant, type SessionItem, type UiMessageResponse,
} from "./context-view.ts";

type TimerHandle = ReturnType<typeof setTimeout>;
type BootWindow = Window & { __CONTEXT_RADAR_BOOT__?: ContextSnapshotData | null };
interface CachedSnap { v: number; savedAt: number; data: ContextSnapshotData; }

const D = document, DE = D.documentElement, M = Math, S = String, now = Date.now;
const st = (fn: (...a: unknown[]) => void, ms?: number): TimerHandle => setTimeout(fn, ms);
const ct = (i: TimerHandle | null | undefined): void => { if (i != null) clearTimeout(i); };
const onD = <K extends keyof DocumentEventMap>(e: K, f: (ev: DocumentEventMap[K]) => void, o?: AddEventListenerOptions): void => D.addEventListener(e, f, o);
const bridge = App({ name: "context-radar-mcp", version: "1.0.0" }, {}, { autoResize: true });
const boot = typeof window < "u" ? (window as BootWindow).__CONTEXT_RADAR_BOOT__ ?? null : null;
const kit = createDomKit(D);
const { h, dv, sp, hd0, hdv, bt, sv, mkEmb } = kit;
const { mkId, relayNotes, relayBtns } = buildRelayHelpers(kit);

const K_SN0 = "snapshot", K_SP = "set_prefs", K_ERR = "isError", K_DIG = "digest", K_SM = "server_ms";
const K_CID = "conversation_id", K_HCID = "handoff_conversation_id", K_AAH = "allow_auto_handoff", K_RSC = "running_subagent_count";
const K_CC = "compact_command", K_CS = "compact_status", K_PG = "pending_grant", K_GA = "generated_at";
const K_ST = "settings", K_US = "ui_settings", K_PI = "poll_interval_sec", K_TH = "theme", K_LHT = "last_host_theme";
const HC = "handoff_card", HB = "handoff_blocked", DB = "dashboard", K_SNAP_LS = "cr_snap_v1";

const ls0 = (v?: string): string | null | undefined => { try { if (v) localStorage.setItem("cr_lang", v); else return localStorage.getItem("cr_lang"); } catch {} return undefined; };
const p0 = ls0(), pLang = p0 === "en" || p0 === "zh-CN" ? p0 : "";
let langLocked = !!(pLang || boot?.settings?.lang);
let lang: LangCode = (pLang || parseLoc(boot?.settings?.lang) || parseLoc(typeof navigator < "u" ? navigator.language : "") || parseLoc(boot?.lang) || "en") as LangCode;
DE.lang = lang;

let viewMode: string = boot?.view === "handoff" ? HC : DB;
const loadCachedSnap = (): CachedSnap | null => {
  try {
    const raw = typeof localStorage < "u" ? localStorage.getItem(K_SNAP_LS) : null;
    if (!raw) return null;
    const p = JSON.parse(raw) as Partial<CachedSnap>, d = p?.data;
    const validSess = (x: unknown): boolean => !!x && typeof x === "object" && typeof (x as SessionItem).id === "string" && typeof (x as SessionItem).title === "string";
    if (p?.v === 1 && typeof p.savedAt === "number" && Number.isFinite(p.savedAt) && d && typeof d === "object" && d.mode === K_SN0 && Array.isArray(d.sessions) && d.sessions.every(validSess) && (!d.orphan_subagents || Array.isArray(d.orphan_subagents))) {
      return p as CachedSnap;
    }
  } catch {}
  return null;
};
const saveCachedSnap = (snap: ContextSnapshotData | null, ts = now()): void => {
  if (viewMode !== DB || !snap || snap.mode !== K_SN0) return;
  try {
    if (typeof localStorage < "u") {
      const rest: ContextSnapshotData = { ...snap };
      delete rest[K_PG]; if (snap[K_PG]) delete rest[K_DIG];
      localStorage.setItem(K_SNAP_LS, JSON.stringify({ v: 1, savedAt: ts, data: rest }));
    }
  } catch {}
};

const cachedBoot = viewMode === DB ? loadCachedSnap() : null;
const bootOverridden = !!(viewMode === DB && cachedBoot && (!boot || boot.mode !== K_SN0 || cachedBoot.savedAt > (boot.bootTs ?? 0)));
let snapshot: ContextSnapshotData | null = bootOverridden ? cachedBoot!.data : boot?.mode === K_SN0 ? boot : null;
let lastDigest = snapshot?.[K_DIG] || "";
let handoffCard: PendingGrant | null = null, handoffStatus = "pending", loadingInitial = viewMode === DB ? !snapshot : true;
let refreshing = false, autoRefresh = true, allowAutoHandoff = snapshot?.[K_ST]?.[K_AAH] ?? true;
let errorText = "", canMessage = false, canCallTools = false, ownerCid = "", copiedId: string | null = null, microMsg = "";
let ewmaRttMs: number | null = null, serverMs: number | null = snapshot?.[K_SM] ?? null, pollMs = 1e3, unchangedHits = 0, pollErrors = 0;
let lastSyncTs = !bootOverridden && boot?.mode === K_SN0 ? now() : 0, lastForceTs = 0, spinTimer: TimerHandle | null = null, showSpinner = false;
let mountedMode = "", lastHandoffSig = "";
let themePref: ThemePreference = parseTheme(snapshot?.[K_US]?.[K_TH] ?? (boot as { theme?: unknown } | null)?.theme);
let lastHostTheme: "light" | "dark" = parseHostTheme(snapshot?.[K_US]?.[K_LHT] ?? (boot as { lastHostTheme?: unknown } | null)?.lastHostTheme);
let hostThemeLocked = 0, hostThemeSeq = 0;
let inFlightPoll = false, queuedForce = false, pollSeq = 0, inFlightSeq = 0, pollTimer: TimerHandle | null = null, microTimer: TimerHandle | null = null, copiedTimer: TimerHandle | null = null, autoCmpTimer: TimerHandle | null = null;
const attemptedGrants = new Set<string>();

let uDot!: HTMLElement, uSwp!: HTMLElement, uMi!: HTMLElement, uMt!: HTMLElement, uAb!: HTMLElement, uGear!: HTMLElement, uRb!: HTMLElement, uRi!: SVGSVGElement;
let uHl!: HTMLElement, dashWrap!: HTMLElement, viewRoot!: HTMLElement, viewHandle: ContextViewHandle | null = null;

const setViewAttr = (v: string): void => { if (DE.dataset) DE.dataset.view = v; DE.setAttribute?.("data-view", v); };
if (viewMode === HC) setViewAttr("handoff");

const rpcGate = createHostRpcGate({
  callServerTool: (params, opts) => bridge.callServerTool(params, opts),
  now: () => performance.now(),
  scheduler: { setTimeout: (fn, ms) => st(fn, ms), clearTimeout: (h) => ct(h as TimerHandle) },
});
const callTool = <T = ToolCallResult>(name: string, args: Record<string, unknown>, opts?: HostRpcCallOptions): Promise<T & { superseded?: boolean; elapsedMs?: number }> =>
  rpcGate.callTool<T>(name, args, opts);
const uiAct = (args: Record<string, unknown>, opts?: HostRpcCallOptions) => callTool<ToolCallResult & { isError?: boolean; content?: Array<{ text?: string }> }>("context_radar_ui_action", args, opts);
const sendTxt = (text: string, meta?: Record<string, unknown>): Promise<UiMessageResponse> =>
  bridge.request<UiMessageResponse>("ui/message", { role: "user", content: [{ type: "text", text }], ...(meta ? { _meta: meta } : {}) }, { timeoutMs: 3e4 });

const mapTool = (logical: ContextLogicalTool, args: Record<string, unknown>, opts?: { timeout?: number; background?: boolean }): Promise<ContextToolResult<unknown>> => {
  const rpcOpts: HostRpcCallOptions = { timeout: opts?.timeout, lane: opts?.background ? "preload" : "priority" };
  if (logical === "turns") return callTool<ContextToolResult<unknown>>("context_radar_turns", args, rpcOpts);
  if (logical === "hotspots") return callTool<ContextToolResult<unknown>>("context_radar_hotspots", args, rpcOpts);
  if (logical === "prepare_handoff") return callTool<ContextToolResult<unknown>>("radar_prepare_handoff", args, rpcOpts);
  return uiAct({ action: logical, ...args }, rpcOpts) as Promise<ContextToolResult<unknown>>;
};

const copyText = async (text: string, okMsg?: string): Promise<boolean> => {
  let ok = false;
  try { await navigator.clipboard.writeText(text); ok = true; } catch {
    const ta = h("textarea", "", { s: "position:fixed;opacity:0" }); ta.value = text; D.body.appendChild(ta); ta.select();
    try { ok = D.execCommand("copy"); } catch {} ta.remove();
  }
  flashMicro(ok ? okMsg || "" : L(27, lang));
  return ok;
};

const flashMicro = (msg: string): void => {
  if (!msg) return;
  microMsg = msg; render();
  ct(microTimer);
  microTimer = st(() => { microMsg = ""; render(); }, 2200);
};

const cancelAutoCmp = (): void => { if (autoCmpTimer !== null) { ct(autoCmpTimer); autoCmpTimer = null; } };
const isHandoffLocked = (): boolean => /^(sen|com|old)/.test(handoffStatus);

const viewHost: ContextViewHost = {
  doc: D,
  embedded: false,
  isHidden: () => D.hidden,
  callTool: mapTool,
  sendMessage: sendTxt,
  copyText,
  requestRefresh: async (fresh = true) => { if (await ensureConnected()) await refreshSnapshot(fresh, fresh); },
  onFilterChange: () => { ++pollSeq; lastDigest = ""; },
  onThemeChange: (next) => { themePref = next; bridge.setThemePreference?.(next); },
  onPrefsSaved: (sc) => {
    const us = sc?.[K_US]; if (!us) return;
    allowAutoHandoff = !!us[K_AAH];
    const nl = parseLoc(us.lang); nl ? ((DE.lang = lang = nl), (langLocked = true), ls0(lang)) : (langLocked = false);
    ++pollSeq; lastDigest = ""; scheduleNextPoll();
  },
  onMicroMsg: (m) => flashMicro(m),
  onSettingsToggle: (open) => { cl(uGear, "on", open); uGear?.setAttribute("aria-expanded", S(open)); },
  onClearError: () => { errorText = ""; },
};

function ensureDashboardMount(root: HTMLElement): void {
  setViewAttr(DB);
  if (mountedMode === DB && viewHandle) return;
  mountedMode = DB;
  const [emb, dot] = mkEmb();
  uDot = dot; uSwp = hdv("swp"); uMi = hd0("span", "mi e"); uMt = sp("s t3 e"); uAb = bt("id ct0", "aut", "");
  uGear = bt("ib ct0", "cfg", sv(14, ["M8 5a3 3 0 1 0 0 6 3 3 0 0 0 0-6Z", "M8 1.5v1.8M8 12.7v1.8M1.5 8h1.8M12.7 8h1.8"]));
  uRi = sv(14, ["M13 8a5 5 0 1 1-1.3-3.4M13 2.5v2.6h-2.6"]); uRb = bt("ib", "ref", uRi);
  const hdEl = h("header", "hd", 0, emb, h("h1", "wm", 0, "Context Radar"), dv("r f", uMi, uMt), dv("r k", uAb, uGear, uRb), uSwp);
  viewRoot = dv("c");
  dashWrap = dv("c sh", hdEl, viewRoot);
  setCh(root, [dashWrap]);
  viewHandle = mountContextView(viewRoot, viewHost);
}

function ensureHandoffMount(root: HTMLElement): void {
  setViewAttr("handoff");
  if (mountedMode === HC && uHl) return;
  viewHandle?.destroy(); viewHandle = null; lastHandoffSig = ""; mountedMode = HC;
  uHl = dv("cr-ho"); setCh(root, [uHl]);
}

function patchHandoffView(): void {
  const c = handoffCard, sig = c ? S([lang, c.mode, c.blocked, c.grant_id, handoffStatus, c[K_HCID], c[K_CS], c[K_RSC], copiedId, microMsg, canCallTools]) : lang;
  if (sig === lastHandoffSig) return;
  lastHandoffSig = sig;
  if (!c) return setCh(uHl, [dv("cd em", mkEmb(0, 1)[0], dv("", L(0, lang)))]);
  const card = (dc: string | 0, tt: string, bc: string, bt0: string, ns: HTMLElement[], as: HTMLElement[]): HTMLDivElement =>
    dv("cd", dv("jb", dv("r f", mkEmb(dc)[0], sp("wm e", tt), mkId(c[K_CID], lang, copiedId, 1)), sp(`cr-pill ${bc}`, bt0)), ns.length ? dv("c g4 t2", ...ns) : null, as.length ? dv("ac je bt0 abg", ...as) : null);
  if (c.mode === HB || c.blocked) return setCh(uHl, [card(0, L(13, lang), "in", L(3, lang), (c.reasons || []).map((r) => dv("wr", `· ${r}`)), [])]);
  const rs = num(c[K_RSC]), done = handoffStatus === "sent" || handoffStatus === "compacted", isCmp = c.kind === "compact", rL = L(isCmp ? 10 : 5, lang);
  const [bCls, bTxt] = ({ sending: ["wn", rL], sent: ["ok", L(15, lang)], compacted: ["ok", L(16, lang)], old: ["ok", L(14, lang)] } as Record<string, [string, string]>)[handoffStatus] ||
    ["in", handoffStatus === "pending" && c[K_AAH] ? rL : rs > 0 ? (lang === "zh-CN" ? `${rs} 个子代理运行中` : `${rs} subagent${rs === 1 ? "" : "s"} running`) : L(4, lang)];
  const canA = !c[K_HCID] && !isHandoffLocked() && canCallTools && !!c.grant_id;
  const acts: HTMLElement[] = [...relayBtns(c, lang, true, canA && !!c[K_CC], canA), ...(microMsg ? [sp("mi", microMsg)] : [])];
  setCh(uHl, [card(done ? "run" : "wait", isCmp ? L(17, lang) : L(42, lang), bCls, bTxt, relayNotes(c, lang, copiedId, c.scratch_note_path), acts)]);
}

function render(): void {
  const root = D.getElementById("app"); if (!root) return;
  if (viewMode === HC) { ensureHandoffMount(root); return patchHandoffView(); }
  ensureDashboardMount(root);
  const pollSec = M.round(pollMs / 1e3), clk = snapshot ? new Date(S(snapshot[K_GA] || "")).toTimeString().slice(0, 8).replace("Invalid ", "—") : loadingInitial ? L(0, lang) : "—";
  const hero = getHero(snapshot), mains = snapshot?.sessions || [];
  setCls(uDot, `dt ${errorText ? "err" : hero ? getLiveDot(hero) : mains.some((x) => x.is_active) ? "run" : "idle"}`);
  uRb.setAttribute("aria-label", L(20, lang)); hd(uMi, !microMsg); if (microMsg) setTxt(uMi, microMsg);
  setTxt(uMt, clk);
  const durTxt = pollSec < 60 ? `${pollSec}${tr("s| 秒", lang)}` : `${M.floor(pollSec / 60)}${tr("m| 分钟", lang)}`;
  uAb.title = uMt.title = uRb.title = `${clk} · ${durTxt} · ${serverMs ?? "—"}/${ewmaRttMs ?? "—"}ms`;
  cl(uRi, "spn", showSpinner);
  setTxt(uAb, autoRefresh ? `${L(37, lang)} · ${durTxt}` : tr("Manual|手动", lang)); cl(uAb, "ac", autoRefresh);
  hd(uSwp, !(loadingInitial || (refreshing && !snapshot)));
  uGear.setAttribute("aria-label", L(31, lang));
  viewHandle?.update({ lang, snapshot, childError: errorText, loadingInitial, canCallTools, canMessage, ownerCid, themePref });
}

function maybeAutoInline(p: PendingGrant | null | undefined): void {
  const mode = canAutoRelayGrant({ p, isInline: true, canMessage, canCallTools, hidden: D.hidden, snapshot, ownerCid, allowAutoHandoff, attemptedGrants });
  if (!mode || !p?.grant_id) return;
  const gid = p.grant_id, isCmp = mode === "auto_compact";
  attemptedGrants.add(gid);
  const run = () => void dispatchGrantRelay({
    grant: p, claimMode: mode, isInline: true, isCmp, lang, canMessage, canCallTools, ownerCid, snapshot,
    callTool: mapTool, sendMessage: sendTxt, copyText, flash: flashMicro,
    onClaimed: () => { handoffStatus = "sending"; render(); },
    onInlineState: (status, hcid) => { handoffStatus = status; if (hcid && handoffCard) handoffCard[K_HCID] = hcid; },
    onDone: () => render(),
  });
  if (!isCmp) return run();
  cancelAutoCmp();
  autoCmpTimer = st(() => {
    autoCmpTimer = null;
    if (!handoffCard || handoffCard.grant_id !== gid || handoffCard.claimed || handoffCard[K_CS] || handoffCard[K_HCID] || isHandoffLocked()) return;
    if (D.hidden) { attemptedGrants.delete(gid); return; }
    run();
  }, 1500);
}

function applySnapshot(snap: ContextSnapshotData, persist = true): void {
  if (typeof snap[K_ST]?.[K_AAH] === "boolean") allowAutoHandoff = snap[K_ST][K_AAH];
  if (!langLocked && snap[K_ST]?.lang) { const p = parseLoc(snap[K_ST].lang); if (p) DE.lang = lang = p; }
  if (snap[K_US]?.[K_TH]) { themePref = parseTheme(snap[K_US][K_TH]); bridge.setThemePreference?.(themePref); }
  if (!hostThemeLocked && snap[K_US]?.[K_LHT]) lastHostTheme = parseHostTheme(snap[K_US][K_LHT]);
  if (snap[K_DIG]) lastDigest = snap[K_DIG];
  snapshot = snap;
  if (persist) saveCachedSnap(snap);
}

const nextPollMs = (): number => {
  if (D.hidden) return 0;
  const f = num(snapshot?.[K_US]?.[K_PI]);
  if (f > 0) return f * 1e3;
  const b = ewmaRttMs !== null ? M.max(1e3, M.min(15e3, M.round(ewmaRttMs * 3))) : 1e3;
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
  cancelPoll(); inFlightPoll = true; const seq = ++pollSeq; inFlightSeq = seq; ct(spinTimer); spinTimer = null;
  if (force || !snapshot) { refreshing = true; spinTimer = st(() => { if (refreshing && inFlightSeq === seq && pollSeq === seq) { showSpinner = true; render(); } }, 150); }
  const t0 = performance.now();
  try {
    const snapArgs = viewHandle?.getSnapshotArgs() ?? { limit: 25, show_history: false, include_archived: false };
    const args: Record<string, unknown> = { action: K_SN0, ...snapArgs };
    if (force) args.fresh = true; else if (lastDigest) args.if_digest = lastDigest;
    const res = await callTool("context_radar_overview", args, { timeout: 15e3, lane: "poll", isStale: () => D.hidden || viewMode !== DB || seq !== pollSeq });
    if (res?.superseded || seq !== pollSeq) return;
    const sc = res?.structuredContent as ContextSnapshotData | undefined, srvMs = M.max(0, M.round(num(sc?.[K_SM]))), elapsed = typeof res?.elapsedMs === "number" ? res.elapsedMs : performance.now() - t0, netRtt = M.max(0, M.round(elapsed - srvMs));
    serverMs = srvMs; ewmaRttMs = ewmaRttMs === null ? netRtt : M.round(ewmaRttMs * .65 + netRtt * .35);
    pollErrors = 0; lastSyncTs = now(); ct(spinTimer); spinTimer = null; showSpinner = false;
    const finish = (): void => { refreshing = false; showSynced ? flashMicro(L(39, lang)) : render(); };
    if (res?.[K_ERR]) { errorText = L(27, lang); refreshing = false; render(); }
    else if (sc?.unchanged || (sc?.[K_DIG] && sc[K_DIG] === lastDigest && snapshot)) {
      const hadErr = !!errorText; unchangedHits += 1; errorText = "";
      if (sc?.[K_GA] && snapshot) snapshot[K_GA] = sc[K_GA];
      saveCachedSnap(snapshot);
      if (refreshing) finish(); else if (hadErr) render();
    } else if (sc) { applySnapshot(sc); loadingInitial = false; errorText = ""; finish(); viewHandle?.preloadHero(); }
  } catch (err: unknown) {
    if (seq !== pollSeq) return;
    pollErrors += 1; errorText = `${(err as { message?: unknown } | null)?.message || err}`; ct(spinTimer); spinTimer = null; showSpinner = false; refreshing = false; render();
  } finally {
    if (inFlightSeq === seq) {
      ct(spinTimer); spinTimer = null;
      const hadSpin = refreshing || showSpinner; refreshing = false; showSpinner = false;
      if (hadSpin) render();
      inFlightPoll = false;
      queuedForce ? ((queuedForce = false), void refreshSnapshot(true, false)) : scheduleNextPoll();
    }
  }
}

onD("click", async (ev) => {
  const el = (ev.target as Element | null)?.closest?.<HTMLElement>("[data-a]"); if (!el) return;
  const { a = "", i: id = "" } = el.dataset;
  if (a === "ref") { ev.stopPropagation(); if (await ensureConnected()) { lastForceTs = now(); void refreshSnapshot(true, true); } }
  else if (a === "aut") { ev.stopPropagation(); (autoRefresh = !autoRefresh) ? scheduleNextPoll() : cancelPoll(); render(); }
  else if (a === "cfg" && !viewRoot?.contains(el)) { ev.stopPropagation(); viewHandle?.toggleSettings(); }
  else if (viewMode === HC) {
    ev.stopPropagation();
    if (a === "ci" && id) { ev.preventDefault(); if (await copyText(id, `${L(1, lang)} ID`)) { copiedId = id; render(); ct(copiedTimer); copiedTimer = st(() => { if (copiedId === id) { copiedId = null; render(); } }, 1500); } }
    else if (a === "ccc") { const m = handoffCard?.[K_CC]; if (m) void copyText(m, `${L(1, lang)} /compact`); }
    else if (/^[cr]0$/.test(a) && handoffCard) {
      const isCmp = a[0] === "c";
      void dispatchGrantRelay({
        grant: handoffCard, claimMode: isCmp ? "manual_compact" : "manual_handoff", isInline: true, isCmp, lang, canMessage, canCallTools, ownerCid, snapshot,
        callTool: mapTool, sendMessage: sendTxt, copyText, flash: flashMicro,
        onClaimed: () => { handoffStatus = "sending"; render(); },
        onInlineState: (status, hcid) => { handoffStatus = status; if (hcid && handoffCard) handoffCard[K_HCID] = hcid; },
        onDone: () => render(),
      });
    }
  }
});
onD("keydown", (ev) => { if (ev.key === "Escape") viewHandle?.closeTransient(); });

const canForceDb = (): boolean => !D.hidden && viewMode === DB && canCallTools;
const forceNow = (): void => { const t = now(); if (t - lastForceTs < 250) { scheduleNextPoll(); return; } lastForceTs = t; void refreshSnapshot(true, false); };
const syncNow = (): number | void => { if (D.hidden) { cancelPoll(); return 0; } pollErrors = 0; viewMode === HC ? maybeAutoInline(handoffCard) : viewHandle?.kickRelay(); if (viewMode === DB && canCallTools) { pollMs = nextPollMs(); forceNow(); } };
let obsRo: ResizeObserver | null = null, obsIo: IntersectionObserver | null = null;
function setupRevealObservers(): void {
  onD("visibilitychange", syncNow);
  onD("pointerenter", () => { if (canForceDb() && now() - lastSyncTs > 500) forceNow(); }, { passive: true });
  const dim = (): boolean => DE.clientWidth > 0 && DE.clientHeight > 0;
  let col = !dim(), was = !col;
  if (typeof ResizeObserver < "u") { obsRo = new ResizeObserver((es) => { const r = es.at(-1)?.contentRect, vis = r ? r.width > 0 && r.height > 0 : dim(); if (col && vis && canForceDb()) forceNow(); col = !vis; }); obsRo.observe(DE); }
  if (typeof IntersectionObserver < "u") { obsIo = new IntersectionObserver((es) => { const vis = !!es.at(-1)?.isIntersecting; if (!was && vis && canForceDb()) forceNow(); was = vis; }, { threshold: 0 }); obsIo.observe(DE); }
}

const syncLoc = (r: unknown): number => { const p = !langLocked && r ? parseLoc(r) : ""; return p && p !== lang ? ((DE.lang = lang = p), 1) : 0; };
bridge.ontoolinput = (p) => { const args = p?.arguments as Record<string, unknown> | undefined; const c = typeof args?.[K_CID] === "string" ? args[K_CID].trim() : ""; if (c) ownerCid = c; if (!snapshot && viewMode === DB) { loadingInitial = true; render(); } };
bridge.ontoolresult = (result) => {
  if (result?.[K_ERR]) { errorText = L(27, lang); loadingInitial = false; return render(); }
  const sc = result?.structuredContent as (ContextSnapshotData & PendingGrant) | undefined, m = sc?.mode;
  if (sc && (m === HC || m === HB)) {
    viewMode = HC; handoffCard = sc; if (sc[K_CID]) ownerCid = sc[K_CID]; syncLoc(sc.lang);
    if (typeof sc[K_AAH] === "boolean") allowAutoHandoff = sc[K_AAH];
    handoffStatus = m === HB ? "blocked" : sc[K_AAH] && sc.auto_fire !== false && !sc.acp_proxy_active ? "pending" : "manual";
    loadingInitial = false; cancelPoll(); render(); if (m === HC) maybeAutoInline(sc);
  } else if (sc && m === K_SN0) {
    viewMode = DB; loadingInitial = false; errorText = ""; lastSyncTs = now(); ++pollSeq;
    if (sc[K_SM] !== undefined) serverMs = M.max(0, M.round(num(sc[K_SM])));
    scheduleNextPoll(); if (!(sc.unchanged || (sc[K_DIG] && sc[K_DIG] === lastDigest && snapshot))) { applySnapshot(sc); render(); viewHandle?.preloadHero(); }
  }
};
const syncHostContext = (ctx: HostContext | null | undefined): void => { if (syncLoc(ctx?.locale)) render(); };
const persistHostTheme = (ht: "light" | "dark"): void => {
  if (!canCallTools || ht === lastHostTheme) return;
  const prev = lastHostTheme; lastHostTheme = ht; const g = ++hostThemeSeq; hostThemeLocked = g;
  void uiAct({ action: K_SP, [K_LHT]: ht }, { lane: "preload" }).then((r) => { if (r?.[K_ERR] && hostThemeSeq === g) lastHostTheme = prev; })
    .catch(() => { if (hostThemeSeq === g) lastHostTheme = prev; }).finally(() => { if (hostThemeLocked === g) hostThemeLocked = 0; });
};
bridge.onhostthemechanged = persistHostTheme;
bridge.onhostcontextchanged = (ctx, fullCtx) => { syncHostContext(fullCtx || ctx); if ((ctx?.containerDimensions || ctx?.displayMode) && canForceDb()) forceNow(); };
bridge.onteardown = () => { cancelPoll(); cancelAutoCmp(); ct(microTimer); ct(copiedTimer); obsRo?.disconnect(); obsIo?.disconnect(); rpcGate.dispose(); viewHandle?.destroy(); return {}; };

const ensureConnected = async (): Promise<boolean> => {
  if (bridge.isConnected?.()) return canCallTools;
  try {
    await bridge.connect(); syncHostContext(bridge.getHostContext());
    const caps = bridge.getHostCapabilities();
    canMessage = !!caps?.message; canCallTools = !!caps?.serverTools;
    const ht = bridge.getResolvedHostTheme?.(); if (ht) persistHostTheme(ht);
    Object.assign(DE.dataset, { canMsg: S(+canMessage), ct: S(+canCallTools) });
    errorText = ""; render(); scheduleNextPoll();
    viewMode === HC ? maybeAutoInline(handoffCard) : (viewHandle?.kickRelay(), viewHandle?.preloadHero());
    return canCallTools;
  } catch (err: unknown) { errorText = `${(err as { message?: unknown } | null)?.message || err}`; loadingInitial = false; render(); return false; }
};

const shouldSkipBootRefresh = (): boolean => !bootOverridden && !!(boot && boot.mode === K_SN0 && typeof boot.bootTs === "number" && now() - boot.bootTs < 2500);
const bootPanel = async (): Promise<void> => {
  setupRevealObservers();
  bridge.setThemePreference?.(themePref);
  if (snapshot) applySnapshot(snapshot, false);
  if (!bootOverridden && boot?.mode === K_SN0) saveCachedSnap(boot, typeof boot.bootTs === "number" ? boot.bootTs : now());
  render();
  if ((await ensureConnected()) && viewMode === DB && !shouldSkipBootRefresh()) { await refreshSnapshot(true, false); viewHandle?.preloadHero(); }
};
void bootPanel();
