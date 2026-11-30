import assert from "node:assert/strict";
import test from "node:test";
import {
  mountContextView,
  type ContextLogicalTool,
  type ContextSnapshotData,
  type ContextToolResult,
  type SessionItem,
} from "../context-view.ts";
import { createHostRpcGate, type HostRpcCallOptions } from "../rpc-gate.ts";
import type { ToolCallOptions, ToolCallParams, ToolCallResult } from "../kit/bridge.ts";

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

interface WireCall {
  name: string;
  args: Record<string, unknown>;
  opts?: ToolCallOptions;
  resolve: (res: ToolCallResult) => void;
  reject: (err: Error) => void;
}

const flushMicrotasks = (): Promise<void> => new Promise((r) => setImmediate(r));

test("standalone host RPC gate strictly enforces maxInFlight === 1 under concurrent fetchOverviewDatasets + duplicate polls + user actions", async () => {
  let activeWireCount = 0;
  let observedMaxInFlight = 0;
  const wireDispatched: WireCall[] = [];
  const wireHistory: Array<{ name: string; args: Record<string, unknown> }> = [];

  const rpcGate = createHostRpcGate({
    callServerTool: <T = ToolCallResult>(params: ToolCallParams, opts?: ToolCallOptions): Promise<T> => {
      activeWireCount += 1;
      if (activeWireCount > observedMaxInFlight) {
        observedMaxInFlight = activeWireCount;
      }
      assert.equal(activeWireCount, 1, `concurrent tools/call detected for ${params.name}`);
      const args = (params.arguments ?? {}) as Record<string, unknown>;
      wireHistory.push({ name: params.name, args });
      return new Promise<T>((resolve, reject) => {
        wireDispatched.push({
          name: params.name,
          args,
          opts,
          resolve: (res) => {
            activeWireCount -= 1;
            resolve(res as T);
          },
          reject: (err) => {
            activeWireCount -= 1;
            reject(err);
          },
        });
      });
    },
  });

  const mapStandaloneTool = (
    logical: ContextLogicalTool,
    args: Record<string, unknown>,
    opts?: { timeout?: number; background?: boolean }
  ): Promise<ContextToolResult<unknown>> => {
    const rpcOpts: HostRpcCallOptions = {
      timeout: opts?.timeout,
      lane: opts?.background ? "preload" : "priority",
    };
    if (logical === "turns") return rpcGate.callTool<ContextToolResult<unknown>>("context_radar_turns", args, rpcOpts);
    if (logical === "hotspots") return rpcGate.callTool<ContextToolResult<unknown>>("context_radar_hotspots", args, rpcOpts);
    if (logical === "prepare_handoff") return rpcGate.callTool<ContextToolResult<unknown>>("radar_prepare_handoff", args, rpcOpts);
    return rpcGate.callTool<ContextToolResult<unknown>>("context_radar_ui_action", { action: logical, ...args }, rpcOpts);
  };

  const doc = new MiniDoc();
  const root = doc.createElement("div");
  const flashes: string[] = [];
  const handle = mountContextView(root as unknown as HTMLElement, {
    doc: doc as unknown as Document,
    embedded: false,
    isHidden: () => doc.hidden,
    callTool: mapStandaloneTool,
    copyText: async () => true,
    onMicroMsg: (m) => flashes.push(m),
    requestRefresh: async () => {},
  });

  const heroSession: SessionItem = {
    id: "sess-hero",
    title: "Hero Session",
    level: "compact",
    is_active: true,
    latest_context_tokens: 375_000,
    context_limit: 512_000,
    context_pct: 73.2,
    recommend_compact_tokens: 360_000,
    turns: 14,
    cache_hit_rate: 94.5,
  };
  const initialSnap: ContextSnapshotData = {
    mode: "snapshot",
    digest: "dig-0",
    summary: { shown_main_count: 1, running_main_count: 1 },
    ui_settings: {
      lang: "en",
      currency_code: "USD",
      fx_rate: 7.2,
      poll_interval_sec: 2,
      bg_poll_interval_sec: 5,
      compact_threshold: 360_000,
      allow_auto_handoff: true,
    },
    sessions: [heroSession],
  };

  // 1. Trigger snapshot update -> starts preloadHero() -> fetchOverviewDatasets("sess-hero", true)
  handle.update({
    lang: "en",
    snapshot: initialSnap,
    canCallTools: true,
    canMessage: true,
  });

  // Only `turns` may be in flight; `hotspots` must NOT have fired concurrently!
  assert.equal(wireDispatched.length, 1);
  assert.equal(wireDispatched[0].name, "context_radar_turns");
  assert.equal(activeWireCount, 1);
  assert.equal(observedMaxInFlight, 1);

  // 2. While `turns` is in flight, fire two background snapshot polls AND a user Settings Save action!
  const poll1Promise = rpcGate.callTool("context_radar_overview", { action: "snapshot", if_digest: "dig-1" }, { lane: "poll" });
  const poll2Promise = rpcGate.callTool("context_radar_overview", { action: "snapshot", if_digest: "dig-2" }, { lane: "poll" });

  // Poll #1 must be immediately superseded/coalesced by Poll #2 without hitting the wire
  const poll1Res = await poll1Promise;
  assert.equal(poll1Res.superseded, true);
  assert.equal(rpcGate.getStats().coalescedPolls, 1);

  // Open Settings drawer and click Save ("svs") to fire a high-priority user mutation (`set_prefs`)
  handle.toggleSettings();
  const saveBtn = root.findAll((el) => el.dataset.a === "svs")[0];
  assert.ok(saveBtn, "Settings Save button must exist");
  saveBtn.dispatchEvent("click");

  // Still strictly 1 in-flight wire call!
  assert.equal(activeWireCount, 1);
  assert.equal(observedMaxInFlight, 1);
  assert.equal(wireDispatched.length, 1);
  assert.equal(rpcGate.getStats().inFlight, 1);
  assert.equal(rpcGate.getStats().priorityQueued, 1);
  assert.equal(rpcGate.getStats().hasPendingPoll, true);

  // 3. Complete wire call #1 (`context_radar_turns`)
  wireDispatched.shift()!.resolve({
    structuredContent: {
      total_turns: 14,
      turns: [{ turn: 14, time_iso: "2026-11-30T15:00:00Z", context_tokens: 375_000, cache_hit_rate: 94.5, ttft_ms: 420, cost_usd: 0.12 }],
    },
  });
  await flushMicrotasks();

  // Wire call #2 MUST be the prioritized user action (`context_radar_ui_action` set_prefs), NOT poll or hotspots!
  assert.equal(activeWireCount, 1);
  assert.equal(observedMaxInFlight, 1);
  assert.equal(wireDispatched.length, 1);
  assert.equal(wireDispatched[0].name, "context_radar_ui_action");
  assert.equal(wireDispatched[0].args.action, "set_prefs");
  // Meanwhile `fetchOverviewDatasets` resumed after `turns` and queued `hotspots` in preloadQueue
  assert.equal(rpcGate.getStats().preloadQueued, 1);

  // 4. Complete wire call #2 (`context_radar_ui_action`)
  wireDispatched.shift()!.resolve({
    structuredContent: {
      ui_settings: { ...initialSnap.ui_settings, fx_rate: 7.2, allow_auto_handoff: true },
    },
  });
  await flushMicrotasks();

  // Wire call #3 is sequential `context_radar_hotspots` from `fetchOverviewDatasets`
  assert.equal(activeWireCount, 1);
  assert.equal(observedMaxInFlight, 1);
  assert.equal(wireDispatched.length, 1);
  assert.equal(wireDispatched[0].name, "context_radar_hotspots");

  // 5. Complete wire call #3 (`context_radar_hotspots`)
  wireDispatched.shift()!.resolve({
    structuredContent: {
      found: true,
      hotspots: [{ turn: 11, step_idx: 4, delta_tokens: 48_000, cause: "Large log output" }],
    },
  });
  await flushMicrotasks();

  // Wire call #4 is the single coalesced Poll #2 (`if_digest: "dig-2"`)
  assert.equal(activeWireCount, 1);
  assert.equal(observedMaxInFlight, 1);
  assert.equal(wireDispatched.length, 1);
  assert.equal(wireDispatched[0].name, "context_radar_overview");
  assert.equal(wireDispatched[0].args.if_digest, "dig-2");

  // 6. Complete wire call #4 (`context_radar_overview`)
  wireDispatched.shift()!.resolve({
    structuredContent: { mode: "snapshot", unchanged: true, digest: "dig-2", server_ms: 2 },
  });
  const poll2Res = await poll2Promise;
  await flushMicrotasks();

  assert.equal(poll2Res.superseded, undefined);
  assert.equal(activeWireCount, 0);
  assert.equal(observedMaxInFlight, 1);
  assert.equal(rpcGate.getStats().maxInFlight, 1);
  assert.deepEqual(
    wireHistory.map((c) => c.name),
    ["context_radar_turns", "context_radar_ui_action", "context_radar_hotspots", "context_radar_overview"]
  );
  assert.ok(root.textContent.includes("Large log output"), "Overview tray must render sequential hotspots result");
  assert.ok(flashes.includes("✓ Saved"), "Prioritized user settings save must succeed");

  handle.destroy();
  rpcGate.dispose();
});

test("standalone host RPC gate retries transient concurrency error once after 180ms backoff while keeping maxInFlight === 1", async () => {
  let active = 0;
  let maxActive = 0;
  let attempts = 0;
  const scheduledBackoffs: Array<{ fn: () => void; ms: number }> = [];

  const gate = createHostRpcGate({
    scheduler: {
      setTimeout: (fn, ms) => {
        const entry = { fn, ms };
        scheduledBackoffs.push(entry);
        return entry;
      },
      clearTimeout: () => {},
    },
    callServerTool: async <T = ToolCallResult>(params: ToolCallParams): Promise<T> => {
      active += 1;
      if (active > maxActive) maxActive = active;
      attempts += 1;
      try {
        await Promise.resolve();
        if (params.name === "context_radar_ui_action" && attempts === 1) {
          throw new Error("Server busy: too many concurrent requests");
        }
        return { structuredContent: { ok: true, attempt: attempts } } as unknown as T;
      } finally {
        active -= 1;
      }
    },
  });

  const actionP = gate.callTool("context_radar_ui_action", { action: "dismiss_grant", grant_id: "g1" });
  const pollP = gate.callTool("context_radar_overview", { action: "snapshot", fresh: true }, { lane: "poll" });
  await flushMicrotasks();

  // First attempt threw transient concurrency error and armed 180ms backoff; poll must STILL wait (`inFlight === 1`)!
  assert.equal(scheduledBackoffs.length, 1);
  assert.equal(scheduledBackoffs[0].ms, 180);
  assert.equal(gate.getStats().inFlight, 1);
  assert.equal(attempts, 1);

  scheduledBackoffs[0].fn();
  const [actionRes, pollRes] = await Promise.all([actionP, pollP]);
  assert.equal((actionRes.structuredContent as { attempt?: number })?.attempt, 2);
  assert.equal((pollRes.structuredContent as { attempt?: number })?.attempt, 3);
  assert.equal(maxActive, 1);
  assert.equal(gate.getStats().maxInFlight, 1);
  gate.dispose();
});
