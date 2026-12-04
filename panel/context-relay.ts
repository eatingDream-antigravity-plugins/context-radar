// Handoff & /compact relay helpers and single-use grant dispatch for Context Radar.

import {
  AG_M,
  canDirectCid,
  clipErr,
  createDomKit,
  extractRelayCid,
  L,
  num,
  pc0,
  sameWs,
  shortId,
  tr,
  type ClaimGrantPayload,
  type ContextSnapshotData,
  type ContextViewHost,
  type LangCode,
  type PendingGrant,
} from "./context-format.ts";

export function buildRelayHelpers(kit: ReturnType<typeof createDomKit>) {
  const { dv, sp, bt, mkB } = kit;
  const idTxt = (id: string, l: LangCode, copiedId: string | null, cmp?: boolean | number): string =>
    copiedId === id ? L(1, l) : cmp ? L(11, l) : shortId(id);
  const mkId = (
    id: string | undefined,
    l: LangCode,
    copiedId: string | null,
    cmp?: boolean | number
  ): HTMLButtonElement | null =>
    id ? bt(`id${copiedId === id ? " ok" : ""}`, "ci", idTxt(id, l, copiedId, cmp), id, { title: id }) : null;
  const wr = (lb: string, v: string | undefined, l: LangCode): HTMLDivElement | "" | undefined =>
    v && dv("wr", `${tr(lb, l)} ${v}`);
  const relayNotes = (g: PendingGrant, l: LangCode, copiedId: string | null, sl?: string): HTMLElement[] =>
    [
      g.handoff_conversation_id && dv("ac", sp("", tr("New chat:|新会话：", l)), mkId(g.handoff_conversation_id, l, copiedId)),
      wr("Keep:|保留：", g.preserve_points, l),
      wr("Next:|下一步：", g.resume_task, l),
      wr("Notes:|要点：", sl, l),
    ].filter((x): x is HTMLDivElement => Boolean(x));
  const relayBtns = (
    g: PendingGrant,
    l: LangCode,
    isIn: boolean,
    canC: boolean,
    canN: boolean,
    id?: string
  ): HTMLButtonElement[] => {
    const p = canC && g.kind === "compact";
    return [
      g.compact_command ? mkB("s", isIn ? "ccc" : "cpc", L(2, l), id) : null,
      canC ? mkB(pc0(p), isIn ? "c0" : "c1", L(22, l), id) : null,
      canN ? mkB(pc0(!p), isIn ? "r0" : "r1", L(12, l), id) : null,
    ].filter((x): x is HTMLButtonElement => x !== null);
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
  if (!p?.grant_id || !canMessage || !canCallTools || hidden) return "";
  const isCmp = p.kind === "compact", gid = p.grant_id, cid = p.conversation_id;
  if (isCmp ? (!p.compact_command || p.acp_proxy_active) : !p.handoff_prompt) return "";
  if (!isInline) {
    const canRoute = isCmp
      ? canDirectCid(snapshot, canMessage, ownerCid, cid, p.workspace, p.workspaces)
      : sameWs(snapshot?.daemon_workspace, p.workspace, p.workspaces) &&
        (ownerCid ? ownerCid === cid : Boolean(snapshot?.daemon_workspace && num(snapshot?.summary?.running_main_count) <= 1));
    if (!canRoute) return "";
  }
  const autoEnabled = isInline ? !!p.allow_auto_handoff : !!(allowAutoHandoff && p.allow_auto_handoff !== false);
  if (!autoEnabled || p.auto_fire === false || p.claimed || p.handoff_conversation_id || p.compact_status || attemptedGrants.has(gid)) {
    return "";
  }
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
  const {
    grant: p, claimMode, isInline, isCmp, lang, canMessage, canCallTools, ownerCid,
    snapshot, callTool, sendMessage, copyText, flash, onClaimed, onInlineState, onDone,
  } = params;
  const gid = p.grant_id || "", cmd = p.compact_command || "/compact";
  const cid = p.conversation_id || "", ws = p.workspace || "", dws = snapshot?.daemon_workspace;
  const txt = isCmp ? cmd : p.handoff_prompt || "", isMan = claimMode.startsWith("manual");
  if (!txt) return;
  const lAt = (i: number) => L(i, lang);
  const cpCmp = () => copyText(cmd, `${lAt(1)} /compact`);
  const fail = (m: string): void => {
    if (isInline) onInlineState?.("manual");
    m ? flash(m, "wn") : onDone?.();
  };
  const mf = (m: string): void => fail(isMan ? m : "");
  const ow = lAt(23);

  if (!canMessage || !sendMessage || (isCmp && !isInline && !canDirectCid(snapshot, canMessage, ownerCid, cid, ws, p.workspaces))) {
    if (isMan) await cpCmp();
    return fail("");
  }
  if (!isInline && !sameWs(dws, ws, p.workspaces)) {
    if (isMan) await copyText(cmd);
    return mf(ow);
  }
  if (!canCallTools || !gid) {
    if (isMan) await cpCmp();
    return mf(lAt(14));
  }
  try {
    const res = await callTool("claim_grant", {
      grant_id: gid,
      conversation_id: cid,
      workspace: isInline ? ws || dws : dws || ws,
      claim_mode: claimMode,
    });
    const sc = res?.structuredContent as ClaimGrantPayload | undefined;
    if (!sc?.claimed) {
      const r = sc?.reason || "";
      if (isInline) {
        if (sc?.handoff_conversation_id) {
          p.handoff_conversation_id = sc.handoff_conversation_id;
          onInlineState?.("sent", sc.handoff_conversation_id);
        } else {
          onInlineState?.(/^(already_|session_adv)/.test(r) ? "old" : "manual");
        }
        return onDone?.();
      }
      return mf(r.endsWith("mismatch") ? ow : lAt(14));
    }
  } catch {
    return mf(lAt(27));
  }
  onClaimed?.(gid);

  const recordCompact = (st0: string): Promise<unknown> | 0 =>
    canCallTools && gid ? callTool("record_compact", { grant_id: gid, status: st0 }).catch(() => {}) : 0;
  const failCmp = async (st0: string, m: string): Promise<void> => {
    if (isCmp) {
      await recordCompact(st0);
      p.compact_status = st0;
      await cpCmp();
    }
    fail(m);
  };
  try {
    if (!sendMessage) return await failCmp("fallback_copied:no_send_message", `${lAt(1)} /compact`);
    const res = await sendMessage(txt, isCmp ? undefined : { [AG_M]: { target: "new" } });
    if (res?.isError) {
      const d = clipErr(res?.content?.[0]?.text || res?.error?.message);
      return await failCmp(`fallback_copied${d ? `:${d}` : ""}`, `${lAt(1)} /compact`);
    }
    const newCid = isCmp ? "" : extractRelayCid(res);
    if (isCmp) {
      await recordCompact("sent");
      p.compact_status = "sent";
    } else {
      await callTool("record_relay", { grant_id: gid, handoff_conversation_id: newCid }).catch(() => {});
      p.handoff_conversation_id = newCid;
    }
    if (!isInline) p.claimed = true;
    else onInlineState?.(isCmp ? "compacted" : "sent", newCid);
    flash(lAt(isCmp ? 16 : 15), "ok");
  } catch (err: unknown) {
    const msg = clipErr((err as { message?: unknown } | null)?.message || err || "failed");
    await failCmp(`error:${msg}`, lAt(27));
  } finally {
    onDone?.();
  }
}
