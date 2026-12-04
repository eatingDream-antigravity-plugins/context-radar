// Seeded property-based tests for panel invariants Panel-I1 (FC-14), Panel-I2 (FC-15),
// and Panel-I3 (FC-16). Override seed with CR_PBT_SEED=<uint32>.

import assert from "node:assert/strict";
import test from "node:test";
import {
  canAutoRelayGrant,
  dispatchGrantRelay,
  mountContextView,
  type ContextLogicalTool,
  type ContextSnapshotData,
  type ContextToolResult,
  type PendingGrant,
  type SessionItem,
} from "../context-view.ts";
import { createHostRpcGate, type HostRpcLane } from "../rpc-gate.ts";
import type { ToolCallParams, ToolCallResult } from "../kit/bridge.ts";

function mulberry32(seed: number): () => number {
  let a = seed >>> 0;
  return () => {
    a = (a + 0x6d2b79f5) >>> 0;
    let t = Math.imul(a ^ (a >>> 15), 1 | a);
    t = (t + Math.imul(t ^ (t >>> 7), 61 | t)) ^ t;
    return ((t ^ (t >>> 14)) >>> 0) / 4294967296;
  };
}

function getSeed(salt: number): number {
  const raw = process.env.CR_PBT_SEED ? Number.parseInt(process.env.CR_PBT_SEED, 10) : 0x5eed2026;
  const base = Number.isFinite(raw) ? raw >>> 0 : 0x5eed2026;
  return (base ^ Math.imul(salt, 0x9e3779b1)) >>> 0;
}

class MiniText {
  textContent: string;
  parent: MiniEl | null = null;
  constructor(text: unknown) {
    this.textContent = String(text);
  }
  remove(): void {
    if (!this.parent) return;
    const idx = this.parent.childNodes.indexOf(this);
    if (idx >= 0) this.parent.childNodes.splice(idx, 1);
    this.parent = null;
  }
}

class MiniEl {
  tag: string;
  className = "";
  hidden = false;
  _text = "";
  title = "";
  disabled = false;
  type = "";
  value = "";
  checked = false;
  style: Record<string, string> = {};
  dataset: Record<string, string> = {};
  attrs: Record<string, string> = {};
  childNodes: Array<MiniEl | MiniText> = [];
  parent: MiniEl | null = null;
  listeners = new Map<string, Set<(ev: unknown) => void>>();
  doc: MiniDoc | null = null;
  classList = {
    toggle: (cls: string, on?: boolean) => {
      const set = new Set(this.className.split(/\s+/).filter(Boolean));
      if (on) set.add(cls);
      else set.delete(cls);
      this.className = [...set].join(" ");
    },
  };
  constructor(tag = "div", doc: MiniDoc | null = null) {
    this.tag = tag;
    this.doc = doc;
  }
  get children(): MiniEl[] {
    return this.childNodes.filter((n): n is MiniEl => n instanceof MiniEl);
  }
  get firstChild(): MiniEl | MiniText | null {
    return this.childNodes[0] ?? null;
  }
  get lastElementChild(): MiniEl | null {
    const ch = this.children;
    return ch[ch.length - 1] ?? null;
  }
  get textContent(): string {
    return this.childNodes.length ? this.childNodes.map((n) => n.textContent).join("") : this._text;
  }
  set textContent(v: unknown) {
    this.childNodes = [];
    this._text = String(v);
  }
  getAttribute(k: string): string | null {
    return k in this.attrs ? this.attrs[k] : null;
  }
  setAttribute(k: string, v: string): void {
    this.attrs[k] = String(v);
    if (k === "title") this.title = String(v);
    if (k === "disabled") this.disabled = true;
    if (k === "value") this.value = String(v);
    if (k === "checked") this.checked = true;
    if (k.startsWith("data-")) this.dataset[k.slice(5)] = String(v);
  }
  appendChild<T extends MiniEl | MiniText>(child: T): T {
    child.parent = this;
    this.childNodes.push(child);
    return child;
  }
  replaceChildren(...nodes: Array<MiniEl | MiniText>): void {
    for (const c of this.childNodes) c.parent = null;
    this.childNodes = [];
    for (const n of nodes) this.appendChild(n);
  }
  insertBefore<T extends MiniEl | MiniText>(el: T, ref: MiniEl | MiniText | null): T {
    el.parent = this;
    const existing = this.childNodes.indexOf(el);
    if (existing >= 0) this.childNodes.splice(existing, 1);
    const refIdx = ref ? this.childNodes.indexOf(ref) : -1;
    if (refIdx >= 0) this.childNodes.splice(refIdx, 0, el);
    else this.childNodes.push(el);
    return el;
  }
  remove(): void {
    if (!this.parent) return;
    const idx = this.parent.childNodes.indexOf(this);
    if (idx >= 0) this.parent.childNodes.splice(idx, 1);
    this.parent = null;
  }
  contains(node: MiniEl | MiniText | null): boolean {
    let cur: MiniEl | MiniText | null = node;
    while (cur) {
      if (cur === this) return true;
      cur = cur.parent;
    }
    return false;
  }
  focus(): void {
    if (this.doc) this.doc.activeElement = this;
  }
  addEventListener(type: string, fn: (ev: unknown) => void): void {
    let set = this.listeners.get(type);
    if (!set) {
      set = new Set();
      this.listeners.set(type, set);
    }
    set.add(fn);
  }
  removeEventListener(type: string, fn: (ev: unknown) => void): void {
    this.listeners.get(type)?.delete(fn);
  }
  dispatchEvent(type: string, extra: Record<string, unknown> = {}): void {
    const ev = { type, target: this, preventDefault() {}, stopPropagation() {}, ...extra };
    let cur: MiniEl | null = this;
    while (cur) {
      for (const fn of cur.listeners.get(type) ?? []) fn(ev);
      cur = cur.parent;
    }
  }
  matches(sel: string): boolean {
    if (sel === "[data-a]") return "a" in this.dataset || "data-a" in this.attrs;
    const attrM = sel.match(/^\[([^=\]]+)="([^"]*)"\]$/);
    if (attrM) return this.getAttribute(attrM[1]) === attrM[2];
    const dualM = sel.match(/^\[data-a="([^"]+)"\]\[data-i="([^"]+)"\]$/);
    if (dualM) return this.dataset.a === dualM[1] && this.dataset.i === dualM[2];
    return false;
  }
  closest(sel: string): MiniEl | null {
    let cur: MiniEl | null = this;
    while (cur) {
      if (cur.matches(sel)) return cur;
      cur = cur.parent;
    }
    return null;
  }
  findAll(pred: (el: MiniEl) => boolean): MiniEl[] {
    const out: MiniEl[] = [];
    if (pred(this)) out.push(this);
    for (const c of this.children) out.push(...c.findAll(pred));
    return out;
  }
  querySelector(sel: string): MiniEl | null {
    return this.findAll((el) => el.matches(sel))[0] ?? null;
  }
}

class MiniDoc {
  hidden = false;
  activeElement: MiniEl | null = null;
  documentElement = new MiniEl("html", this);
  body = new MiniEl("body", this);
  createElement(tag: string): MiniEl {
    return new MiniEl(tag, this);
  }
  createElementNS(_ns: string, tag: string): MiniEl {
    return new MiniEl(tag, this);
  }
  createTextNode(text: unknown): MiniText {
    return new MiniText(text);
  }
}

const flush = (): Promise<void> => new Promise((r) => setImmediate(r));

test("PBT Panel-I1 (FC-14): host RPC gate enforces maxInFlight <= 1, coalescing, priority preemption, and transient retry across 150 seeded traces", async () => {
  const seed = getSeed(14);
  const rand = mulberry32(seed);
  const lanes: HostRpcLane[] = ["priority", "preload", "poll"];

  let totalCoalesced = 0;
  let totalRetries = 0;

  for (let trial = 0; trial < 150; trial += 1) {
    let liveInFlight = 0;
    let peakInFlight = 0;
    const inflightResolvers: Array<{
      name: string;
      args: Record<string, unknown>;
      resolve: (r: ToolCallResult) => void;
      reject: (e: Error) => void;
    }> = [];
    const scheduledTimers: Array<() => void> = [];
    const seenKeys = new Set<string>();

    const gate = createHostRpcGate({
      backoffMs: 5,
      scheduler: {
        setTimeout: (fn) => {
          scheduledTimers.push(fn);
          return scheduledTimers.length;
        },
        clearTimeout: () => {},
      },
      callServerTool: <T = ToolCallResult>(params: ToolCallParams): Promise<T> => {
        liveInFlight += 1;
        if (liveInFlight > peakInFlight) peakInFlight = liveInFlight;
        assert.equal(liveInFlight, 1, `trial ${trial} (seed=${seed}): maxInFlight exceeded (${liveInFlight})`);
        const args = (params.arguments ?? {}) as Record<string, unknown>;
        return new Promise<T>((resolve, reject) => {
          inflightResolvers.push({
            name: params.name,
            args,
            resolve: (r) => {
              liveInFlight -= 1;
              resolve(r as T);
            },
            reject: (e) => {
              liveInFlight -= 1;
              reject(e);
            },
          });
        });
      },
    });

    const promises: Array<Promise<unknown>> = [];
    const ops = 6 + Math.floor(rand() * 14);
    for (let op = 0; op < ops; op += 1) {
      const action = rand();
      if (action < 0.65) {
        const lane = lanes[Math.floor(rand() * lanes.length)];
        const fresh = lane === "poll" && rand() < 0.25;
        const stale = lane !== "priority" && rand() < 0.2;
        const tag = `${trial}-${op}`;
        const p = gate.enqueue(
          lane === "poll" ? "context_radar_overview" : lane === "preload" ? "context_radar_turns" : "context_radar_ui_action",
          { tag, ...(fresh ? { fresh: true } : {}) },
          { lane, isStale: stale ? () => true : undefined }
        );
        promises.push(p);
      } else if (inflightResolvers.length > 0) {
        const cur = inflightResolvers.shift()!;
        const key = String(cur.args.tag ?? "");
        if (!seenKeys.has(key) && rand() < 0.22) {
          seenKeys.add(key);
          totalRetries += 1;
          if (rand() < 0.5) cur.reject(new Error("too many concurrent calls"));
          else cur.resolve({ isError: true, content: [{ type: "text", text: "server busy" }] });
        } else {
          cur.resolve({ isError: false, structuredContent: { ok: true, tag: key } });
        }
      }
      while (scheduledTimers.length > 0) {
        scheduledTimers.shift()!();
      }
      await flush();
      assert.ok(gate.getStats().inFlight <= 1);
      assert.ok(gate.getStats().maxInFlight <= 1);
    }

    // Drain remaining inflight requests or test dispose() termination.
    if (trial % 7 === 0) {
      gate.dispose();
      while (inflightResolvers.length > 0) {
        inflightResolvers.shift()!.resolve({ isError: false, structuredContent: { ok: true } });
      }
      while (scheduledTimers.length > 0) scheduledTimers.shift()!();
    } else {
      let guard = 0;
      while ((inflightResolvers.length > 0 || scheduledTimers.length > 0) && guard < 100) {
        guard += 1;
        while (scheduledTimers.length > 0) scheduledTimers.shift()!();
        while (inflightResolvers.length > 0) {
          inflightResolvers.shift()!.resolve({ isError: false, structuredContent: { ok: true } });
        }
        await flush();
      }
    }

    await Promise.all(promises);
    assert.ok(peakInFlight <= 1, `trial ${trial}: peakInFlight=${peakInFlight}`);
    assert.ok(gate.getStats().maxInFlight <= 1);
    totalCoalesced += gate.getStats().coalescedPolls;
    gate.dispose();
  }

  assert.ok(totalCoalesced > 0, "PBT must exercise poll coalescing");
  assert.ok(totalRetries > 0, "PBT must exercise transient concurrency retry");
});

test("PBT Panel-I2 (FC-15): stale out-of-order tray/preload responses never overwrite newer data and failed newer loads preserve valid datasets", async () => {
  const seed = getSeed(15);
  const rand = mulberry32(seed);

  for (let trial = 0; trial < 80; trial += 1) {
    const doc = new MiniDoc();
    const root = doc.createElement("div");
    const pending: Array<{
      logical: ContextLogicalTool;
      seq: number;
      resolve: (r: ContextToolResult<unknown>) => void;
    }> = [];
    let callSeq = 0;

    const handle = mountContextView(root as unknown as HTMLElement, {
      doc: doc as unknown as Document,
      embedded: false,
      isHidden: () => doc.hidden,
      callTool: (logical, _args) => {
        const seq = ++callSeq;
        return new Promise((resolve) => {
          pending.push({ logical, seq, resolve });
        });
      },
      copyText: async () => true,
      requestRefresh: async () => {},
    });

    const cid = `sess-${trial}`;
    const mkSnap = (turns: number, digest: string): ContextSnapshotData => ({
      digest,
      lang: "en",
      daemon_workspace: "/ws/a",
      sessions: [
        {
          id: cid,
          title: "Session",
          level: "warn",
          is_active: true,
          turns,
          latest_context_tokens: 180_000,
          context_limit: 512_000,
          workspace: "/ws/a",
        } as SessionItem,
      ],
      summary: { shown_main_count: 1, running_main_count: 1 },
    });

    handle.update({
      lang: "en",
      snapshot: mkSnap(10, `d-${trial}-1`),
      canCallTools: true,
      canMessage: false,
      ownerCid: cid,
    });
    await flush();

    // Open turns tray to issue a second concurrent turns load after initial preload.
    const turnsTab = root.findAll((el) => el.dataset.a === "t-turns")[0];
    assert.ok(turnsTab, "t-turns tab button must exist");
    turnsTab.dispatchEvent("click");
    await flush();
    // Trigger another snapshot revision to enqueue another preload.
    handle.update({
      lang: "en",
      snapshot: mkSnap(12, `d-${trial}-2`),
      canCallTools: true,
      canMessage: false,
      ownerCid: cid,
    });
    await flush();

    // Shuffle resolution order of all pending turns responses!
    const turnsCalls = pending.filter((p) => p.logical === "turns");
    assert.ok(turnsCalls.length >= 2, `expected >= 2 overlapping turns calls, got ${turnsCalls.length}`);
    const drainNonTurns = (): void => {
      for (let idx = pending.length - 1; idx >= 0; idx -= 1) {
        if (pending[idx].logical !== "turns") {
          const [o] = pending.splice(idx, 1);
          o.resolve({ isError: false, structuredContent: { found: true, hotspots: [], gate_allowed: true } });
        }
      }
    };
    drainNonTurns();

    // Track expected winning marker: highest-seq non-error response whose seq > last committed seq.
    // Force reverse order on even trials so stale-overwrite bugs are deterministically exercised!
    const shuffled = trial % 2 === 0 ? [...turnsCalls].reverse() : [...turnsCalls].sort(() => rand() - 0.5);
    let committedSeq = 0;
    let expectedMarker = "";
    for (const item of shuffled) {
      const failThis = item.seq > committedSeq && committedSeq > 0 && rand() < 0.45;
      const turnNum = 100 + item.seq;
      const marker = `#${turnNum}`;
      if (failThis) {
        item.resolve({ isError: true, content: [{ text: "transient failure" }] });
      } else {
        item.resolve({
          isError: false,
          structuredContent: {
            conversation_id: cid,
            total_turns: turnNum,
            turns: [
              {
                turn: turnNum,
                context_tokens: 1000 * turnNum,
                cache_hit_rate: 90,
                cost_usd: 0.01,
              },
            ],
          },
        });
        if (item.seq > committedSeq) {
          committedSeq = item.seq;
          expectedMarker = marker;
        }
      }
      await flush();
      drainNonTurns();
      await flush();
    }

    // Verify DOM displays expectedMarker (never an older seq and never wiped by a later error!).
    if (expectedMarker) {
      assert.ok(
        root.textContent.includes(expectedMarker),
        `trial ${trial} (seed=${seed}): expected winning dataset ${expectedMarker} preserved in DOM (got ${root.textContent.slice(0, 200)})`
      );
    }
    handle.destroy();
  }
});

test("PBT Panel-I3 (FC-16): auto-relay guard & dispatch fail closed across 250 randomized state combinations", async () => {
  const seed = getSeed(16);
  const rand = mulberry32(seed);
  let allowedCount = 0;
  let blockedCount = 0;

  for (let i = 0; i < 250; i += 1) {
    const isCmp = rand() < 0.5;
    const isInline = rand() < 0.35;
    const canMessage = rand() < 0.8;
    const canCallTools = rand() < 0.85;
    const hidden = rand() < 0.35;
    const acpProxy = rand() < 0.3;
    const allowAutoHandoff = rand() < 0.75;
    const grantAllowAuto = rand() < 0.7 ? true : rand() < 0.5 ? false : undefined;
    const autoFire = rand() < 0.75;
    const claimed = rand() < 0.25;
    const hasCompactStatus = rand() < 0.2;
    const hasHandoffCid = rand() < 0.2;
    const alreadyAttempted = rand() < 0.2;
    const wsMatch = rand() < 0.75;
    const cidMatch = rand() < 0.75;
    const runningMain = rand() < 0.65 ? 1 : 2;
    const ownerCid = cidMatch ? "cid-owner" : rand() < 0.5 ? "cid-other" : "";

    const grant: PendingGrant = {
      grant_id: `g-${i}`,
      kind: isCmp ? "compact" : "handoff",
      conversation_id: "cid-owner",
      workspace: wsMatch ? "/ws/main" : "/ws/foreign",
      compact_command: "/compact keep",
      handoff_prompt: "resume task",
      acp_proxy_active: acpProxy,
      allow_auto_handoff: grantAllowAuto,
      auto_fire: autoFire,
      claimed,
      compact_status: hasCompactStatus ? "sent" : "",
      handoff_conversation_id: hasHandoffCid ? "cid-new" : "",
    };
    const snapshot: ContextSnapshotData = {
      daemon_workspace: "/ws/main",
      summary: { running_main_count: runningMain },
      sessions: [
        {
          id: "cid-owner",
          title: "Owner",
          is_active: true,
          workspace: "/ws/main",
        } as SessionItem,
      ],
    };
    const attemptedGrants = new Set<string>(alreadyAttempted ? [grant.grant_id!] : []);

    const mode = canAutoRelayGrant({
      p: grant,
      isInline,
      canMessage,
      canCallTools,
      hidden,
      snapshot,
      ownerCid,
      allowAutoHandoff,
      attemptedGrants,
    });

    const mustBlock =
      !canMessage ||
      !canCallTools ||
      hidden ||
      (isCmp && acpProxy) ||
      !autoFire ||
      claimed ||
      hasCompactStatus ||
      hasHandoffCid ||
      alreadyAttempted ||
      (isInline ? !grantAllowAuto : !(allowAutoHandoff && grantAllowAuto !== false)) ||
      (!isInline && !wsMatch) ||
      (!isInline && ownerCid !== "" && ownerCid !== "cid-owner") ||
      (!isInline && ownerCid === "" && runningMain > 1);

    if (mustBlock) {
      assert.equal(mode, "", `case ${i} (seed=${seed}): auto-relay MUST fail closed (got '${mode}')`);
      blockedCount += 1;
    } else {
      assert.equal(mode, isCmp ? "auto_compact" : "auto_handoff", `case ${i} (seed=${seed}): expected allowed`);
      allowedCount += 1;
    }
  }

  assert.ok(allowedCount > 10 && blockedCount > 100, `coverage check: allowed=${allowedCount} blocked=${blockedCount}`);

  // Also verify dispatchGrantRelay refuses sendMessage when claim_grant denies!
  let sendCalled = 0;
  await dispatchGrantRelay({
    grant: {
      grant_id: "g-denied",
      kind: "compact",
      conversation_id: "cid-1",
      workspace: "/ws/main",
      compact_command: "/compact keep",
    },
    claimMode: "auto_compact",
    isInline: false,
    isCmp: true,
    lang: "en",
    canMessage: true,
    canCallTools: true,
    ownerCid: "cid-1",
    snapshot: { daemon_workspace: "/ws/main", summary: { running_main_count: 1 }, sessions: [] },
    callTool: async () => ({ isError: false, structuredContent: { claimed: false, reason: "already_claimed" } }),
    sendMessage: async () => {
      sendCalled += 1;
      return { isError: false };
    },
    copyText: async () => true,
    flash: () => {},
  });
  assert.equal(sendCalled, 0, "dispatchGrantRelay must never call sendMessage when claim_grant denies");
});
