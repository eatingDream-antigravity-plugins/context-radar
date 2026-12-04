// Shared mountable Context Radar view module (standalone dashboard + Agy Deck embedded tab).
// Zero bridge/App() dependency, pure DOM createElement, scoped under .cr-scope.

export * from "./context-format.ts";
export * from "./context-relay.ts";

import {
  canDirectCid,
  FIDS,
  findSession,
  fmtK,
  getHero,
  getLim,
  L,
  num,
  parseTheme,
  roundInt,
  setCh,
  THS,
  tr,
  type AdvicePayload,
  type ContextLogicalTool,
  type ContextToolResult,
  type ContextViewHandle,
  type ContextViewHost,
  type ContextViewState,
  type CreateHandoffPayload,
  type DistillPayload,
  type FilterTab,
  type HotspotsPayload,
  type PendingGrant,
  type SessionItem,
  type SetPrefsPayload,
  type TimerHandle,
  type TrayTab,
  type TurnsPayload,
} from "./context-format.ts";
import { canAutoRelayGrant, dispatchGrantRelay } from "./context-relay.ts";
import { createPanelRenderer, type RenderState } from "./context-render.ts";

const M = Math;
const K_ERR = "isError";
const K_US = "ui_settings";

export function mountContextView(root: HTMLElement, host: ContextViewHost): ContextViewHandle {
  const doc = host.doc;
  const win = host.win ?? (typeof window === "undefined" ? undefined : window);
  const stTimer = (fn: () => void, ms: number): TimerHandle => setTimeout(fn, ms);
  const ctTimer = (i: TimerHandle | null | undefined): void => {
    if (i != null) clearTimeout(i);
  };

  const state: RenderState = {
    lang: "en",
    snapshot: null,
    errorText: "",
    loadingInitial: true,
    canCallTools: false,
    canMessage: false,
    ownerCid: "",
    themePref: "system",
    currencyCode: "auto",
    filterTab: "active",
    allowAutoHandoff: true,
    busyGrantId: null,
    copiedId: null,
    confirmSendId: null,
    userSelectedId: null,
    inspectorDismissed: false,
    loadingKey: "",
    subTrayRev: 0,
    attentionOnly: false,
    settingsOpen: false,
    settingsSaving: false,
    settingsSig: "",
    openTrays: new Map<string, TrayTab>(),
    cTurns: new Map<string, TurnsPayload>(),
    cHot: new Map<string, HotspotsPayload>(),
    cDist: new Map<string, DistillPayload>(),
    cAdv: new Map<string, AdvicePayload>(),
  };

  let themeSeq = 0;
  let themeLocked = 0;
  let destroyed = false;
  let busyToken = 0;
  let copiedTimer: TimerHandle | null = null;
  let autoCmpTimer: TimerHandle | null = null;

  const preloadedOvRev = new Map<string, string>();
  const inFlightHero = new Set<string>();
  const heroFailCounts = new Map<string, number>();
  const trayMap: Record<"turns" | "hotspots" | "advice", Map<string, unknown>> = {
    turns: state.cTurns,
    hotspots: state.cHot,
    advice: state.cAdv,
  };
  const dsReqSeq: Record<"turns" | "hotspots" | "advice", Map<string, number>> = {
    turns: new Map(),
    hotspots: new Map(),
    advice: new Map(),
  };
  const dsCommitSeq: Record<"turns" | "hotspots" | "advice", Map<string, number>> = {
    turns: new Map(),
    hotspots: new Map(),
    advice: new Map(),
  };
  const attemptedGrants = new Set<string>();

  const pg = (): PendingGrant | undefined => state.snapshot?.pending_grant;
  const isZh = (): boolean => state.lang === "zh-CN";
  const lAt = (i: number): string => L(i, state.lang);
  const trS = (e: string): string => tr(e, state.lang);
  const cancelAutoCmp = (): void => {
    if (autoCmpTimer !== null) {
      ctTimer(autoCmpTimer);
      autoCmpTimer = null;
    }
  };
  const resolveInspectTarget = (): SessionItem | null => {
    if (state.userSelectedId) {
      const f = findSession(state.snapshot, state.userSelectedId);
      if (f) return f;
    }
    return state.inspectorDismissed ? null : getHero(state.snapshot);
  };
  const canDirectMsg = (it: SessionItem | null | undefined): boolean =>
    !!(it && !it.is_subagent && canDirectCid(state.snapshot, state.canMessage, state.ownerCid, it.id, it.workspace, it.workspaces));

  const renderer = createPanelRenderer(doc, host.embedded, state, resolveInspectTarget);
  const { scopeRoot, secInsp, uSet } = renderer;
  root.replaceChildren ? root.replaceChildren(scopeRoot) : setCh(root, [scopeRoot]);

  const render = (): void => {
    if (!destroyed) renderer.render();
  };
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
      state.copiedId = cid;
      render();
      ctTimer(copiedTimer);
      copiedTimer = stTimer(() => {
        if (!destroyed && state.copiedId === cid) {
          state.copiedId = null;
          render();
        }
      }, 1500);
    }
  };

  async function executeDispatch(p: PendingGrant, claimMode: string, isCmp = false): Promise<void> {
    cancelAutoCmp();
    await dispatchGrantRelay({
      grant: p,
      claimMode,
      isInline: false,
      isCmp,
      lang: state.lang,
      canMessage: state.canMessage,
      canCallTools: state.canCallTools,
      ownerCid: state.ownerCid,
      snapshot: state.snapshot,
      callTool: host.callTool,
      sendMessage: host.sendMessage,
      copyText,
      flash: flashMicro,
      onClaimed: (gid) => {
        state.busyGrantId = gid || "pending";
        render();
      },
      onDone: () => {
        state.busyGrantId = null;
        render();
      },
    });
  }

  function maybeAutoRelay(p: PendingGrant | null | undefined): void {
    const mode = canAutoRelayGrant({
      p,
      isInline: false,
      canMessage: state.canMessage,
      canCallTools: state.canCallTools,
      hidden: host.isHidden(),
      snapshot: state.snapshot,
      ownerCid: state.ownerCid,
      allowAutoHandoff: state.allowAutoHandoff,
      attemptedGrants,
    });
    if (!mode || !p?.grant_id) return;
    const gid = p.grant_id, isCmp = mode === "auto_compact";
    attemptedGrants.add(gid);
    if (!isCmp) return void executeDispatch(p, mode, false);
    cancelAutoCmp();
    autoCmpTimer = stTimer(() => {
      autoCmpTimer = null;
      const cur = pg();
      if (destroyed || !cur || cur.grant_id !== gid || cur.claimed || cur.compact_status || cur.handoff_conversation_id) return;
      if (host.isHidden()) {
        attemptedGrants.delete(gid);
        return;
      }
      void executeDispatch(cur, mode, true);
    }, 2000);
  }

  const withBusy = async (key: string, fn: () => Promise<void>): Promise<void> => {
    if (!state.canCallTools) return;
    const token = ++busyToken;
    state.loadingKey = key;
    render();
    try {
      await fn();
    } catch {
      flashMicro(lAt(27), "er");
    } finally {
      if (!destroyed && token === busyToken) {
        state.loadingKey = "";
        render();
      }
    }
  };
  const nextDsSeq = (ds: "turns" | "hotspots" | "advice", cid: string): number => {
    const n = (dsReqSeq[ds].get(cid) ?? 0) + 1;
    dsReqSeq[ds].set(cid, n);
    return n;
  };
  const isResErr = (res: ContextToolResult | null | undefined): boolean => !res || !!res[K_ERR] || !res.structuredContent;
  const errFromRes = (res: ContextToolResult | null | undefined): string =>
    (res?.structuredContent as { error?: string } | undefined)?.error || res?.content?.[0]?.text || lAt(27);
  const commitDs = (ds: "turns" | "hotspots" | "advice", cid: string, seq: number, res: ContextToolResult | null | undefined): boolean => {
    if (isResErr(res) || seq <= (dsCommitSeq[ds].get(cid) ?? 0)) return false;
    dsCommitSeq[ds].set(cid, seq);
    trayMap[ds].set(cid, res!.structuredContent);
    return true;
  };
  const fetchOverviewDatasets = async (cid: string, background = false): Promise<{ changed: boolean; failed: boolean }> => {
    const callOpts = background ? { background: true } : undefined;
    const tSeq = nextDsSeq("turns", cid);
    let tRes: ContextToolResult | null = null, hRes: ContextToolResult | null = null;
    try { tRes = await host.callTool("turns", { conversation_id: cid, limit: 24 }, callOpts); } catch {}
    const tChanged = commitDs("turns", cid, tSeq, tRes);
    if (destroyed) return { changed: tChanged, failed: false };
    const hSeq = nextDsSeq("hotspots", cid);
    try { hRes = await host.callTool("hotspots", { conversation_id: cid, mode: "hotspots", top_k: 5 }, callOpts); } catch {}
    const hChanged = commitDs("hotspots", cid, hSeq, hRes);
    const failed = (isResErr(tRes) && tSeq === dsReqSeq.turns.get(cid)) || (isResErr(hRes) && hSeq === dsReqSeq.hotspots.get(cid));
    return { changed: tChanged || hChanged, failed };
  };
  const preloadHero = (): void => {
    if (destroyed || !state.canCallTools) return;
    const target = resolveInspectTarget();
    const cid = target?.id;
    if (!cid || inFlightHero.has(cid)) return;
    const rev = `${num(target.turns)}:${num(target.latest_context_tokens)}`;
    if (preloadedOvRev.get(cid) === rev || (heroFailCounts.get(cid) ?? 0) >= 3) return;
    inFlightHero.add(cid);
    void fetchOverviewDatasets(cid, true).then(({ changed, failed }) => {
      inFlightHero.delete(cid);
      if (destroyed) return;
      if (!failed) {
        preloadedOvRev.set(cid, rev);
        heroFailCounts.delete(cid);
      } else {
        heroFailCounts.set(cid, (heroFailCounts.get(cid) ?? 0) + 1);
      }
      if (changed) {
        state.subTrayRev += 1;
        render();
      }
    }).catch(() => {
      inFlightHero.delete(cid);
      if (!destroyed) heroFailCounts.set(cid, (heroFailCounts.get(cid) ?? 0) + 1);
    });
  };
  const loadTrayData = (cid: string, tab: TrayTab): Promise<void> | void => {
    if (tab === "overview") {
      return withBusy(`overview:${cid}`, async () => {
        const { changed, failed } = await fetchOverviewDatasets(cid);
        if (changed) state.subTrayRev += 1;
        if (failed) flashMicro(lAt(27), "er");
      });
    }
    const cfg: Record<"turns" | "hotspots" | "advice", [ContextLogicalTool, Record<string, unknown>]> = {
      turns: ["turns", { limit: 24 }],
      hotspots: ["hotspots", { mode: "hotspots", top_k: 5 }],
      advice: ["prepare_handoff", { estimated_remaining_turns: 12 }],
    };
    const [m, a] = cfg[tab];
    return withBusy(`${tab}:${cid}`, async () => {
      const seq = nextDsSeq(tab, cid);
      let res: ContextToolResult | null = null;
      try { res = await host.callTool(m, { conversation_id: cid, ...a }); } catch {}
      if (commitDs(tab, cid, seq, res)) {
        state.subTrayRev += 1;
        render();
      } else if (isResErr(res) && seq === dsReqSeq[tab].get(cid)) flashMicro(errFromRes(res), "er");
    });
  };
  const openTray = (cid: string, tab: TrayTab): Promise<void> | void => {
    state.openTrays.set(cid, tab);
    render();
    return loadTrayData(cid, tab);
  };
  const runDistill = (cid: string): Promise<void> | "" =>
    cid && withBusy(`distill:${cid}`, async () => {
      const rec = state.cHot.get(cid)?.recommended_distill_range;
      const res = await host.callTool("distill_slice", {
        conversation_id: cid,
        ...(rec?.length === 2 ? { start_step: rec[0], end_step: rec[1] } : {}),
      });
      const sc = res?.structuredContent as DistillPayload | undefined;
      if (!res?.[K_ERR] && sc?.saved_note_path) {
        state.cDist.set(cid, sc);
        state.subTrayRev += 1;
        flashMicro(lAt(34), "ok");
      } else {
        flashMicro(sc?.error || res?.content?.[0]?.text || lAt(27), "er");
      }
    });
  const prepareOrLaunch = (cid: string, launchNow: boolean): Promise<void> | "" =>
    cid && withBusy(`handoff:${cid}`, async () => {
      const sn = state.cDist.get(cid)?.saved_note_path;
      const res = await host.callTool("create_handoff", {
        kind: launchNow ? "handoff" : "compact",
        conversation_id: cid,
        auto_fire: false,
        estimated_remaining_turns: 12,
        ...(sn ? { scratch_note_path: sn } : {}),
      });
      const sc = res?.structuredContent as CreateHandoffPayload | undefined;
      if (!sc || sc.blocked || sc.mode === "handoff_blocked") {
        return flashMicro(sc?.reasons?.[0] || lAt(13), "wn");
      }
      if (state.snapshot) state.snapshot.pending_grant = sc;
      state.subTrayRev += 1;
      if (launchNow) {
        state.loadingKey = "";
        await executeDispatch(sc, "manual_handoff", false);
      } else {
        await cpCompact(sc.compact_command);
      }
    });
  const toggleAutoHandoff = async (): Promise<void> => {
    const prev = state.allowAutoHandoff, next = !prev;
    state.allowAutoHandoff = next;
    if (!next) cancelAutoCmp();
    render();
    if (!state.canCallTools) return;
    try {
      const res = await host.callTool("set_prefs", { allow_auto_handoff: next });
      const v = (res?.structuredContent as SetPrefsPayload | undefined)?.settings?.allow_auto_handoff;
      if (res?.[K_ERR] || typeof v !== "boolean") throw new Error(res?.content?.[0]?.text || lAt(27));
      state.allowAutoHandoff = v;
      flashMicro(trS(v ? "✓ On|✓ 已开启" : "✓ Off|✓ 已关闭"), "ok");
      const curPg = pg();
      if (v && curPg) {
        curPg.allow_auto_handoff = true;
        maybeAutoRelay(curPg);
      }
      render();
    } catch (e: unknown) {
      state.allowAutoHandoff = prev;
      flashMicro((e as { message?: string } | null)?.message || lAt(27), "er");
      render();
    }
  };
  const saveSettings = async (): Promise<void> => {
    if (!state.canCallTools || state.settingsSaving) return;
    const val = (k: string): string => (uSet.querySelector<HTMLInputElement | HTMLSelectElement>(`[data-s="${k}"]`)?.value || "").trim();
    const p: Record<string, unknown> = {
      fx_rate: num(val("fx_rate")),
      poll_interval_sec: num(val("poll_interval_sec")),
      bg_poll_interval_sec: Number(val("bg_poll_interval_sec")),
      allow_auto_handoff: !!uSet.querySelector<HTMLInputElement>('[data-s="allow_auto_handoff"]')?.checked,
      compact_threshold: roundInt(num(val("compact_threshold")) * (isZh() ? 1e4 : 1e3)),
    };
    if (!host.embedded) {
      p.lang = val("lang");
      p.currency_code = val("currency_code");
    }
    state.settingsSaving = true;
    state.settingsSig = "";
    render();
    try {
      const res = await host.callTool("set_prefs", p);
      const sc = res?.structuredContent as SetPrefsPayload | undefined;
      if (res?.[K_ERR] || !sc?.[K_US]) throw new Error(res?.content?.[0]?.text || lAt(35));
      if (state.snapshot) Object.assign(state.snapshot, sc);
      state.allowAutoHandoff = !!sc[K_US].allow_auto_handoff;
      state.settingsOpen = false;
      host.onSettingsToggle?.(false);
      host.onPrefsSaved?.(sc);
      flashMicro(lAt(34), "ok");
      void host.requestRefresh(true);
    } catch (e: unknown) {
      flashMicro((e as { message?: string } | null)?.message || lAt(35), "er");
    } finally {
      state.settingsSaving = false;
      state.settingsSig = "";
      render();
    }
  };
  const setFilterTab = (next: FilterTab, focus = false): void => {
    if (state.filterTab === next) return;
    state.filterTab = next;
    render();
    if (focus) scopeRoot.querySelector<HTMLElement>(`[data-a="tab"][data-i="${next}"]`)?.focus();
    host.onFilterChange?.(next);
    void host.requestRefresh(true);
  };
  const buildReminder = (it: SessionItem): string => {
    const cap = ((num(it.recommend_compact_tokens) || 31e4) / 1e3) | 0;
    const msg = trS("Context nearly full — wrap up or run /compact.|上下文接近上限，请收尾或执行 /compact。");
    return `${lAt(28)} "${it.title}" ${fmtK(it.latest_context_tokens)}/${fmtK(getLim(it, state.snapshot))} (>${cap}k); ${msg}`;
  };

  const ACT: Record<string, (id: string, ev: MouseEvent) => unknown> = {
    ci: (id, ev) => { ev.preventDefault(); return copyCid(id); },
    ref: () => void host.requestRefresh(true),
    cfg: () => {
      state.settingsOpen = !state.settingsOpen;
      state.settingsSig = "";
      host.onSettingsToggle?.(state.settingsOpen);
      render();
    },
    cls: () => { state.inspectorDismissed = true; state.userSelectedId = null; render(); },
    thm: (id) => {
      const next = parseTheme(id);
      const revert = (): void => {
        state.themePref = parseTheme(state.snapshot?.[K_US]?.theme);
        host.onThemeChange?.(state.themePref);
        renderer.syncThemeUi();
        flashMicro(lAt(35), "er");
      };
      state.themePref = next;
      host.onThemeChange?.(next);
      renderer.syncThemeUi();
      if (!state.canCallTools) return;
      const g = ++themeSeq;
      themeLocked = g;
      void host.callTool("set_prefs", { theme: next }).then((r) => {
        const sc = r?.structuredContent as SetPrefsPayload | undefined;
        if (r?.[K_ERR] || !sc?.[K_US]) {
          if (themeSeq === g) revert();
          return;
        }
        if (state.snapshot) {
          const curUs = state.snapshot[K_US] || (state.snapshot[K_US] = {});
          curUs.theme = sc[K_US].theme ?? next;
        }
      }).catch(() => { if (themeSeq === g) revert(); }).finally(() => { if (themeLocked === g) themeLocked = 0; });
    },
    att: () => { state.attentionOnly = !state.attentionOnly; render(); },
    svs: saveSettings,
    csp: (p) => p && copyText(p, lAt(1)),
    tab: (id) => id && setFilterTab(id as FilterTab),
    aho: toggleAutoHandoff,
    row: (id) => {
      if (!id) return;
      state.userSelectedId = id;
      state.inspectorDismissed = false;
      if (!state.openTrays.has(id)) state.openTrays.set(id, "overview");
      render();
      if (win && win.innerWidth < 960) {
        const rm = typeof win.matchMedia === "function" && win.matchMedia("(prefers-reduced-motion:reduce)")?.matches;
        secInsp.scrollIntoView?.({ block: "start", behavior: rm ? "auto" : "smooth" });
      }
      preloadHero();
    },
    dst: runDistill,
    cdp: (id) => ACT.csp(state.cDist.get(id)?.saved_note_path || "", {} as MouseEvent),
    up: (id) => prepareOrLaunch(id, false),
    ul: (id) => prepareOrLaunch(id, true),
    dis: (id) => {
      if (!id) {
        state.errorText = "";
        host.onClearError?.();
        return render();
      }
      cancelAutoCmp();
      if (state.snapshot && pg()?.grant_id === id) {
        delete state.snapshot.pending_grant;
        render();
      }
      if (state.canCallTools) void host.callTool("dismiss_grant", { grant_id: id }).catch(() => {});
    },
    ask: (id) => { state.confirmSendId = id || null; render(); },
  };

  const onClick = async (ev: Event): Promise<void> => {
    const el = (ev.target as Element | null)?.closest?.<HTMLElement>("[data-a]");
    if (!el || !scopeRoot.contains(el)) return;
    ev.stopPropagation();
    const { a = "", i: id = "" } = el.dataset;
    if (a.startsWith("t-") && id) return void openTray(id, a.slice(2) as TrayTab);
    if (ACT[a]) return void ACT[a](id, ev as MouseEvent);
    if (/^c[cp]?c$/.test(a)) {
      const m = a === "cc" ? "/compact" : pg()?.compact_command;
      return void (m && cpCompact(m));
    }
    if (/^[cr][01]$/.test(a)) {
      const isCmp = a[0] === "c", g = pg();
      return void (g && executeDispatch(g, isCmp ? "manual_compact" : "manual_handoff", isCmp));
    }
    const it = findSession(state.snapshot, id);
    if (!it) return;
    if (a === "crm") {
      void copyText(buildReminder(it), lAt(8));
    } else if (a === "csr") {
      const label = lAt(it.is_side_question ? 30 : 29);
      const body = trS("Context nearly full — start a new chat with handoff note.|上下文接近上限，请携带接续说明开启新会话。");
      void copyText(`${label} ${it.agent_name || it.title} (${id}) ${fmtK(it.latest_context_tokens)}: ${body}`, lAt(1));
    } else if (a === "yes" && !it.is_subagent) {
      state.confirmSendId = null;
      const msg = buildReminder(it);
      if (canDirectMsg(it) && host.sendMessage) {
        try {
          if (!(await host.sendMessage(msg))?.[K_ERR]) return flashMicro(trS("✓ Sent|✓ 已发送"), "ok");
        } catch {}
      }
      await copyText(msg, lAt(8));
      render();
    }
  };
  const onKeyDown = (ev: Event): void => {
    const kev = ev as KeyboardEvent;
    if (kev.key === "Escape") {
      if (state.settingsOpen) {
        state.settingsOpen = false;
        host.onSettingsToggle?.(false);
        render();
        return;
      }
      if (state.confirmSendId || state.userSelectedId || !state.inspectorDismissed) {
        state.confirmSendId = state.userSelectedId = null;
        state.inspectorDismissed = true;
        render();
      }
      return;
    }
    const el = (kev.target as Element | null)?.closest?.<HTMLElement>("[data-a]");
    if (!el) return;
    if (/^(Enter| )$/.test(kev.key) && el.dataset.a === "row") {
      kev.preventDefault();
      ACT.row(el.dataset.i || "", {} as MouseEvent);
    } else if (/^Arrow(Left|Right)$/.test(kev.key) && el.dataset.a === "tab") {
      kev.preventDefault();
      setFilterTab(FIDS[(FIDS.indexOf(state.filterTab) + (kev.key === "ArrowRight" ? 1 : 2)) % 3], true);
    } else if (/^Arrow(Left|Right|Up|Down)$/.test(kev.key) && el.dataset.a === "thm") {
      kev.preventDefault();
      const idx = M.max(0, THS.indexOf(parseTheme(el.dataset.i)));
      const nIdx = (idx + (/^Arrow(Right|Down)$/.test(kev.key) ? 1 : 2)) % 3;
      ACT.thm(THS[nIdx], {} as MouseEvent);
      renderer.getThemeBtns()[nIdx]?.focus?.();
    }
  };
  scopeRoot.addEventListener("click", onClick);
  scopeRoot.addEventListener("keydown", onKeyDown);

  return {
    update(next: ContextViewState) {
      if (destroyed) return;
      state.lang = next.lang;
      state.canCallTools = next.canCallTools;
      state.canMessage = next.canMessage;
      state.ownerCid = next.ownerCid ?? "";
      state.errorText = next.childError ?? "";
      state.loadingInitial = next.loadingInitial ?? !next.snapshot;
      if (next.currencyCode !== undefined) state.currencyCode = next.currencyCode;
      if (!themeLocked && next.themePref) state.themePref = next.themePref;
      if (next.snapshot && !next.snapshot.unchanged) {
        state.snapshot = next.snapshot;
        heroFailCounts.clear();
        if (typeof state.snapshot.settings?.allow_auto_handoff === "boolean") {
          state.allowAutoHandoff = state.snapshot.settings.allow_auto_handoff;
        }
        if (!themeLocked && state.snapshot[K_US]?.theme) state.themePref = parseTheme(state.snapshot[K_US].theme);
        maybeAutoRelay(state.snapshot.pending_grant);
      } else if (next.snapshot === null) {
        state.snapshot = null;
      }
      render();
      preloadHero();
    },
    getSnapshotArgs: () => ({
      limit: state.filterTab === "archived" ? 50 : 25,
      show_history: state.filterTab === "subs",
      include_archived: state.filterTab === "archived",
    }),
    toggleSettings: () => {
      state.settingsOpen = !state.settingsOpen;
      state.settingsSig = "";
      host.onSettingsToggle?.(state.settingsOpen);
      render();
    },
    closeTransient: () => {
      if (state.settingsOpen) {
        state.settingsOpen = false;
        host.onSettingsToggle?.(false);
        render();
        return true;
      }
      if (state.confirmSendId || state.userSelectedId || !state.inspectorDismissed) {
        state.confirmSendId = state.userSelectedId = null;
        state.inspectorDismissed = true;
        render();
        return true;
      }
      return false;
    },
    kickRelay: () => { if (pg()) maybeAutoRelay(pg()); },
    preloadHero,
    destroy() {
      if (destroyed) return;
      destroyed = true;
      cancelAutoCmp();
      ctTimer(copiedTimer);
      scopeRoot.removeEventListener("click", onClick);
      scopeRoot.removeEventListener("keydown", onKeyDown);
      renderer.clearNodes();
      root.replaceChildren ? root.replaceChildren() : setCh(root, []);
    },
  };
}
