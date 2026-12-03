// DOM shell construction and incremental patching for Context Radar view.

import {
  ar,
  canDirectCid,
  cl,
  clp,
  CM,
  coldKind,
  createDomKit,
  DEF_T,
  errTxt,
  FIDS,
  findSession,
  fmtAge,
  fmtClock,
  fmtDur,
  fmtK,
  fmtMoney,
  fmtMs,
  fx,
  getCold,
  getHero,
  getLim,
  getLiveDot,
  getLivePhaseBadge,
  getTriage,
  hd,
  INSP_TAB_LABELS,
  KPI_LABELS,
  L,
  num,
  pc0,
  roundInt,
  sa,
  sameWs,
  setCh,
  setCls,
  setTxt,
  shortId,
  subRunTxt,
  subTxt,
  TABS,
  THS,
  thrs,
  tr,
  type AdvicePayload,
  type ContextSnapshotData,
  type DistillPayload,
  type FilterTab,
  type HotspotItem,
  type HotspotsPayload,
  type LangCode,
  type PendingGrant,
  type SessionItem,
  type ThemePreference,
  type TrayTab,
  type TurnItem,
  type TurnsPayload,
} from "./context-format.ts";
import { buildRelayHelpers } from "./context-relay.ts";

type RowEntry = [HTMLElement, HTMLElement, HTMLElement[], HTMLElement];
type SubEntry = [HTMLElement, HTMLElement, HTMLElement, HTMLElement, HTMLElement];
type SubCache = { map: Map<string, SubEntry>; more: HTMLButtonElement | null };

const M = Math;
const S = String;

export interface RenderState {
  lang: LangCode;
  snapshot: ContextSnapshotData | null;
  errorText: string;
  loadingInitial: boolean;
  canCallTools: boolean;
  canMessage: boolean;
  ownerCid: string;
  themePref: ThemePreference;
  currencyCode: string;
  filterTab: FilterTab;
  allowAutoHandoff: boolean;
  busyGrantId: string | null;
  copiedId: string | null;
  confirmSendId: string | null;
  userSelectedId: string | null;
  inspectorDismissed: boolean;
  loadingKey: string;
  subTrayRev: number;
  attentionOnly: boolean;
  settingsOpen: boolean;
  settingsSaving: boolean;
  settingsSig: string;
  openTrays: Map<string, TrayTab>;
  cTurns: Map<string, TurnsPayload>;
  cHot: Map<string, HotspotsPayload>;
  cDist: Map<string, DistillPayload>;
  cAdv: Map<string, AdvicePayload>;
}

export interface PanelRenderer {
  scopeRoot: HTMLDivElement;
  secInsp: HTMLElement;
  uSet: HTMLDivElement;
  getThemeBtns: () => HTMLButtonElement[];
  syncThemeUi: () => void;
  render: () => void;
  clearNodes: () => void;
}

export function createPanelRenderer(
  doc: Document,
  embedded: boolean,
  st: RenderState,
  resolveInspectTarget: () => SessionItem | null
): PanelRenderer {
  const kit = createDomKit(doc);
  const { h, dv, sp, hdv, bt, mkB, sv, mkEmb } = kit;
  const { idTxt, relayNotes, relayBtns } = buildRelayHelpers(kit);
  const al = (v: string): Record<string, string> => ({ "aria-label": v });
  const isZh = (): boolean => st.lang === "zh-CN";
  const lAt = (i: number): string => L(i, st.lang);
  const trS = (e: string): string => tr(e, st.lang);
  const pg = (): PendingGrant | undefined => st.snapshot?.pending_grant;
  const canDirectMsg = (it: SessionItem | null | undefined): boolean =>
    !!(it && !it.is_subagent && canDirectCid(st.snapshot, st.canMessage, st.ownerCid, it.id, it.workspace, it.workspaces));

  let bnrPri = false;
  let bnrSig = "";
  let inspPaneSig = "";
  let inspDiagSig = "";
  let uThBtns: HTMLButtonElement[] = [];
  const rowNodes = new Map<string, RowEntry>();
  const pinNodes = new Map<string, RowEntry>();
  const subCaches = new WeakMap<HTMLElement, SubCache>();

  const patchId = (el: HTMLElement, cid: string | undefined, show: boolean, cmp = true): void => {
    if (!show || !cid) return hd(el, 1);
    hd(el, 0);
    el.dataset.i = cid;
    setCls(el, `id${st.copiedId === cid ? " ok" : ""}`);
    setTxt(el, idTxt(cid, st.lang, st.copiedId, cmp));
    el.title = cid;
  };
  const mkDetails = (raw: string): HTMLDetailsElement =>
    h("details", "edet", 0, h("summary", "", 0, lAt(36)), h("code", "", 0, raw));
  const mkSw = (lbl = ""): HTMLButtonElement =>
    bt(`sw ${CM}${st.allowAutoHandoff ? " on" : ""}`, "aho", [sp("tk", sp("th")), sp("", lbl)], "", {
      role: "switch",
      "aria-checked": S(st.allowAutoHandoff),
      title: lAt(7),
    });

  // Stable view shell inside .cr-scope
  const bDt = sp("dt"), bTt = sp("b e"), bId = bt("id", "ci", ""), bBg = sp("cr-pill in");
  const bDs = bt("ib cr-x", "dis", "×", "", al(lAt(21))), bBd = hdv("c g4 t2"), bAc = hdv("cr-call-acts");
  const bnr = h("div", "cr-call in", { h: 1 }, dv("jb f", dv("r f", bDt, bTt, bId), dv("r k", bBg, bDs)), bBd, bAc);
  const uSet = hdv("cd");

  let uEmbBar: HTMLElement | null = null;
  let uEmbSw: HTMLButtonElement | null = null;
  let uEmbGear: HTMLButtonElement | null = null;
  if (embedded) {
    uEmbSw = mkSw(lAt(6));
    const gearIcon = sv(14, ["M8 5a3 3 0 1 0 0 6 3 3 0 0 0 0-6Z", "M8 1.5v1.8M8 12.7v1.8M1.5 8h1.8M12.7 8h1.8"]);
    uEmbGear = mkB("", "cfg", [gearIcon, sp("", lAt(31))]);
    uEmbBar = dv("cr-emb-bar ct0", uEmbSw, uEmbGear);
  }

  const tabs = FIDS.map((f, i) => bt("", "tab", "", f, { role: "tab", "aria-selected": S(i === 0) }));
  const seg = h("div", "cr-seg", { role: "tablist" }, ...tabs);
  const attM = sp(""), attB = bt("cr-link", "att", ""), att = h("p", "cr-att", { h: 1 }, attM, " · ", attB);
  const mkG = (): [HTMLElement, HTMLElement, HTMLElement] => {
    const gh = h("h3", "cr-grp-hd", { h: 1 }), ls = dv("cr-list");
    return [hdv("cr-grp", gh, ls), gh, ls];
  };
  const [uPG, uPGh, uPLs] = mkG(), [uRG, uRGh, uLs] = mkG();
  const uCap = hdv("cf");
  uRG.appendChild(uCap);
  const uRail = h("aside", "cr-rail", { "aria-label": trS("Sessions|会话") }, dv("cr-rail-hd", seg, att), uPG, uRG);

  const iDt = sp("dt"), iTt = h("h2", "cr-ih-tt"), iPill = sp("cr-pill ok");
  const iX = bt("ib cr-x", "cls", "✕", "", al(lAt(21))), iSub = h("p", "cr-ih-sub");
  const figV = sp("cr-fig-v"), figOf = sp("cr-fig-of"), figPct = sp("cr-fig-pct"), figRem = sp("cr-fig-rem");
  const gtF = h("i", "cr-gt-f"), tks = [sp("cr-tk warn"), sp("cr-tk cmp"), sp("cr-tk crit")];
  const gt = h(
    "div", "cr-gt", { role: "progressbar", "aria-valuemin": 0, "aria-valuemax": 100, "aria-label": lAt(28) },
    gtF, ...tks
  );
  const legend = h("p", "cr-legend"), diagSlot = dv("c g4"), errSlot = dv("c g4");
  const kpis: Array<[HTMLElement, HTMLElement, HTMLElement]> = [];
  const kpiDl = h("dl", "cr-kpi", 0, ...KPI_LABELS.map((lb) => {
    const dtEl = h("dt", "", 0, trS(lb)), v = h("dd"), s = h("dd", "sub");
    kpis.push([v, s, dtEl]);
    return h("div", "", 0, dtEl, v, s);
  }));
  const tabBtns = TABS.map((tb, i) =>
    bt("", `t-${tb}`, trS(INSP_TAB_LABELS[i]), "", { role: "tab", "aria-selected": S(i === 0) })
  );
  const pane = h("div", "cr-pane", { role: "tabpanel" });
  const secInsp = h(
    "section", "cr-insp", { "aria-label": trS("Session details|会话详情"), "data-tone": "ok" },
    h("header", "cr-ih", 0, iDt, iTt, iPill, iX, iSub),
    dv("cr-gauge", dv("cr-fig", figV, figOf, figPct, figRem), gt, legend, diagSlot, errSlot),
    kpiDl,
    h("div", "cr-seg cr-tabs ct0", { role: "tablist" }, ...tabBtns),
    pane
  );
  const uMain = h("div", "cr-main", { "data-insp": "1" }, uRail, secInsp);
  const emP = dv(""), emB = mkB("s", "ref", lAt(20)), em = hdv("cd em", mkEmb(0, 1)[0], emP, emB);
  const scopeRoot = dv("cr-scope", uEmbBar, bnr, uSet, uMain, em);

  const renderHsRows = (hs: HotspotItem[], maxRows: number): HTMLElement[] => {
    const list = hs.slice(0, maxRows), mx = M.max(1, ...list.map((x) => num(x.delta_tokens)));
    if (!list.length) return [h("p", "t3 s", 0, trS("No records yet|暂无记录"))];
    return list.map((x) => {
      const dl = num(x.delta_tokens), pct = M.max(8, roundInt((dl / mx) * 100));
      return h(
        "div", "cr-li hs", { title: fmtK(x.context_after) },
        sp("k", `#${num(x.turn)}`), sp("c", `s${num(x.step_idx)} · ${x.cause || "—"}`),
        sp("bar", h("i", "", { s: `width:${pct}%` })), sp("v", `+${fmtK(dl)}`)
      );
    });
  };

  const renderTurnRows = (ts: TurnItem[], pk: boolean | undefined, maxRows: number, full: boolean): HTMLElement[] => {
    const list = ts.slice(0, maxRows);
    if (!list.length) return [h("p", "t3 s", 0, trS("No records yet|暂无记录"))];
    return list.map((t) => {
      const { is_checkpoint: ck, thinking_tokens: tk, response_tokens: rk, stream_tps: stp, e2e_tps: etp } = t;
      const hr = fx(t.cache_hit_rate), k = num(tk), r = num(rk), s0 = num(stp), e0 = num(etp), tt = fmtMs(t.ttft_ms);
      const money = fmtMoney(t.cost_usd, t.cost_cny, st.lang, st.snapshot, 2, pk, st.currencyCode);
      if (!full) {
        return h(
          "div", "cr-li tn", 0,
          sp("k", `#${num(t.turn)} ${fmtClock(t.time_iso)}`),
          sp("c", `${fmtK(t.context_tokens)} · ${hr}%`, t.is_cold_cache ? sp("cold", ` · ${trS("Miss|失配")}`) : ""),
          sp("v", `${tt} · ${money}`)
        );
      }
      const tkTxt = k > 0
        ? (r > 0 ? ` · ${trS("T|思")}${roundInt((k / (k + r)) * 100)}%` : ` · ${trS("thinking|思考")} ${fmtK(k)}`)
        : "";
      const spdTxt = ck ? trS("Checkpoint|压缩点") : s0 > 0 ? `${tt} · ${fx(s0)}${e0 > 0 ? `/${fx(e0)}` : ""}` : tt;
      return h(
        "div", "cr-li tn", 0,
        sp("k", `#${num(t.turn)}${ck ? "·C" : ""} ${fmtClock(t.time_iso)}`),
        sp("c", `${fmtK(t.context_tokens)}${tkTxt} · ${hr}%`, t.is_cold_cache ? sp("cold", ` · ${coldKind(t, st.lang)}`) : ""),
        sp("v", `${spdTxt} · ${money}`)
      );
    });
  };

  const buildSubTray = (it: SessionItem): HTMLDivElement => {
    const cid = it.id, tab = st.openTrays.get(cid) || "overview", pk = it.pricing_known;
    if (st.loadingKey === `${tab}:${cid}`) return dv("t2 s", lAt(0));
    if (tab === "overview") {
      const ts = st.cTurns.get(cid)?.turns || [], hs = st.cHot.get(cid)?.hotspots || [];
      return dv(
        "cr-ov",
        dv("c g4", dv("cr-sec-hd", h("h3", "", 0, trS("Top Hotspots|高占比热点")), bt("cr-link", "t-hotspots", trS("All →|全部 →"), cid)), ...renderHsRows(hs, 3)),
        dv("c g4", dv("cr-sec-hd", h("h3", "", 0, trS("Recent Turns|近期轮次")), bt("cr-link", "t-turns", trS("Turns →|逐轮 →"), cid)), ...renderTurnRows(ts, pk, 3, false))
      );
    }
    if (tab === "turns") {
      const d = st.cTurns.get(cid);
      if (!d?.turns?.length) return dv("t3 s", trS("No data|暂无数据"));
      const ts = d.turns, ch = ts.slice(0, 24).reverse(), mx = M.max(1, ...ch.map((t) => num(t.context_tokens)));
      return dv(
        "c g8",
        dv("jb s t3", sp("", `${ch.length}/${num(d.total_turns)} ${trS("turns|轮")}`)),
        dv("sk", ch.map((t) =>
          h("span", `sr${t.is_checkpoint ? " in" : t.is_cold_cache ? " er" : ""}`, {
            s: `height:${M.max(12, roundInt((num(t.context_tokens) / mx) * 100))}%`,
            title: `#${num(t.turn)} · ${fmtK(t.context_tokens)}`,
          })
        )),
        dv("c", ...renderTurnRows(ts, pk, 10, true))
      );
    }
    if (tab === "hotspots") {
      const d = st.cHot.get(cid);
      if (!d?.found) return dv("t3 s", d?.error || trS("No data|暂无数据"));
      const list = (d.hotspots || []).slice(0, 5), rec = d.recommended_distill_range;
      const spath = st.cDist.get(cid)?.saved_note_path, busy = st.loadingKey === `distill:${cid}`;
      const lead = rec?.length === 2
        ? (isZh() ? `建议精简第 ${rec[0]}–${rec[1]} 步` : `Recommended steps ${rec[0]}–${rec[1]}`)
        : "";
      return dv(
        "c",
        ...renderHsRows(list, 5),
        spath ? h("p", "ok tc s", 0, "✓ ", h("code", "m", 0, spath)) : null,
        dv(
          "cr-acts ct0",
          sp("lead", lead),
          mkB("s", "dst", busy ? lAt(0) : trS("Save digest|保存要点"), cid, { disabled: busy }),
          spath ? mkB("", "cdp", trS("Copy path|复制路径"), cid) : null
        )
      );
    }
    const d = st.cAdv.get(cid);
    if (!d?.found) return dv("t3 s", d?.reason || "—");
    const ok = !!d.gate_allowed, rs = num(it.running_subagent_count), ds = st.loadingKey === `handoff:${cid}`;
    const tg = getTriage(it, st.lang), dm = canDirectMsg(it), jc = !!it.just_compacted;
    const actionBtns: HTMLButtonElement[] = [
      mkB("", "cc", lAt(2)),
      ok ? mkB("s", "up", lAt(ds ? 0 : 22), cid, { disabled: ds }) : null,
      ok && st.canMessage && sameWs(st.snapshot?.daemon_workspace, it.workspace, it.workspaces)
        ? mkB(pc0(ok && !bnrPri), "ul", lAt(12), cid, { disabled: ds })
        : null,
      (it.suggest_compact || tg.tier === "critical") && !jc && it.is_subagent
        ? mkB("s", "csr", trS("Copy handoff note|复制接续说明"), cid)
        : null,
      (it.suggest_compact || tg.tier === "critical") && !jc && !it.is_subagent && dm
        ? (st.confirmSendId === cid
          ? mkB(pc0(!bnrPri), "yes", trS("Confirm|确认"), cid)
          : mkB(`s ${CM}`, "ask", trS("Remind|提醒"), cid))
        : null,
      (it.suggest_compact || tg.tier === "critical") && !jc && !it.is_subagent && !dm
        ? mkB("", "crm", trS("Copy reminder|复制提醒"), cid)
        : null,
    ].filter((x): x is HTMLButtonElement => Boolean(x));
    const thrLabel = thrs(it).map((v, i) => `${((num(v) || DEF_T[i]) / 1e3) | 0}k`).join("/");
    const moneyPart = d.pricing_known !== false
      ? ` · ${fmtMoney(d.compact_overhead_usd, d.compact_overhead_cny, st.lang, st.snapshot, 2, true, st.currencyCode)}` +
        ` / -${fmtMoney(d.per_turn_saving_usd, d.per_turn_saving_cny, st.lang, st.snapshot, 3, true, st.currencyCode)}/${trS("t|轮")}`
      : "";
    return dv(
      "c g6",
      h("p", `b ${ok ? "ok tc" : "wn tc"}`, 0, `${lAt(ok ? 4 : 3)} · ${subTxt(rs, st.lang)}`),
      d.headline ? h("p", "wr", 0, d.headline) : null,
      ...(d.gate_reasons || []).map((r) => h("p", "t2 s wr", 0, `· ${r}`)),
      h("p", "t3 s", 0, `${thrLabel} · >=${num(d.break_even_turns)}${trS("t| 轮")}${moneyPart}`),
      dv("cr-acts ct0", dv("lead", mkSw(lAt(6))), ...actionBtns)
    );
  };

  const patchInspector = (it: SessionItem | null, cwN = 0, showCw = false): void => {
    if (!it) return hd(secInsp, 1);
    hd(secInsp, 0);
    const cid = it.id || "", lim = getLim(it, st.snapshot), ctx = num(it.latest_context_tokens);
    const pct = clp((ctx / lim) * 100), cpct = fx(it.context_pct ?? pct, 1);
    const rem = num(it.remaining_context_tokens ?? M.max(0, lim - ctx)), pkVal = num(it.peak_context_tokens);
    const tg = getTriage(it, st.lang), ts = thrs(it), rs = num(it.running_subagent_count);
    const pk = it.pricing_known, ckc = num(it.checkpoint_count);

    sa(secInsp, "data-tone", tg.tone);
    ar(secInsp, "label", trS("Session details|会话详情"));
    ar(gt, "label", lAt(28));
    setCls(iDt, `dt ${getLiveDot(it)}`);
    setTxt(iTt, it.title);
    iTt.title = `${it.title} (${cid})`;
    setCls(iPill, `cr-pill ${it.just_compacted ? "ok" : tg.tone}`);
    setTxt(iPill, tg.pill);

    const metaParts = [
      it.model_short || it.model_display || "",
      `${num(it.turns)} ${trS("turns|轮")}`,
      rs > 0 || it.subagents?.length ? subTxt(rs || num(it.subagents?.length), st.lang) : "",
      ckc ? `C×${ckc}` : "",
    ].filter(Boolean).join(" · ");
    setCh(iSub, [
      metaParts ? sp("", metaParts) : null,
      showCw ? sp("wn", `${metaParts ? " · " : ""}${isZh() ? `并行 ${cwN}` : `${cwN} parallel`}`) : null,
      cid ? sp("", `${metaParts || showCw ? " · " : ""}`) : null,
      cid ? bt(`cr-id${st.copiedId === cid ? " ok tc" : ""}`, "ci", st.copiedId === cid ? lAt(1) : shortId(cid), cid, { title: cid }) : null,
    ]);

    setTxt(figV, fmtK(ctx));
    setTxt(figOf, `/ ${fmtK(lim)}`);
    setTxt(figPct, `${cpct}%`);
    const remTxt = isZh() ? `剩余 ${fmtK(rem)}` : `${fmtK(rem)} left`;
    setTxt(figRem, pkVal > ctx ? `${trS("Peak|峰值")} ${fmtK(pkVal)} · ${remTxt}` : remTxt);
    ar(gt, "valuenow", roundInt(pct));
    gtF.style.width = `${fx(pct, 1)}%`;
    ts.forEach((n, i) => {
      tks[i].style.left = `${fx(M.min(100, (n / lim) * 100), 1)}%`;
      tks[i].title = `${(n / 1e3) | 0}k`;
    });
    setTxt(
      legend,
      `${trS("Warn|预警")} ${(ts[0] / 1e3) | 0}k · ${trS("Compact|建议压缩")} ${(ts[1] / 1e3) | 0}k · ${trS("Critical|临界")} ${(ts[2] / 1e3) | 0}k`
    );

    const dSig = S([st.lang, cid, tg.tier, tg.tone, tg.verdict, it.live_error, it.cross_model_compact]);
    if (dSig !== inspDiagSig) {
      inspDiagSig = dSig;
      if (tg.tier === "ok") setCh(diagSlot, [h("p", "cr-diag", 0, tg.verdict)]);
      else if (tg.tier === "warn") setCh(diagSlot, [dv("cr-call wn", h("p", "", 0, tg.verdict), mkB("s", "t-hotspots", trS("Inspect hotspots|查看热点"), cid))]);
      else setCh(diagSlot, [dv(`cr-call ${tg.tone}`, h("p", "", 0, tg.verdict), mkB("p", "t-advice", trS("Prepare handoff|准备接续"), cid))]);
      const rawEm = S(it.live_error || "").trim();
      const xmod = it.cross_model_compact ? trS("Compacting with a different model can't reuse cache.|换模型压缩无法复用缓存。") : "";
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
    const cost = fmtMoney(it.cost_usd, it.cost_cny, st.lang, st.snapshot, 2, pk, st.currencyCode);
    const ls = num(it.last_loop_steps);
    const loopSub = ls > 0
      ? `${isZh() ? "本轮 " : "Turn "}${fmtMoney(it.last_loop_cost_usd, it.last_loop_cost_cny, st.lang, st.snapshot, 2, pk, st.currencyCode)} · ${ls}${trS(" step| 步")}${!isZh() && ls !== 1 ? "s" : ""}`
      : "—";
    const thk = num(it.total_thinking_tokens), outT = thk + num(it.total_response_tokens);
    const tp = roundInt(num(it.thinking_share_pct ?? (outT > 0 ? (thk / outT) * 100 : 0)));

    KPI_LABELS.forEach((lb, i) => setTxt(kpis[i][2], trS(lb)));
    setTxt(kpis[0][0], `${fx(chr, 1)}%`);
    setTxt(kpis[0][1], cN ? `${cN}${trS(" miss| 次失配")}${!isZh() && cN !== 1 ? "es" : ""}` : `0${trS(" misses| 次失配")}`);
    setCls(kpis[0][1], `sub${cN && c.m > 0 ? " er" : ""}`);
    setTxt(kpis[1][0], spd);
    setTxt(kpis[1][1], `${trS("TTFT |首字 ")}${fmtMs(ttft)}`);
    setTxt(kpis[2][0], cost);
    setTxt(kpis[2][1], loopSub);
    setTxt(kpis[3][0], outT > 0 ? fmtK(outT) : "—");
    setTxt(kpis[3][1], thk > 0 ? `${trS("Thinking |思考 ")}${tp}%` : "—");

    const cur = st.openTrays.get(cid) || "overview";
    tabBtns.forEach((b, i) => {
      b.dataset.i = cid;
      setTxt(b, trS(INSP_TAB_LABELS[i]));
      ar(b, "selected", S(cur === TABS[i]));
    });

    const ovSig = S([
      ctx, pkVal, it.cache_hit_rate, it.cold_cache_count, it.cost_usd, it.turns, tg.cmp, tg.tier,
      it.suggest_compact, it.just_compacted, it.is_subagent, it.running_subagent_count,
      st.cTurns.get(cid)?.turns?.length ?? 0, st.cHot.get(cid)?.hotspots?.length ?? 0,
      st.cHot.get(cid)?.recommended_distill_range?.join("-") ?? "",
      st.cDist.get(cid)?.saved_note_path ?? "", st.cAdv.get(cid)?.found ?? "", st.cAdv.get(cid)?.gate_allowed ?? "", st.currencyCode,
    ]);
    const pSig = S([
      st.lang, cid, cur, st.loadingKey, st.subTrayRev, rs, st.allowAutoHandoff, st.canMessage,
      bnrPri, st.confirmSendId === cid, st.copiedId === cid, ovSig,
    ]);
    if (pSig !== inspPaneSig) {
      inspPaneSig = pSig;
      setCh(pane, [buildSubTray(it)]);
    }
  };

  const patchBannerSlot = (): void => {
    bnrPri = false;
    const g = !st.errorText && pg();
    if (!st.errorText && (!g || !sameWs(st.snapshot?.daemon_workspace, g.workspace, g.workspaces))) return hd(bnr, 1);
    const setK = (k: string): void => {
      hd(bnr, 0);
      setCls(bnr, `cr-call ${k}`);
      ar(bDs, "label", lAt(21));
    };
    if (st.errorText) {
      setK("er");
      setCls(bDt, "dt err");
      const mp = errTxt(st.errorText, st.lang);
      setTxt(bTt, mp);
      setCls(bBg, "cr-pill er");
      setTxt(bBg, lAt(19));
      bDs.dataset.i = "";
      hd(bId, 1);
      hd(bAc, 1);
      const sig = `e:${st.lang}:${st.errorText}`;
      if (sig !== bnrSig) {
        bnrSig = sig;
        const sd = st.errorText !== mp;
        hd(bBd, !sd);
        setCh(bBd, sd ? [mkDetails(st.errorText)] : []);
      }
      return;
    }
    if (!g) return;
    const gid = g.grant_id || "", nc = g.handoff_conversation_id || "", cs = g.compact_status || "";
    const cid = g.conversation_id, isCmp = g.kind === "compact", busy = st.busyGrantId === gid;
    const rs = num(g.running_subagent_count), cDone = cs === "sent" || cs === "acp_compacted", done = !!(nc || cDone);
    const canN = !done && !busy && st.canCallTools && !!gid;
    const canC = canN && !!g.compact_command && canDirectCid(st.snapshot, st.canMessage, st.ownerCid, cid, g.workspace, g.workspaces);
    bnrPri = canC || canN;
    setK(done ? "ok" : "in");
    setCls(bDt, "dt run");
    setTxt(bTt, lAt(nc ? 15 : cDone ? 16 : isCmp ? 17 : 18));
    patchId(bId, cid, !!cid, true);
    setCls(bBg, `cr-pill ${done ? "ok" : rs > 0 ? "in" : "ok"}`);
    setTxt(bBg, done ? lAt(39) : busy ? lAt(isCmp ? 10 : 5) : rs > 0 ? subRunTxt(rs, st.lang) : lAt(4));
    bDs.dataset.i = gid;
    const sig = S([st.lang, gid, nc, cs, busy, rs, canC, canN, st.copiedId, g.preserve_points, g.resume_task]);
    if (sig !== bnrSig) {
      bnrSig = sig;
      const ls = relayNotes(g, st.lang, st.copiedId), bs = relayBtns(g, st.lang, false, canC, canN, gid);
      hd(bBd, !ls.length);
      setCh(bBd, ls);
      hd(bAc, !bs.length);
      setCh(bAc, bs);
    }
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
    uThBtns.forEach((b, i) => {
      const on = st.themePref === THS[i];
      cl(b, "on", on);
      ar(b, "checked", S(on));
      sa(b, "tabindex", on ? 0 : -1);
    });
  };
  const patchSettingsDrawer = (): void => {
    hd(uSet, !st.settingsOpen);
    if (uEmbGear) {
      cl(uEmbGear, "on", st.settingsOpen);
      ar(uEmbGear, "expanded", S(st.settingsOpen));
    }
    if (!st.settingsOpen) return;
    const u = st.snapshot?.ui_settings || {}, spath = st.snapshot?.settings_path || "", serr = st.snapshot?.settings_error || "";
    const { theme: _t, last_host_theme: _l, ...uForm } = u;
    const sig = S([embedded, st.lang, st.settingsSaving, spath, serr, JSON.stringify(uForm), st.allowAutoHandoff, st.canCallTools]);
    if (sig === st.settingsSig) {
      syncThemeUi();
      return;
    }
    st.settingsSig = sig;
    const fd = (lb: string, c: HTMLElement): HTMLLabelElement => h("label", "sf", 0, sp("s t2", trS(lb)), c);
    const dOpt = (v: number): [number, string] => [v, v < 0 ? trS("Paused|暂停") : v ? fmtDur(v, st.lang) : lAt(37)];
    const z = isZh();
    let themeBlock: HTMLElement | null = null;
    if (!embedded) {
      const themeNames = ["Follow Agy|跟随 Agy", "Light|浅色", "Dark|深色"];
      uThBtns = THS.map((th, i) =>
        bt("", "thm", trS(themeNames[i]), th, { role: "radio", "aria-checked": S(st.themePref === th), tabindex: st.themePref === th ? 0 : -1 })
      );
      themeBlock = dv("sf", sp("s t2", trS("Theme|外观")), h("div", "cr-seg", { role: "radiogroup", "aria-label": trS("Theme|外观") }, ...uThBtns));
      syncThemeUi();
    } else {
      uThBtns = [];
    }
    const baseSels: Array<[string, string, Array<[string | number, string]>, string | number]> = [
      ["poll_interval_sec", "Refresh rate|刷新频率", [0, 2, 5, 10, 30].map(dOpt), num(u.poll_interval_sec)],
      ["bg_poll_interval_sec", "Background refresh|后台刷新", [0, 5, 15, 30, 60, -1].map(dOpt), u.bg_poll_interval_sec ?? 0],
    ];
    const sels: Array<[string, string, Array<[string | number, string]>, string | number]> = embedded
      ? baseSels
      : [
          ["lang", "Language|语言", [["auto", lAt(37)], ["en", "English"], ["zh-CN", "简体中文"]], u.lang || "auto"],
          ["currency_code", "Currency|货币", [["auto", lAt(37)], ["USD", "USD $"], ["CNY", "CNY ¥"]], u.currency_code || "auto"],
          ...baseSels,
        ];
    const autoChecked = (u.allow_auto_handoff ?? st.allowAutoHandoff) ? { checked: 1 } : {};
    setCh(uSet, [
      dv("jb", sp("wm", lAt(31)), bt("ib cr-x", "cfg", "×", "", al(lAt(21)))),
      serr ? dv("cr-call wn", h("p", "", 0, trS("settings.json has an error. Using your last good settings.|配置文件有误，暂时沿用上次的有效设置。"))) : null,
      themeBlock,
      dv(
        "sgr",
        ...sels.map(([k, lb, o, c]) => fd(lb, mkSel(k, o, c))),
        fd("FX rate (1 USD)|汇率（1 USD）", numI("fx_rate", u.fx_rate || 7.2, 0.01, 0.01, 1e3)),
        fd(
          "Suggest /compact (K Tokens)|建议 /compact 阈值（万 Token）",
          numI("compact_threshold", roundInt((u.compact_threshold || 36e4) / (z ? 1e4 : 1e3)), z ? 1 : 10, z ? 10 : 100, z ? 200 : 2e3)
        )
      ),
      h("label", "r", 0, h("input", "", { "data-s": "allow_auto_handoff", type: "checkbox", ...autoChecked }), sp("b", lAt(6)), sp("s t3", lAt(7))),
      dv("jb bt0 w", spath ? bt("id", "csp", spath, spath, { title: spath }) : sp(""), mkB("p", "svs", lAt(st.settingsSaving ? 33 : 32), "", { disabled: st.settingsSaving || !st.canCallTools })),
    ]);
  };

  const createRowEntry = (cid: string): RowEntry => {
    const dt = sp("dt"), tt = sp("cr-row-tt"), tok = sp("cr-row-tok"), meta = sp("cr-row-meta"), age = sp("cr-row-age");
    const gtFill = h("i"), gtBar = h("span", "cr-row-gt", { "aria-hidden": "true" }, gtFill);
    const row = h("div", "cr-row", { role: "button", tabindex: 0, "data-a": "row", "data-i": cid }, dt, tt, tok, meta, age);
    const subs = hdv("cr-subs"), subFoot = hdv("cr-sub-foot");
    return [dv("cr-item", row, subs, subFoot, gtBar), row, [dt, tt, tok, meta, age, gtFill, subFoot], subs];
  };

  const patchRowList = (
    box: HTMLElement, items: SessionItem[], map: Map<string, RowEntry>,
    activeId: string | null, showSubsTree: boolean, isGrid = false
  ): void => {
    hd(box, !items.length);
    const seen = new Set<string>();
    items.forEach((it, i) => {
      const cid = it.id;
      seen.add(cid);
      let rec = map.get(cid);
      if (!rec) { rec = createRowEntry(cid); map.set(cid, rec); }
      const [itemEl, r, [dt, tt, tok, meta, age, gtFill, subFoot], subsEl] = rec;
      const lim = getLim(it, st.snapshot), ctx = num(it.latest_context_tokens);
      const pct = clp(it.context_pct ?? (ctx / lim) * 100), tg = getTriage(it, st.lang), pb = getLivePhaseBadge(it, st.lang);
      sa(itemEl, "data-tone", tg.tone); sa(r, "data-tone", tg.tone); ar(r, "current", S(activeId === cid));
      setCls(dt, `dt ${getLiveDot(it)}`);
      setTxt(tt, it.is_subagent ? `${it.is_side_question ? `${lAt(30)} · ` : ""}${it.agent_name || it.title}` : it.title);
      tt.title = `${it.title} (${cid})`; setTxt(tok, fmtK(ctx)); gtFill.style.width = `${fx(pct, 1)}%`;

      const modelLbl = it.model_short || it.model_display || "", hasCache = num(it.turns) > 0 && it.cache_hit_rate != null;
      const cachePct = hasCache ? `${roundInt(clp(num(it.cache_hit_rate)))}%` : "", metaParts: HTMLElement[] = [];
      const addMeta = (cls: string, text: string): void => { if (text) metaParts.push(sp(cls, `${metaParts.length ? "· " : ""}${text}`)); };
      addMeta("cr-meta-m", modelLbl);
      addMeta("cr-meta-k", `${fx(pct, 1)}%`);
      if (hasCache) addMeta(tg.lowCache ? "wn cr-meta-k" : "cr-meta-k", tg.lowCache ? `${trS("Low cache|缓存偏低")} ${cachePct}` : `${trS("Cache|缓存")} ${cachePct}`);
      addMeta("cr-meta-k", fmtMoney(it.cost_usd, it.cost_cny, st.lang, st.snapshot, 2, it.pricing_known, st.currencyCode));
      if (it.just_compacted) addMeta("cr-meta-k", trS("Compacted|已压缩"));
      if (pb) addMeta(pb.cls === "er" ? "er cr-meta-k" : "wn cr-meta-k", pb.text);
      setCh(meta, metaParts);
      setTxt(age, fmtAge(it.sidebar_sort_ts || it.effective_last_active_ts || it.last_active_ts, st.lang));

      let sc = subCaches.get(subsEl);
      if (!sc) { sc = { map: new Map(), more: null }; subCaches.set(subsEl, sc); }
      const actSubs = showSubsTree && !it.is_subagent ? (it.subagents || []).filter((x) => x.is_active) : [];
      hd(subsEl, isGrid || !actSubs.length); hd(subFoot, !isGrid || !actSubs.length);
      if (isGrid && actSubs.length) {
        const hasErr = actSubs.some((x) => x.live_status === "error"), waitN = actSubs.filter((x) => x.live_status === "waiting").length;
        const subPctOf = (x: SessionItem): number => clp(x.context_pct ?? (num(x.latest_context_tokens) / getLim(x, st.snapshot)) * 100);
        let topSub = actSubs[0], topPct = subPctOf(topSub), topTok = num(topSub.latest_context_tokens);
        for (const s of actSubs.slice(1)) {
          const p = subPctOf(s), tk = num(s.latest_context_tokens);
          if (p > topPct || (p === topPct && tk > topTok)) { topSub = s; topPct = p; topTok = tk; }
        }
        const statusTxt = hasErr ? lAt(19) : waitN > 0 ? (isZh() ? `${waitN} 等待` : `${waitN} waiting`) : trS("Running|运行中");
        setCh(subFoot, [sp(`dt ${hasErr ? "err" : waitN > 0 ? "wait" : "run"}`), sp("k", subTxt(actSubs.length, st.lang)), sp("t3", `· ${statusTxt}`), topTok > 0 ? sp("m", `${fmtK(topTok)} · ${roundInt(topPct)}%`) : null]);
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
        const [sRow, sDt, sTt, sSt, sTok] = sRec, spb = getLivePhaseBadge(sub, st.lang);
        ar(sRow, "current", S(activeId === sub.id)); setCls(sDt, `dt ${getLiveDot(sub)}`);
        setTxt(sTt, `${sub.is_side_question ? `${lAt(30)} · ` : ""}${sub.agent_name || sub.title}`);
        setCls(sSt, `cr-sub-st${spb?.cls === "er" ? " er" : spb?.cls === "wn" ? " wn" : ""}`);
        setTxt(sSt, spb ? spb.text : sub.is_active ? trS("Running|运行中") : trS("Idle|空闲"));
        setTxt(sTok, fmtK(sub.latest_context_tokens));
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
    sa(scopeRoot, "data-can-msg", S(+st.canMessage));
    sa(scopeRoot, "data-ct", S(+st.canCallTools));
    if (uEmbSw) {
      cl(uEmbSw, "on", st.allowAutoHandoff); ar(uEmbSw, "checked", S(st.allowAutoHandoff)); uEmbSw.title = lAt(7);
      const lbl = uEmbSw.lastElementChild; if (lbl) setTxt(lbl, lAt(6));
    }
    if (uEmbGear) { const spLbl = uEmbGear.lastElementChild; if (spLbl) setTxt(spLbl, lAt(31)); }
    patchBannerSlot();
    patchSettingsDrawer();
    const snap = st.snapshot;
    if (!snap) {
      hd(uMain, 1); hd(em, 0);
      setTxt(emP, lAt(st.loadingInitial ? 0 : 24)); setTxt(emB, lAt(20)); hd(emB, st.loadingInitial);
      return;
    }
    hd(uMain, 0);
    const s = snap.summary || {}, mains = snap.sessions || [];
    const isAct = st.filterTab === "active", showSubs = st.filterTab === "subs", isArch = st.filterTab === "archived";
    const inspectTarget = isAct ? resolveInspectTarget() : (st.userSelectedId ? findSession(st.snapshot, st.userSelectedId) ?? null : null);
    const cwN = num(s.active_carbon_count);
    sa(uMain, "data-insp", inspectTarget ? "1" : "0");
    patchInspector(inspectTarget, cwN, !!(s.carbon_concurrency_warning && cwN >= 3));

    const pinItems: SessionItem[] = [], recItems: SessionItem[] = [], subItems: SessionItem[] = [];
    let arN = 0;
    for (const m of mains) {
      if (m.archived) arN++;
      if (isAct) { if (!m.archived) (m.pinned ? pinItems : recItems).push(m); }
      else if (showSubs) { if (!m.archived) (m.subagents || []).forEach((x) => subItems.push(x)); }
      else if (m.archived) recItems.push(m);
    }
    if (!isArch) (snap.orphan_subagents || []).forEach((x) => (showSubs ? subItems : recItems).push(x));

    ar(seg, "label", trS("Filter|筛选")); ar(uRail, "label", trS("Sessions|会话"));
    const subTot = s.total_subagent_count ?? num(s.shown_subagent_count) + num(s.history_subagents_hidden_count);
    const archTot = s.total_archived_count ?? (arN || s.archived_hidden_count);
    const cnts = [s.total_main_count ?? (arN ? mains.length - arN : s.shown_main_count), subTot, archTot];
    ["Sessions|会话", "Subagents|子代理", "Archived|已归档"].forEach((lb, i) => {
      const k = num(cnts[i]);
      ar(tabs[i], "selected", S(st.filterTab === FIDS[i]));
      setCh(tabs[i], [sp("", trS(lb)), k ? sp("n", ` ${k}`) : null]);
    });

    const baseList = showSubs ? subItems : [...pinItems, ...recItems];
    const attRows = baseList.filter((it) => getTriage(it, st.lang).needsAttention);
    if (!attRows.length && st.attentionOnly) st.attentionOnly = false;
    hd(att, !attRows.length);
    if (attRows.length) {
      setTxt(attM, isZh() ? `${attRows.length} 个会话需关注` : `${attRows.length} need attention`);
      setTxt(attB, st.attentionOnly ? trS("Show all|显示全部") : trS("Filter|仅看需关注"));
    }
    const fPin = st.attentionOnly ? pinItems.filter((it) => getTriage(it, st.lang).needsAttention) : pinItems;
    const rawRec = showSubs ? subItems : recItems;
    const fRec = st.attentionOnly ? rawRec.filter((it) => getTriage(it, st.lang).needsAttention) : rawRec;
    const activeId = inspectTarget?.id || null, isGrid = !inspectTarget;
    const showPinGrp = isAct && fPin.length > 0, split = showPinGrp && fRec.length > 0;
    hd(uPG, !showPinGrp); hd(uPGh, !showPinGrp);
    if (showPinGrp) setCh(uPGh, [sp("", lAt(25)), sp("n", S(fPin.length))]);
    patchRowList(uPLs, showPinGrp ? fPin : [], pinNodes, activeId, isAct, isGrid);
    hd(uRG, !fRec.length); hd(uRGh, !split);
    if (split) setCh(uRGh, [sp("", lAt(26)), sp("n", S(fRec.length))]);
    patchRowList(uLs, fRec, rowNodes, activeId, isAct, isGrid);

    const capShown = showSubs ? num(s.shown_subagent_count) : isArch ? arN : 0;
    const capTotal = num(showSubs ? subTot : isArch ? archTot : 0);
    hd(uCap, !(capTotal > capShown && capShown > 0));
    if (capTotal > capShown && capShown > 0) setTxt(uCap, isZh() ? `显示最近 ${capShown} 个，共 ${capTotal} 个` : `Showing latest ${capShown} of ${capTotal}`);

    const anyVisible = showPinGrp || fRec.length > 0;
    hd(em, anyVisible || !!inspectTarget);
    if (!em.hidden) {
      setTxt(emP, [lAt(24), trS("No subagents|暂无子代理"), trS("Nothing archived|暂无归档")][FIDS.indexOf(st.filterTab)]);
      setTxt(emB, lAt(20)); hd(emB, 0);
    }
  }

  return {
    scopeRoot,
    secInsp,
    uSet,
    getThemeBtns: () => uThBtns,
    syncThemeUi,
    render,
    clearNodes: () => { rowNodes.clear(); pinNodes.clear(); },
  };
}
