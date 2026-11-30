import assert from "node:assert/strict";
import fs from "node:fs";
import path from "node:path";
import test from "node:test";
import vm from "node:vm";
import { fileURLToPath } from "node:url";
import { transformSync } from "esbuild";
import { checkEnNoCjk, checkI18nParity, checkPanelInvariants, DARK_BG_HEX, FAMILY_TOKENS, HARD_MAX_BYTES, LIGHT_OK_HEX } from "./kit/guard.ts";
import {
  canAutoRelayGrant, coldKind, dispatchGrantRelay, fmtDur, getCold, getLiveDot, getLivePhaseBadge, I18N, mountContextView,
  type ContextSnapshotData, type ContextViewHandle, type ContextViewHost, type ContextViewState, type LangCode, type SessionItem,
} from "./context-view.ts";

const __dirname = path.dirname(fileURLToPath(import.meta.url));
const DIST_HTML = path.join(__dirname, "dist", "panel.html");
const THEME_CSS = path.join(__dirname, "theme.css");
const VIEW_TS = path.join(__dirname, "view.ts");
const CTX_VIEW_TS = path.join(__dirname, "context-view.ts");
const BRIDGE_TS = path.join(__dirname, "kit", "bridge.ts");
const stripTs = (tsCode: string): string => transformSync(tsCode, { loader: "ts" }).code;

class MockText {
  textContent: string;
  parent: MockEl | null = null;
  constructor(text: unknown) { this.textContent = String(text); }
  remove(): void {
    if (!this.parent) return;
    const i = this.parent.childNodes.indexOf(this);
    if (i >= 0) this.parent.childNodes.splice(i, 1);
    this.parent = null;
  }
}

class MockEl {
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
  childNodes: Array<MockEl | MockText> = [];
  parent: MockEl | null = null;
  listeners = new Map<string, Set<(ev: unknown) => void>>();
  doc: MockDoc | null = null;
  classList = {
    toggle: (c: string, on?: boolean) => {
      const s = new Set(this.className.split(/\s+/).filter(Boolean));
      on ? s.add(c) : s.delete(c);
      this.className = [...s].join(" ");
    },
  };
  constructor(tag = "div", doc: MockDoc | null = null) { this.tag = tag; this.doc = doc; }
  get parentElement(): MockEl | null { return this.parent; }
  get children(): MockEl[] { return this.childNodes.filter((c): c is MockEl => c instanceof MockEl); }
  get firstChild(): MockEl | MockText | null { return this.childNodes[0] || null; }
  get firstElementChild(): MockEl | null { return this.children[0] || null; }
  get lastElementChild(): MockEl | null { const ch = this.children; return ch[ch.length - 1] || null; }
  get textContent(): string { return this.childNodes.length ? this.childNodes.map((c) => c.textContent).join("") : this._text; }
  set textContent(v: unknown) { this.childNodes = []; this._text = String(v); }
  getAttribute(k: string): string | null { return k in this.attrs ? this.attrs[k] : null; }
  setAttribute(k: string, v: string): void {
    this.attrs[k] = String(v);
    if (k === "title") this.title = String(v);
    if (k === "disabled") this.disabled = true;
    if (k === "value") this.value = String(v);
    if (k === "checked") this.checked = true;
    if (k.startsWith("data-")) this.dataset[k.slice(5)] = String(v);
  }
  appendChild<T extends MockEl | MockText>(c: T): T { c.parent = this; this.childNodes.push(c); return c; }
  replaceChildren(...nodes: Array<MockEl | MockText>): void {
    for (const c of this.childNodes) c.parent = null;
    this.childNodes = [];
    for (const n of nodes) this.appendChild(n);
  }
  insertBefore<T extends MockEl | MockText>(el: T, ref: MockEl | MockText | null): T {
    el.parent = this;
    const i = this.childNodes.indexOf(el);
    if (i >= 0) this.childNodes.splice(i, 1);
    const r = ref ? this.childNodes.indexOf(ref) : -1;
    r >= 0 ? this.childNodes.splice(r, 0, el) : this.childNodes.push(el);
    return el;
  }
  remove(): void {
    if (!this.parent) return;
    const i = this.parent.childNodes.indexOf(this);
    if (i >= 0) this.parent.childNodes.splice(i, 1);
    this.parent = null;
  }
  contains(node: MockEl | MockText | null): boolean {
    let cur: MockEl | MockText | null = node;
    while (cur) { if (cur === this) return true; cur = cur.parent; }
    return false;
  }
  focus(): void { if (this.doc) this.doc.activeElement = this; }
  addEventListener(type: string, fn: (ev: unknown) => void): void {
    let set = this.listeners.get(type);
    if (!set) { set = new Set(); this.listeners.set(type, set); }
    set.add(fn);
  }
  removeEventListener(type: string, fn: (ev: unknown) => void): void { this.listeners.get(type)?.delete(fn); }
  dispatchEvent(type: string, extra: Record<string, unknown> = {}): void {
    const ev = { type, target: this, preventDefault() {}, stopPropagation() {}, ...extra };
    let cur: MockEl | null = this;
    while (cur) {
      for (const fn of cur.listeners.get(type) ?? []) fn(ev);
      cur = cur.parent;
    }
  }
  matches(sel: string): boolean {
    if (sel === "[data-a]") return "a" in this.dataset || "data-a" in this.attrs;
    const m = sel.match(/^\[([^=\]]+)="([^"]*)"\]$/);
    if (m) return this.getAttribute(m[1]) === m[2];
    const dm = sel.match(/^\[data-a="([^"]+)"\]\[data-i="([^"]+)"\]$/);
    if (dm) return this.dataset.a === dm[1] && this.dataset.i === dm[2];
    return false;
  }
  closest(sel: string): MockEl | null {
    let cur: MockEl | null = this;
    while (cur) { if (cur.matches(sel)) return cur; cur = cur.parent; }
    return null;
  }
  findAll(pred: (el: MockEl) => boolean): MockEl[] {
    const out: MockEl[] = [];
    if (pred(this)) out.push(this);
    for (const c of this.children) out.push(...c.findAll(pred));
    return out;
  }
  querySelector(sel: string): MockEl | null { return this.findAll((e) => e.matches(sel))[0] ?? null; }
  querySelectorAll(sel: string): MockEl[] { return this.findAll((e) => e.matches(sel)); }
}

class MockDoc {
  hidden = false;
  activeElement: MockEl | null = null;
  documentElement = new MockEl("html", this);
  body = new MockEl("body", this);
  createElement(t: string): MockEl { return new MockEl(t, this); }
  createElementNS(_ns: string, t: string): MockEl { return new MockEl(t, this); }
  createTextNode(t: unknown): MockText { return new MockText(t); }
}

const mkSess = (id: string, title: string, extra: Partial<SessionItem> = {}): SessionItem => ({
  id, title, level: "ok", is_active: false, pinned: false, archived: false,
  latest_context_tokens: 50000, context_limit: 512000, context_pct: 9.8,
  cache_hit_rate: 95, median_stream_tps: 120, latest_stream_tps: 999, e2e_tps: 60,
  cost_usd: 1.0, cost_cny: 7.2, turns: 10, subagents: [], ...extra,
});

function mountViewForTest(opts: {
  lang?: LangCode;
  embedded?: boolean;
  canCallTools?: boolean;
  canMessage?: boolean;
  callTool?: ContextViewHost["callTool"];
  sendMessage?: ContextViewHost["sendMessage"];
} = {}) {
  const doc = new MockDoc();
  const root = doc.createElement("div");
  const flashes: string[] = [];
  const copied: string[] = [];
  let refreshes = 0;
  let state: ContextViewState = {
    lang: opts.lang ?? "en",
    snapshot: null,
    canCallTools: opts.canCallTools ?? true,
    canMessage: opts.canMessage ?? true,
  };
  const handle: ContextViewHandle = mountContextView(root as unknown as HTMLElement, {
    doc: doc as unknown as Document,
    embedded: opts.embedded ?? false,
    isHidden: () => doc.hidden,
    callTool: opts.callTool ?? (async () => ({ structuredContent: {} })),
    sendMessage: opts.sendMessage,
    copyText: async (t) => { copied.push(t); return true; },
    notifyFlash: (m) => { flashes.push(m); },
    onMicroMsg: (m) => { flashes.push(m); },
    requestRefresh: async () => { refreshes += 1; },
  });
  const update = (patch: Partial<ContextViewState>) => { state = { ...state, ...patch }; handle.update(state); };
  update({});
  const scope = () => root.children[0];
  const byCls = (cls: string) => root.findAll((e) => e.className.split(/\s+/).includes(cls));
  const byAct = (a: string, i?: string) => root.findAll((e) => e.dataset.a === a && (i === undefined || e.dataset.i === i));
  return { doc, root, scope, handle, update, byCls, byAct, flashes, copied, getRefreshes: () => refreshes };
}

test("panel/dist/panel.html meets Lucid Indigo Panel Kit invariants, <=10 MiB SEP-1865 limit, CSP, i18n parity, and anti-flicker guarantees", () => {
  assert.ok(fs.existsSync(DIST_HTML), "panel/dist/panel.html must exist");
  const html = fs.readFileSync(DIST_HTML, "utf8");
  const cssSrc = fs.readFileSync(THEME_CSS, "utf8");
  const viewSrc = fs.readFileSync(VIEW_TS, "utf8");
  const ctxSrc = fs.readFileSync(CTX_VIEW_TS, "utf8");
  const bytes = Buffer.byteLength(html, "utf8");

  const report = checkPanelInvariants(html, { maxBytes: HARD_MAX_BYTES, bootPlaceholder: "/*__CONTEXT_RADAR_BOOT__*/" });
  assert.equal(report.ok, true, `Panel Kit guard failed:\n- ${report.errors.join("\n- ")}`);
  assert.ok(bytes <= HARD_MAX_BYTES, `panel.html must land <=${HARD_MAX_BYTES} B, got ${bytes} B`);
  assert.ok(html.includes('<meta name="color-scheme" content="dark">'));
  assert.ok(html.includes(`style="background:${DARK_BG_HEX};color-scheme:dark"`));
  assert.ok(html.includes(`<body style="background:${DARK_BG_HEX}">`));
  assert.ok(html.includes("/*__CONTEXT_RADAR_BOOT__*/") && html.includes("window.__CONTEXT_RADAR_BOOT__"));
  assert.ok(html.includes("background:var(--bg)") && !/html,body\{[^}]*--color-background-primary/.test(html));
  assert.ok(html.includes('class="boot-frame"'));

  const darkRoot = html.match(/:root\{([^}]+)\}/)?.[1] || "";
  const lightRoot = html.match(/:root\[data-theme="?light"?\]\{([^}]+)\}/)?.[1] || "";
  assert.ok(darkRoot && lightRoot);
  for (const tok of FAMILY_TOKENS) {
    assert.ok(darkRoot.includes(`${tok}:`) && lightRoot.includes(`${tok}:`));
  }
  assert.ok(lightRoot.toUpperCase().includes(`--OK:${LIGHT_OK_HEX}`));
  assert.equal(/prefers-color-scheme/i.test(html) || /prefers-color-scheme/i.test(cssSrc), false);
  assert.ok(html.includes("prefers-reduced-motion:reduce"));
  const keyframes = [...html.matchAll(/@keyframes\s+[^{]+\{[\s\S]*?\}\}/g)].map((m) => m[0]);
  assert.ok(keyframes.length >= 2);
  for (const kf of keyframes) assert.equal(/opacity\s*:\s*0(?![.\d])/i.test(kf), false);
  assert.equal(/\b(?:inner|outer)HTML\b/.test(viewSrc) || /\b(?:inner|outer)HTML\b/.test(ctxSrc) || /\b(?:inner|outer)HTML\b/.test(html), false);
  assert.ok(html.includes("default-src 'none'") && !/https?:\/\//i.test(html) && !/<link\b/i.test(html) && !/<script[^>]+src=/i.test(html));
  const scripts = [...html.matchAll(/<script(?:\s+type="module")?>([\s\S]*?)<\/script>/g)].map((m) => m[1]);
  assert.equal(scripts.length, 1);
  assert.doesNotThrow(() => new vm.Script(scripts[0]));
  assert.doesNotThrow(() => new vm.Script(scripts[0].replace("/*__CONTEXT_RADAR_BOOT__*/", 'window.__CONTEXT_RADAR_BOOT__={"mode":"snapshot"};')));

  const enDict: Record<string, string> = {};
  const zhDict: Record<string, string> = {};
  I18N.forEach(([en, zh], idx) => { enDict[`k${idx}`] = en; zhDict[`k${idx}`] = zh; });
  for (const src of [ctxSrc, viewSrc]) {
    for (const m of src.matchAll(/\btr(?:S)?\("([^"\n|]+)\|([^"\n|]+)"/g)) {
      enDict[`tr_${Object.keys(enDict).length}`] = m[1];
      zhDict[`tr_${Object.keys(zhDict).length}`] = m[2];
    }
  }
  assert.equal(checkI18nParity(enDict, zhDict).ok, true);
  assert.equal(checkEnNoCjk(enDict).ok, true);

  assert.ok(html.includes("com.google.antigravity/message"));
  assert.ok(html.includes("context_radar_overview") && html.includes("radar_prepare_handoff") && !html.includes("context_radar_prepare_handoff"));
  assert.ok(cssSrc.includes('html[data-view="handoff"]:not([data-can-msg="1"]) .cr-cap-msg'));
  assert.ok(cssSrc.includes('.cr-scope:not([data-can-msg="1"]) .cr-cap-msg'));
  assert.ok(cssSrc.includes(".cr-li .bar>i{position:absolute"));
  assert.ok(html.includes("<title>Context Radar</title>") && !cssSrc.includes("--buncss-"));
});

test("kit/bridge.ts skips size-changed RPCs in aux_pane/global and enables them in inline mode", async () => {
  const { App, LATEST_PROTOCOL_VERSION } = await import(BRIDGE_TS);
  async function runConnect(hostContext: Record<string, unknown>, opts = { autoResize: true }) {
    const sent: Array<{ method?: string; id?: unknown }> = [];
    const listeners = new Map<string, (ev: unknown) => void>();
    const g = globalThis as Record<string, unknown>;
    const [origWin, origDoc, origRO, origRAF] = [g.window, g.document, g.ResizeObserver, g.requestAnimationFrame];
    let observedCount = 0;
    const parentTarget = {
      postMessage(msg: { method?: string; id?: unknown }) {
        sent.push(msg);
        if (msg.method === "ui/initialize") {
          queueMicrotask(() => listeners.get("message")?.({
            source: parentTarget,
            data: { jsonrpc: "2.0", id: msg.id, result: { protocolVersion: LATEST_PROTOCOL_VERSION, hostCapabilities: { serverTools: {} }, hostInfo: { name: "test-host", version: "1.0" }, hostContext } },
          }));
        }
      },
    };
    g.window = { parent: parentTarget, innerWidth: 380, requestAnimationFrame: (fn: () => void) => { fn(); return 1; }, addEventListener: (t: string, fn: (e: unknown) => void) => listeners.set(t, fn), removeEventListener: (t: string) => listeners.delete(t) };
    g.document = { documentElement: { style: { height: "" }, getAttribute: () => null, setAttribute: () => {}, getBoundingClientRect: () => ({ height: 320 }) }, body: { style: {} } };
    g.ResizeObserver = class { observe() { observedCount += 1; } disconnect() {} };
    g.requestAnimationFrame = (fn: () => void) => { fn(); return 1; };
    try {
      const bridge = new App({ name: "context-radar-mcp", version: "1.0.0" }, {}, opts);
      await bridge.connect();
      bridge.close();
      return { sent, observedCount };
    } finally { g.window = origWin; g.document = origDoc; g.ResizeObserver = origRO; g.requestAnimationFrame = origRAF; }
  }
  const paneRes = await runConnect({ theme: "dark", displayMode: "inline" });
  assert.equal(paneRes.observedCount, 0);
  assert.equal(paneRes.sent.some((m) => m.method === "ui/notifications/size-changed"), false);
  const inlineRes = await runConnect({ theme: "dark", displayMode: "inline", containerDimensions: { maxHeight: 600 } });
  assert.ok(inlineRes.observedCount > 0);
  assert.equal(inlineRes.sent.some((m) => m.method === "ui/notifications/size-changed"), true);
});

test("kit/bridge.ts ignores transparent or translucent --color-background-primary and parseColorLum rejects low alpha", async () => {
  const { applyHostStyleVariables, parseColorLum } = await import(BRIDGE_TS);
  const applied = new Map<string, string>();
  const target = { style: { setProperty: (k: string, v: string) => applied.set(k, v) } };
  for (const badBg of ["", "   ", "transparent", "TRANSPARENT", "rgba(0, 0, 0, 0)", "rgba(11, 13, 18, 0.5)", "rgba(11, 13, 18, 0.89)", "rgb(11 13 18 / 0)", "rgb(11 13 18 / 50%)", "hsla(0, 0%, 10%, 0.4)", "#0B0D1200", "#0B0D1280", "#0000"]) {
    applied.clear();
    applyHostStyleVariables({ "--color-background-primary": badBg, "--color-text-primary": "#F2F4F8" }, target);
    assert.equal(applied.has("--color-background-primary"), false);
    assert.equal(applied.get("--color-text-primary"), "#F2F4F8");
  }
  for (const okBg of ["#0B0D12", "#F8FAFD", "#0B0D12ff", "#0B0D12f0", "rgb(11, 13, 18)", "rgba(11, 13, 18, 1)", "rgba(11, 13, 18, 0.95)", "rgb(11 13 18 / 100%)"]) {
    applied.clear();
    applyHostStyleVariables({ "--color-background-primary": okBg }, target);
    assert.equal(applied.get("--color-background-primary"), okBg);
  }
  for (const bad of ["transparent", "rgba(255, 255, 255, 0)", "rgba(255, 255, 255, 0.49)", "rgb(255 255 255 / 20%)", "#ffffff00", "#ffffff7f", "#fff0"]) assert.equal(parseColorLum(bad), null);
  assert.ok((parseColorLum("#0B0D12") ?? 1) < 0.15 && (parseColorLum("#F8FAFD") ?? 0) > 0.9);
  assert.ok((parseColorLum("rgba(11, 13, 18, 0.8)") ?? 1) < 0.15 && (parseColorLum("#f8fafdcc") ?? 0) > 0.9);
});

test("auto_compact gating enforces inline ownership, side-pane canDirectCid, subagent/auto flags, and official ui/message without target:new", async () => {
  const mkGrant = (ov: Record<string, unknown> = {}) => ({
    grant_id: "g1", kind: "compact", conversation_id: "c1", workspace: "/ws/a",
    compact_command: "/compact preserve X", handoff_prompt: "handoff...",
    auto_fire: true, allow_auto_handoff: true, acp_proxy_active: false,
    claimed: false, compact_status: "", handoff_conversation_id: "", running_subagent_count: 0, ...ov,
  });
  const snap: ContextSnapshotData = { daemon_workspace: "/ws/a", summary: { running_main_count: 3 }, sessions: [{ id: "c1", title: "C1", is_active: true, workspace: "/ws/a" }] };
  const base = { canMessage: true, canCallTools: true, hidden: false, snapshot: snap, ownerCid: "", allowAutoHandoff: true, attemptedGrants: new Set<string>() };

  assert.equal(canAutoRelayGrant({ ...base, p: mkGrant(), isInline: true }), "auto_compact");
  assert.equal(canAutoRelayGrant({ ...base, p: mkGrant({ running_subagent_count: 2 }), isInline: true }), "auto_compact");
  for (const ov of [{ auto_fire: false }, { allow_auto_handoff: false }, { claimed: true }, { compact_status: "sent" }, { acp_proxy_active: true }]) {
    assert.equal(canAutoRelayGrant({ ...base, p: mkGrant(ov), isInline: true }), "");
  }
  assert.equal(canAutoRelayGrant({ ...base, p: mkGrant(), isInline: false }), "");
  assert.equal(canAutoRelayGrant({ ...base, ownerCid: "c1", p: mkGrant(), isInline: false }), "auto_compact");
  assert.equal(canAutoRelayGrant({ ...base, ownerCid: "c1", p: mkGrant({ acp_proxy_active: true }), isInline: false }), "");
  snap.daemon_workspace = "/ws/My Project";
  assert.equal(canAutoRelayGrant({ ...base, ownerCid: "c1", p: mkGrant({ workspace: "file:///ws/My%20Project/" }), isInline: false }), "auto_compact");
  snap.daemon_workspace = "/ws/a";
  assert.equal(canAutoRelayGrant({ ...base, ownerCid: "c-other", p: mkGrant(), isInline: false }), "");
  snap.summary!.running_main_count = 1;
  assert.equal(canAutoRelayGrant({ ...base, p: mkGrant(), isInline: false }), "auto_compact");
  assert.equal(canAutoRelayGrant({ ...base, p: mkGrant({ workspace: "/ws/other" }), isInline: false }), "");
  assert.equal(canAutoRelayGrant({ ...base, allowAutoHandoff: false, p: mkGrant(), isInline: false }), "");

  const toolCalls: Array<{ tool: string; args: Record<string, unknown> }> = [];
  const sentMessages: Array<{ text: string; meta: unknown }> = [];
  const copied: string[] = [];
  let inlineStatus = "pending";
  let sendReply: () => { isError?: boolean; content?: Array<{ text?: string }> } = () => ({ isError: false });

  await dispatchGrantRelay({
    grant: mkGrant({ grant_id: "g-inline", workspace: "/ws/inline-card", running_subagent_count: 2 }),
    claimMode: "auto_compact", isInline: true, isCmp: true, lang: "en", canMessage: true, canCallTools: true, ownerCid: "", snapshot: snap,
    callTool: async (tool, args) => { toolCalls.push({ tool, args }); return { structuredContent: { claimed: true } }; },
    sendMessage: async (text, meta) => { sentMessages.push({ text, meta }); return sendReply(); },
    copyText: async (t) => { copied.push(t); return true; }, flash: () => {},
    onInlineState: (s) => { inlineStatus = s; },
  });
  assert.equal(toolCalls[0].tool, "claim_grant");
  assert.equal(toolCalls[0].args.workspace, "/ws/inline-card");
  assert.deepEqual(sentMessages[0], { text: "/compact preserve X", meta: undefined });
  assert.deepEqual(toolCalls[1], { tool: "record_compact", args: { grant_id: "g-inline", status: "sent" } });
  assert.equal(inlineStatus, "compacted");

  toolCalls.length = 0; copied.length = 0;
  sendReply = () => ({ isError: true, content: [{ text: "host rejected" }] });
  await dispatchGrantRelay({
    grant: mkGrant({ grant_id: "g-pane" }), claimMode: "auto_compact", isInline: false, isCmp: true, lang: "en", canMessage: true, canCallTools: true, ownerCid: "", snapshot: snap,
    callTool: async (tool, args) => { toolCalls.push({ tool, args }); return { structuredContent: { claimed: true } }; },
    sendMessage: async (text, meta) => { sentMessages.push({ text, meta }); return sendReply(); },
    copyText: async (t) => { copied.push(t); return true; }, flash: () => {},
  });
  assert.deepEqual(toolCalls[1], { tool: "record_compact", args: { grant_id: "g-pane", status: "fallback_copied:host rejected" } });
  assert.deepEqual(copied, ["/compact preserve X"]);

  toolCalls.length = 0; copied.length = 0;
  sendReply = () => { throw new Error("Method not found"); };
  await dispatchGrantRelay({
    grant: mkGrant({ grant_id: "g-err" }), claimMode: "auto_compact", isInline: true, isCmp: true, lang: "en", canMessage: true, canCallTools: true, ownerCid: "", snapshot: snap,
    callTool: async (tool, args) => { toolCalls.push({ tool, args }); return { structuredContent: { claimed: true } }; },
    sendMessage: async () => sendReply(), copyText: async (t) => { copied.push(t); return true; }, flash: () => {},
  });
  assert.deepEqual(toolCalls[1], { tool: "record_compact", args: { grant_id: "g-err", status: "error:Method not found" } });

  toolCalls.length = 0; sentMessages.length = 0; copied.length = 0;
  assert.equal(canAutoRelayGrant({ ...base, canCallTools: false, p: mkGrant(), isInline: true }), "");
  await dispatchGrantRelay({
    grant: mkGrant({ grant_id: "g-no-tools" }), claimMode: "manual_compact", isInline: false, isCmp: true, lang: "en", canMessage: true, canCallTools: false, ownerCid: "", snapshot: snap,
    callTool: async (tool, args) => { toolCalls.push({ tool, args }); return { structuredContent: { claimed: true } }; },
    sendMessage: async (text, meta) => { sentMessages.push({ text, meta }); return { isError: false }; },
    copyText: async (t) => { copied.push(t); return true; }, flash: () => {},
  });
  assert.equal(sentMessages.length, 0);
  assert.equal(toolCalls.length, 0);
  assert.deepEqual(copied, ["/compact preserve X"]);
});

test("non-force periodic poll updates DOM on digest change, skips render on unchanged, clears error on recovery, and uses 15s timeout", async () => {
  const viewSrc = fs.readFileSync(VIEW_TS, "utf8");
  const applyM = viewSrc.match(/function applySnapshot\([\s\S]*?\n\}/);
  const refreshM = viewSrc.match(/async function refreshSnapshot\([\s\S]*?\n\}/);
  assert.ok(applyM && refreshM);
  let renderedTokens = 100000, renderCount = 0;
  const calls: Array<{ name: string; args: Record<string, unknown>; opts?: { timeout?: number } }> = [];
  const replyQueue: Array<Record<string, unknown>> = [];
  const sandbox = {
    DB: "dashboard", D: { hidden: false }, DE: { lang: "en" }, M: Math, performance: { now: () => 100 }, now: () => 1000,
    st: () => 1, ct: () => {}, num: (v: unknown) => Number(v) || 0, L: (i: number) => `L${i}`, parseLoc: () => "",
    parseTheme: (v: unknown) => (v === "light" || v === "dark" ? v : "system"), parseHostTheme: (v: unknown) => (v === "light" ? "light" : "dark"),
    K_AAH: "allow_auto_handoff", K_ST: "settings", K_DIG: "digest", K_SN0: "snapshot", K_SM: "server_ms", K_ERR: "isError", K_GA: "generated_at",
    K_US: "ui_settings", K_TH: "theme", K_LHT: "last_host_theme", K_PI: "poll_interval_sec",
    themeLocked: true, themePref: "system", lastHostTheme: "dark", hostThemeLocked: 0, bridge: {},
    viewMode: "dashboard", canCallTools: true, inFlightPoll: false, queuedForce: false, pollSeq: 0, inFlightSeq: 0,
    refreshing: false, showSpinner: false, spinTimer: null, lastDigest: "d1",
    snapshot: { mode: "snapshot", digest: "d1", sessions: [{ id: "c1", latest_context_tokens: 100000 }] },
    loadingInitial: false, errorText: "", serverMs: 0, ewmaRttMs: null, pollErrors: 0, lastSyncTs: 0, unchangedHits: 0,
    langLocked: true, lang: "en", allowAutoHandoff: true, viewHandle: { getSnapshotArgs: () => ({ limit: 25, show_history: false, include_archived: false }), preloadHero: () => {} },
    cancelPoll: () => {}, scheduleNextPoll: () => {}, saveCachedSnap: () => {}, flashMicro: () => {},
    render: () => { renderCount += 1; renderedTokens = sandbox.snapshot?.sessions?.[0]?.latest_context_tokens ?? renderedTokens; },
    callTool: async (name: string, args: Record<string, unknown>, opts?: { timeout?: number }) => { calls.push({ name, args, opts }); return replyQueue.shift(); },
    refreshSnapshot: null as unknown as (force: boolean) => Promise<void>,
  };
  vm.runInNewContext(stripTs(`${applyM[0]}\n${refreshM[0]}`) + `\nthis.refreshSnapshot = refreshSnapshot;`, sandbox);
  replyQueue.push({ isError: false, structuredContent: { mode: "snapshot", digest: "d2", server_ms: 4, sessions: [{ id: "c1", latest_context_tokens: 245000 }] } });
  await sandbox.refreshSnapshot(false);
  assert.equal(calls[0].name, "context_radar_overview");
  assert.equal(calls[0].args.if_digest, "d1");
  assert.equal(calls[0].opts?.timeout, 15000);
  assert.equal(renderCount, 1);
  assert.equal(renderedTokens, 245000);
  replyQueue.push({ isError: false, structuredContent: { mode: "snapshot", unchanged: true, digest: "d2", server_ms: 2 } });
  await sandbox.refreshSnapshot(false);
  assert.equal(renderCount, 1);
  assert.equal(sandbox.unchangedHits, 1);
  sandbox.errorText = "Sync: timeout";
  replyQueue.push({ isError: false, structuredContent: { mode: "snapshot", unchanged: true, digest: "d2", server_ms: 2 } });
  await sandbox.refreshSnapshot(false);
  assert.equal(sandbox.errorText, "");
  assert.equal(renderCount, 2);
});

test("kept-alive pane reveal hooks (ResizeObserver, IntersectionObserver, onhostcontextchanged, pointerenter) trigger fresh overview refresh", () => {
  const viewSrc = fs.readFileSync(VIEW_TS, "utf8");
  const canForceM = viewSrc.match(/const canForceDb = [\s\S]*?;\n/)!;
  const forceNowM = viewSrc.match(/const forceNow = [\s\S]*?;\n/)!;
  const setupObsM = viewSrc.match(/function setupRevealObservers\([\s\S]*?\n\}/)!;
  const hostChgM = viewSrc.match(/bridge\.onhostcontextchanged = [\s\S]*?;\n/)!;
  const ptrM = viewSrc.match(/onD\("pointerenter"[\s\S]*?\);\n/)!;
  assert.ok(canForceM && forceNowM && setupObsM && hostChgM && ptrM);
  type RoCb = (es: Array<{ contentRect: { width: number; height: number } }>) => void;
  type IoCb = (es: Array<{ isIntersecting: boolean }>) => void;
  let roCb: RoCb | null = null;
  let ioCb: IoCb | null = null;
  let ptrCb: (() => void) | null = null, fakeNow = 1000;
  const refreshes: Array<{ force: boolean; showSynced: boolean }> = [];
  const listeners: Record<string, { fn: () => void; opts?: { passive?: boolean } }> = {};
  const sandbox = {
    DB: "dashboard", D: { hidden: false }, DE: { clientWidth: 420, clientHeight: 800 },
    viewMode: "dashboard", canCallTools: true, lastForceTs: 0, lastSyncTs: 0, obsRo: null, obsIo: null, now: () => fakeNow,
    onD: (ev: string, fn: () => void, opts?: { passive?: boolean }) => { listeners[ev] = { fn, opts }; if (ev === "pointerenter") ptrCb = fn; },
    syncNow: () => {}, scheduleNextPoll: () => {},
    ResizeObserver: class { constructor(cb: RoCb) { roCb = cb; } observe() {} disconnect() {} },
    IntersectionObserver: class { constructor(cb: IoCb) { ioCb = cb; } observe() {} disconnect() {} },
    bridge: {} as { onhostcontextchanged?: (ctx: unknown) => void }, syncHostContext: () => {},
    refreshSnapshot: (force: boolean, showSynced: boolean) => { refreshes.push({ force, showSynced }); },
  };
  vm.runInNewContext(stripTs(`${canForceM[0]}\n${forceNowM[0]}\n${setupObsM[0]}\n${hostChgM[0]}\n${ptrM[0]}`) + `\nsetupRevealObservers();`, sandbox);
  (roCb as RoCb | null)?.([{ contentRect: { width: 0, height: 0 } }]);
  assert.equal(refreshes.length, 0);
  fakeNow += 500;
  (roCb as RoCb | null)?.([{ contentRect: { width: 420, height: 800 } }]);
  assert.deepEqual(refreshes, [{ force: true, showSynced: false }]);
  (ioCb as IoCb | null)?.([{ isIntersecting: false }]);
  fakeNow += 500;
  (ioCb as IoCb | null)?.([{ isIntersecting: true }]);
  assert.equal(refreshes.length, 2);
  fakeNow += 500;
  sandbox.bridge.onhostcontextchanged?.({ containerDimensions: { width: 420, height: 800 } });
  assert.equal(refreshes.length, 3);
  assert.equal(listeners.pointerenter?.opts?.passive, true);
  sandbox.lastSyncTs = fakeNow;
  fakeNow += 400;
  (ptrCb as (() => void) | null)?.();
  assert.equal(refreshes.length, 3);
  fakeNow += 600;
  (ptrCb as (() => void) | null)?.();
  assert.equal(refreshes.length, 4);
});

test("rich live telemetry: 4-state dots, phase badges, headroom, KV cache meter, hotspots mini-bars, whisper notices, and backward compat", async () => {
  const cssSrc = fs.readFileSync(THEME_CSS, "utf8");
  for (const cls of [".dt.run", ".dt.wait", ".dt.err"]) assert.ok(cssSrc.includes(cls));
  assert.ok(cssSrc.includes(".dt.run,.dt.wait{animation:cr-kp"));

  assert.equal(getLiveDot({ id: "1", title: "x", live_status: "ready", is_active: true }), "idle");
  assert.equal(getLiveDot({ id: "1", title: "x", live_status: "running", is_active: false }), "run");
  assert.equal(getLiveDot({ id: "1", title: "x", live_status: "waiting" }), "wait");
  assert.equal(getLiveDot({ id: "1", title: "x", live_status: "error" }), "err");
  assert.equal(getLiveDot({ id: "1", title: "x", is_active: true }), "run");
  assert.equal(getLiveDot({ id: "1", title: "x", is_active: false }), "idle");
  assert.deepEqual(getLivePhaseBadge({ id: "1", title: "x", live_status: "running", live_phase: "compacting", live_elapsed_sec: 12 }, "en"), { cls: "in", text: "Compacting · 12s" });
  assert.deepEqual(getLivePhaseBadge({ id: "1", title: "x", live_status: "waiting", live_phase: "compacting", live_elapsed_sec: 0 }, "en"), { cls: "wn", text: "Compacting" });
  assert.deepEqual(getLivePhaseBadge({ id: "1", title: "x", live_status: "waiting", live_elapsed_sec: 50 }, "en"), { cls: "wn", text: "Waiting · 50s" });
  assert.deepEqual(getLivePhaseBadge({ id: "1", title: "x", live_status: "error" }, "en"), { cls: "er", text: "Error" });
  assert.deepEqual(getLivePhaseBadge({ id: "1", title: "x", live_status: "running", live_phase: "compacting", live_elapsed_sec: 8 }, "zh-CN"), { cls: "in", text: "正在压缩 · 8 秒" });
  assert.deepEqual(getLivePhaseBadge({ id: "1", title: "x", live_status: "waiting", live_elapsed_sec: 50 }, "zh-CN"), { cls: "wn", text: "等待中 · 50 秒" });

  assert.equal(coldKind({ cold_cache_kind: "mid_loop_cold", cold_cache_sub_reason: "slow_turn_self_expiry" }, "en"), "Cache expired");
  assert.equal(coldKind({ cold_cache_kind: "mid_loop_cold", cold_cache_sub_reason: "replica_spillover" }, "en"), "Cache dropped");
  assert.equal(coldKind({ cold_cache_kind: "mid_loop_cold", cold_cache_sub_reason: "model_switch_cold" }, "en"), "Model switched");
  assert.equal(coldKind({ cold_cache_kind: "mid_loop_cold", cold_cache_sub_reason: "slow_turn_self_expiry" }, "zh-CN"), "缓存过期");
  assert.deepEqual(getCold({ id: "1", title: "x", cold_cache_breakdown: { turn_start_cold: 1, mid_loop_cold: 3, post_compact_cold: 0 }, mid_loop_breakdown: { slow_turn_self_expiry: 1, replica_spillover: 1, model_switch_cold: 1 } }), { t: 1, m: 3, p: 0, s: 1, r: 1, w: 1 });

  const turnsPayload = {
    total_turns: 2,
    turns: [
      { turn: 2, time_iso: "2026-11-24T08:50:00Z", context_tokens: 244000, cache_hit_rate: 95, ttft_ms: 1400, stream_tps: 64, e2e_tps: 41, thinking_tokens: 680, response_tokens: 320, cost_usd: 0.12, cost_cny: 0.86 },
      { turn: 1, time_iso: "2026-11-24T08:48:00Z", context_tokens: 120000, cache_hit_rate: 50, ttft_ms: 900, stream_tps: 50, thinking_tokens: 717, response_tokens: 0, cost_usd: 0.05, cost_cny: 0.36 },
    ],
  };
  const hotPayload = {
    found: true, recommended_distill_range: [10, 24],
    hotspots: [{ turn: 8, step_idx: 19, delta_tokens: 42000, context_after: 210000, cause: "large_read" }, { turn: 5, step_idx: 12, delta_tokens: 18000, context_after: 150000, cause: "tool_dump" }],
  };
  const v = mountViewForTest({
    callTool: async (tool) => ({ structuredContent: tool === "turns" ? turnsPayload : tool === "hotspots" ? hotPayload : {} }),
  });
  const richHero = {
    id: "c-rich", title: "Rich Session", level: "ok", is_active: true, live_status: "waiting", live_phase: "compacting", live_elapsed_sec: 50,
    cross_model_compact: true, latest_context_tokens: 244000, context_limit: 512000, context_pct: 48.0, remaining_context_tokens: 268000,
    peak_context_tokens: 340000, just_compacted: true, cache_hit_rate: 92.5, cold_cache_count: 0, latest_ttft_ms: 1400, latest_stream_tps: 64,
    e2e_tps: 41, checkpoint_count: 2, total_thinking_tokens: 9656, total_response_tokens: 4544, thinking_share_pct: 68,
    last_loop_steps: 6, last_loop_cost_usd: 0.42, last_loop_cost_cny: 3.02, cost_usd: 1.85, cost_cny: 13.32, turns: 14, subagents: [],
  };
  v.update({ snapshot: { mode: "snapshot", summary: { shown_main_count: 1, running_main_count: 1, active_carbon_count: 3, carbon_concurrency_warning: true }, sessions: [richHero], orphan_subagents: [] } });
  await new Promise((r) => setImmediate(r));
  const insp = v.byCls("cr-insp")[0];
  assert.equal(insp.hidden, false);
  assert.equal(insp.getAttribute("data-tone"), "ok");
  assert.equal(insp.findAll((e) => e.className.includes("cr-pill"))[0].textContent, "Compacted");
  assert.ok(v.byCls("cr-ih-sub")[0].textContent.includes("14 turns") && v.byCls("cr-ih-sub")[0].textContent.includes("3 parallel"));
  assert.equal(v.byCls("cr-fig-v")[0].textContent, "244.0k");
  assert.equal(v.byCls("cr-fig-of")[0].textContent, "/ 512.0k");
  assert.equal(v.byCls("cr-fig-pct")[0].textContent, "48.0%");
  assert.equal(v.byCls("cr-fig-rem")[0].textContent, "Peak 340.0k · 268.0k left");
  const kpiText = v.byCls("cr-kpi")[0].textContent;
  assert.ok(kpiText.includes("92.5%") && kpiText.includes("64/41 tok/s") && kpiText.includes("$1.85") && kpiText.includes("14.2k"));
  assert.ok(insp.textContent.includes("Compacting with a different model can't reuse cache"));

  v.byAct("t-turns", "c-rich")[0].dispatchEvent("click");
  await new Promise((r) => setImmediate(r));
  const pane = v.byCls("cr-pane")[0];
  assert.equal(pane.findAll((e) => e.tag === "table").length, 0);
  assert.ok(pane.textContent.includes("T68%") && pane.textContent.includes("1.4s · 64/41"));

  v.byAct("t-hotspots", "c-rich")[0].dispatchEvent("click");
  await new Promise((r) => setImmediate(r));
  assert.equal(pane.findAll((e) => e.className === "bar").length, 2);
  assert.ok(pane.textContent.includes("#8") && pane.textContent.includes("+42.0k"));

  const errRow = mkSess("c-err", "Broken Run", { level: "critical", live_status: "error", live_error: '<script>alert("xss")</script> Upstream 429', latest_context_tokens: 100000, turns: 4 });
  v.update({ lang: "zh-CN", snapshot: { mode: "snapshot", summary: { shown_main_count: 1 }, sessions: [errRow], orphan_subagents: [] } });
  assert.ok(v.byCls("cr-row")[0].textContent.includes("出错"));
  assert.ok(insp.textContent.includes("有一步执行失败。") && insp.textContent.includes('<script>alert("xss")</script> Upstream 429'));

  v.update({ lang: "en", snapshot: { mode: "snapshot", sessions: [mkSess("c-warn-86", "Flagship 438k", { level: "warn", suggest_compact: true, latest_context_tokens: 438000, min_compact_tokens: 310000, recommend_compact_tokens: 370000, urgent_compact_tokens: 440000 })] } });
  assert.equal(insp.getAttribute("data-tone"), "wn");
  v.update({ snapshot: { mode: "snapshot", sessions: [mkSess("c-crit-440", "Flagship 440k", { level: "critical", suggest_compact: true, latest_context_tokens: 440000, min_compact_tokens: 310000, recommend_compact_tokens: 370000, urgent_compact_tokens: 440000 })] } });
  assert.equal(insp.getAttribute("data-tone"), "er");
  v.handle.destroy();
});

test("Clean-Slate master-detail rail: keeps Pinned vs Recent stacked, nests active subagents (<=3) in .cr-subs, selects subagents into single inspector, and handles empty/tabs", () => {
  const cssSrc = fs.readFileSync(THEME_CSS, "utf8");
  assert.ok(cssSrc.includes(".cr-main") && cssSrc.includes(".cr-rail") && cssSrc.includes(".cr-insp") && !cssSrc.includes("-12px"));
  const v = mountViewForTest({ lang: "zh-CN" });
  const subHero = mkSess("sub-hero", "release-pool-v0264", { is_active: true, is_subagent: true, latest_context_tokens: 166600 });
  const subHeroOld = mkSess("sub-hero-old", "old-worker", { is_active: false, is_subagent: true, latest_context_tokens: 40000 });
  const subOther = mkSess("sub-other", "glm-rollout-wave1", { is_active: true, is_subagent: true, latest_context_tokens: 293600 });
  v.update({
    snapshot: {
      mode: "snapshot",
      summary: { shown_main_count: 4, running_main_count: 2, shown_subagent_count: 2, history_subagents_hidden_count: 8, archived_hidden_count: 12 },
      sessions: [
        mkSess("p1", "T7 Disk", { pinned: true }), mkSess("p2", "Shared Memory", { pinned: true }),
        mkSess("hero", "Swarm & Sub", { is_active: true, running_subagent_count: 1, subagents: [subHero, subHeroOld] }),
        mkSess("m2", "AI Review", { is_active: true, running_subagent_count: 1, subagents: [subOther] }),
      ],
    },
  });
  const mainEl = v.byCls("cr-main")[0];
  assert.equal(mainEl.getAttribute("data-insp"), "1");
  assert.equal(v.byCls("cr-ih-tt")[0].textContent, "Swarm & Sub");
  assert.ok(v.byCls("cr-rail")[0].textContent.includes("置顶2") && v.byCls("cr-rail")[0].textContent.includes("最近2"));
  const heroItem = v.byCls("cr-item").find((e) => e.children[0]?.dataset.i === "hero")!;
  assert.deepEqual(heroItem.findAll((e) => e.className === "cr-sub").map((e) => e.dataset.i), ["sub-hero"]);

  v.update({ lang: "en" });
  assert.ok(v.byCls("cr-kpi")[0].textContent.includes("Cache hit"));
  v.update({ lang: "zh-CN" });
  const filterBtns = v.byAct("tab");
  assert.equal(filterBtns[0].textContent, "会话 4");
  assert.equal(filterBtns[1].textContent, "子代理 10");
  assert.equal(filterBtns[2].textContent, "已归档 12");

  v.byAct("row", "sub-hero")[0].dispatchEvent("click");
  assert.equal(v.byCls("cr-ih-tt")[0].textContent, "release-pool-v0264");
  assert.ok(v.byCls("cr-kpi")[0].textContent.includes("120/60 tok/s"));

  v.handle.closeTransient();
  v.byAct("tab", "subs")[0].dispatchEvent("click");
  assert.equal(mainEl.getAttribute("data-insp"), "0");
  v.byAct("tab", "archived")[0].dispatchEvent("click");
  assert.equal(mainEl.getAttribute("data-insp"), "0");
  v.handle.destroy();
});

test("Astra P1/P2 & responsive CSS QA: default canCallTools=false, set_prefs isError revert, Closed zh-CN localization, handshake retry, and Clean-Slate responsive rules", async () => {
  const viewSrc = fs.readFileSync(VIEW_TS, "utf8");
  const cssSrc = fs.readFileSync(THEME_CSS, "utf8");
  assert.match(viewSrc, /canCallTools\s*=\s*false\b/);
  assert.match(viewSrc, /canCallTools\s*=\s*!!caps\?\.serverTools\b/);
  assert.ok(cssSrc.includes("@media(max-width:959.98px)") && cssSrc.includes("clamp(360px,30%,400px)") && cssSrc.includes("@container insp (max-width:559.98px)") && cssSrc.includes("text-transform:none"));

  const v = mountViewForTest({
    lang: "zh-CN", embedded: true,
    callTool: async () => ({ isError: true, content: [{ text: "storage failed" }], structuredContent: { reason: "storage_error" } }),
  });
  v.update({ childError: "Closed", snapshot: { mode: "snapshot", settings: { allow_auto_handoff: true }, sessions: [mkSess("h", "Hero", { is_active: true })] } });
  const bnr = v.byCls("cr-call")[0];
  assert.ok(bnr.textContent.includes("与 Antigravity 的连接已断开。") && bnr.textContent.includes("详情") && bnr.textContent.includes("Closed"));
  v.update({ lang: "en" });
  assert.ok(bnr.textContent.includes("Lost connection to Antigravity.") && bnr.textContent.includes("Details"));

  const ahoSw = v.byAct("aho")[0];
  ahoSw.dispatchEvent("click");
  await new Promise((r) => setImmediate(r));
  assert.equal(ahoSw.getAttribute("aria-checked"), "true", "toggleAutoHandoff must revert on set_prefs isError:true");

  const { App, LATEST_PROTOCOL_VERSION } = await import(BRIDGE_TS);
  const listeners = new Map<string, (ev: unknown) => void>();
  let attempt = 0;
  const g = globalThis as Record<string, unknown>;
  const [origWin, origDoc] = [g.window, g.document];
  const parentTarget = {
    postMessage(msg: { method?: string; id?: unknown }) {
      if (msg.method === "ui/initialize") {
        attempt += 1;
        queueMicrotask(() => listeners.get("message")?.({
          source: parentTarget,
          data: attempt === 1
            ? { jsonrpc: "2.0", id: msg.id, error: { code: -32000, message: "not ready" } }
            : { jsonrpc: "2.0", id: msg.id, result: { protocolVersion: LATEST_PROTOCOL_VERSION, hostCapabilities: { serverTools: {} }, hostContext: { theme: "dark" } } },
        }));
      }
    },
  };
  g.window = { parent: parentTarget, innerWidth: 440, addEventListener: (t: string, fn: (e: unknown) => void) => listeners.set(t, fn), removeEventListener: (t: string) => listeners.delete(t) };
  g.document = { documentElement: { style: {}, getAttribute: () => null, setAttribute: () => {} }, body: { style: {} } };
  try {
    const bridge = new App({ name: "context-radar-mcp", version: "1.0.0" }, {});
    await assert.rejects(() => bridge.connect(), /not ready/);
    assert.equal(bridge.isConnected(), false);
    await bridge.connect();
    assert.equal(bridge.isConnected(), true);
    bridge.close();
  } finally { g.window = origWin; g.document = origDoc; }
  v.handle.destroy();
});

test("side questions render 顺便问 · / Aside · prefix under subagents tab while normal subagents render clean name", () => {
  const v = mountViewForTest({ lang: "zh-CN" });
  v.update({
    snapshot: {
      mode: "snapshot", summary: { shown_main_count: 1, shown_subagent_count: 2 },
      sessions: [mkSess("main-1", "Primary", { subagents: [mkSess("sub-1", "worker-alpha", { is_subagent: true }), mkSess("btw-1", "Check Progress", { is_subagent: true, is_side_question: true })] })],
    },
  });
  v.byAct("tab", "subs")[0].dispatchEvent("click");
  const titles = v.byCls("cr-row-tt").filter((e) => !e.parent?.parent?.parent?.hidden).map((e) => e.textContent);
  assert.deepEqual(titles, ["worker-alpha", "顺便问 · Check Progress"]);
  v.update({ lang: "en" });
  const enTitles = v.byCls("cr-row-tt").filter((e) => !e.parent?.parent?.parent?.hidden).map((e) => e.textContent);
  assert.deepEqual(enTitles, ["worker-alpha", "Aside · Check Progress"]);
  v.handle.destroy();
});

test("fmtDur humanizes seconds/minutes/hours/days without overflow, tab totals stay invariant with cap footer, and settings drawer renders cleanly", () => {
  assert.equal(fmtDur(45, "en"), "45s");
  assert.equal(fmtDur(420, "en"), "7m");
  assert.equal(fmtDur(7500, "en"), "2h 5m");
  assert.equal(fmtDur(273600, "en"), "3d 4h");
  assert.equal(fmtDur(3_000_000_000, "en"), "34722d 5h");
  assert.equal(fmtDur(55390, "zh-CN"), "15 小时 23 分");

  const v = mountViewForTest({ lang: "zh-CN" });
  v.update({
    snapshot: {
      mode: "snapshot", settings_path: "~/.gemini/antigravity/plugin_data/context-radar-mcp/settings.json", settings_error: "invalid_json",
      ui_settings: { lang: "zh-CN", currency_code: "CNY", fx_rate: 7.2, poll_interval_sec: 5, bg_poll_interval_sec: 15, allow_auto_handoff: true, compact_threshold: 360000 },
      summary: { shown_main_count: 1, running_main_count: 1, shown_subagent_count: 75, history_subagents_hidden_count: 172, archived_hidden_count: 18, total_main_count: 14, total_subagent_count: 247, total_archived_count: 18 },
      sessions: [mkSess("main-1", "Primary", { is_active: true, subagents: [mkSess("sub-1", "worker", { is_subagent: true })] })],
    },
  });
  v.byAct("tab", "subs")[0].dispatchEvent("click");
  v.handle.toggleSettings();
  const filterBtns = v.byAct("tab");
  assert.equal(filterBtns[0].textContent, "会话 14");
  assert.equal(filterBtns[1].textContent, "子代理 247");
  assert.equal(filterBtns[2].textContent, "已归档 18");
  const cap = v.byCls("cf")[0];
  assert.equal(cap.textContent, "显示最近 75 个，共 247 个");
  assert.ok(v.scope().textContent.includes("配置文件有误，暂时沿用上次的有效设置。"));
  assert.ok(v.scope().textContent.includes("~/.gemini/antigravity/plugin_data/context-radar-mcp/settings.json"));
  v.update({ lang: "en" });
  assert.equal(cap.textContent, "Showing latest 75 of 247");
  assert.ok(v.scope().textContent.includes("settings.json has an error. Using your last good settings."));
  v.handle.destroy();
});

test("weak-net SWR boot: localStorage hydration/redaction, fresh-boot coalescing, RTT adaptive backoff, document.hidden pause, and pollSeq out-of-order drop", async () => {
  const viewSrc = fs.readFileSync(VIEW_TS, "utf8");
  const runBootSlice = async (opts: { boot: Record<string, unknown> | null; storedRaw: string | null; nowMs: number }) => {
    const store = new Map<string, string>();
    if (opts.storedRaw !== null) store.set("cr_snap_v1", opts.storedRaw);
    const slice = viewSrc.slice(viewSrc.indexOf("let viewMode: string ="), viewSrc.indexOf("let refreshing ="));
    const applyM = viewSrc.match(/function applySnapshot\([\s\S]*?\n\}/)!;
    const skipM = viewSrc.match(/const shouldSkipBootRefresh = [^\n]+;\n/)!;
    const bootFnM = viewSrc.match(/const bootPanel = async [\s\S]*?\n\};/)!;
    let refreshCalls = 0;
    const box = {
      boot: opts.boot, HC: "handoff_card", DB: "dashboard", K_SN0: "snapshot", K_DIG: "digest", K_PG: "pending_grant", K_ST: "settings", K_AAH: "allow_auto_handoff",
      K_US: "ui_settings", K_TH: "theme", K_LHT: "last_host_theme", K_SNAP_LS: "cr_snap_v1", hostThemeLocked: 0, bridge: {},
      parseTheme: (v: unknown) => (v === "light" || v === "dark" ? v : "system"), parseHostTheme: (v: unknown) => (v === "light" ? "light" : "dark"),
      DE: { lang: "en" }, langLocked: true, lang: "en", now: () => opts.nowMs, parseLoc: () => "",
      setupRevealObservers: () => {}, render: () => {}, ensureConnected: async () => true,
      refreshSnapshot: () => { refreshCalls += 1; }, viewHandle: { preloadHero: () => {} },
      localStorage: { getItem: (k: string) => store.get(k) ?? null, setItem: (k: string, v: string) => store.set(k, v) },
      getState: null as unknown as () => Record<string, unknown>,
      applySnapshot: null as unknown as (s: Record<string, unknown>, persist?: boolean) => void,
      saveCachedSnap: null as unknown as (s: Record<string, unknown> | null, ts?: number) => void,
      shouldSkipBootRefresh: null as unknown as () => boolean,
      bootPanel: null as unknown as () => Promise<void>,
      getRefreshCalls: () => refreshCalls, store,
    };
    vm.runInNewContext(stripTs(`${slice}\n${applyM[0]}\n${skipM[0]}\n${bootFnM[0]}`) + `\nthis.applySnapshot=applySnapshot;this.saveCachedSnap=saveCachedSnap;this.shouldSkipBootRefresh=shouldSkipBootRefresh;this.bootPanel=bootPanel;this.getState=()=>({viewMode,snapshot,lastDigest,loadingInitial,bootOverridden});`, box);
    await box.bootPanel();
    return box;
  };
  const cachedPayload = JSON.stringify({ v: 1, savedAt: 5000, data: { mode: "snapshot", digest: "d-cached", sessions: [{ id: "c-cached", title: "Cached" }] } });
  const cold = await runBootSlice({ boot: null, storedRaw: cachedPayload, nowMs: 6000 });
  assert.equal(cold.getState().loadingInitial, false);
  assert.equal(cold.getState().lastDigest, "d-cached");
  assert.equal(cold.getRefreshCalls(), 1);
  const corrupt = await runBootSlice({ boot: null, storedRaw: JSON.stringify({ v: 1, savedAt: 5000, data: { mode: "snapshot", digest: "bad", sessions: {} } }), nowMs: 6000 });
  assert.equal(corrupt.getState().snapshot, null);
  const fresh = await runBootSlice({ boot: { mode: "snapshot", digest: "d-ssr", bootTs: 9000, sessions: [{ id: "c-ssr", title: "SSR" }] }, storedRaw: cachedPayload, nowMs: 9200 });
  assert.equal(fresh.getRefreshCalls(), 0);
  fresh.applySnapshot({ mode: "snapshot", digest: "d-with-grant", sessions: [{ id: "c-ssr", title: "SSR" }], pending_grant: { grant_id: "g", handoff_prompt: "x" } });
  const savedAfter = JSON.parse(fresh.store.get("cr_snap_v1")!);
  assert.equal("pending_grant" in savedAfter.data || "digest" in savedAfter.data, false);
  const handoffBoot = await runBootSlice({ boot: { view: "handoff", lang: "en" }, storedRaw: cachedPayload, nowMs: 6000 });
  assert.equal(handoffBoot.getState().viewMode, "handoff_card");
  assert.equal(handoffBoot.getState().snapshot, null);

  const applyM = viewSrc.match(/function applySnapshot\([\s\S]*?\n\}/)!;
  const nextPollM = viewSrc.match(/const nextPollMs = [\s\S]*?\n\};/)!;
  const cancelPollM = viewSrc.match(/const cancelPoll = [^\n]+;\n/)!;
  const schedPollM = viewSrc.match(/const scheduleNextPoll = [\s\S]*?\n\};/)!;
  const refreshM = viewSrc.match(/async function refreshSnapshot\([\s\S]*?\n\}/)!;
  const forceNowM = viewSrc.match(/const forceNow = [\s\S]*?\n/)!;
  const syncNowM = viewSrc.match(/const syncNow = [\s\S]*?\n\};/)!;
  let cancelledCount = 0, clockNow = 1000;
  const scheduledTimers: Array<{ fn: () => void; ms: number }> = [];
  const sentCalls: Array<{ name: string; args: Record<string, unknown> }> = [];
  const pendingResolvers: Array<(v: Record<string, unknown>) => void> = [];
  const netBox = {
    DB: "dashboard", HC: "handoff_card", D: { hidden: false }, DE: { lang: "en" }, M: Math, performance: { now: () => 100 }, now: () => clockNow,
    st: (fn: () => void, ms: number) => { const h = { fn, ms }; scheduledTimers.push(h); return h; }, ct: () => { cancelledCount += 1; },
    num: (v: unknown) => Number(v) || 0, L: (i: number) => `L${i}`, parseLoc: () => "",
    K_AAH: "allow_auto_handoff", K_ST: "settings", K_US: "ui_settings", K_PI: "poll_interval_sec", K_TH: "theme", K_LHT: "last_host_theme",
    K_DIG: "digest", K_SN0: "snapshot", K_SM: "server_ms", K_ERR: "isError", K_GA: "generated_at",
    themeLocked: true, themePref: "system", lastHostTheme: "dark", hostThemeLocked: 0, bridge: {},
    parseTheme: (v: unknown) => (v === "light" || v === "dark" ? v : "system"), parseHostTheme: (v: unknown) => (v === "light" ? "light" : "dark"),
    viewMode: "dashboard", autoRefresh: true, canCallTools: true, inFlightPoll: false, queuedForce: false, pollSeq: 0, inFlightSeq: 0,
    pollTimer: null as unknown, pollMs: 1000, refreshing: false, showSpinner: false, spinTimer: null, lastDigest: "", snapshot: null as Record<string, unknown> | null,
    handoffCard: null, loadingInitial: true, errorText: "", serverMs: 0, ewmaRttMs: null as number | null, pollErrors: 0, lastSyncTs: 0, lastForceTs: 1000, unchangedHits: 0,
    langLocked: true, lang: "en", allowAutoHandoff: true, viewHandle: { getSnapshotArgs: () => ({ limit: 25, show_history: false, include_archived: false }), kickRelay: () => {}, preloadHero: () => {} },
    maybeAutoInline: () => {}, saveCachedSnap: () => {}, flashMicro: () => {}, render: () => {},
    callTool: (name: string, args: Record<string, unknown>) => { sentCalls.push({ name, args }); return new Promise<Record<string, unknown>>((r) => { pendingResolvers.push(r); }); },
    nextPollMs: null as unknown as () => number, scheduleNextPoll: null as unknown as () => number, syncNow: null as unknown as () => number | void, refreshSnapshot: null as unknown as (f?: boolean) => Promise<void>,
  };
  vm.runInNewContext(stripTs(`${applyM[0]}\n${nextPollM[0]}\n${cancelPollM[0]}\n${schedPollM[0]}\n${refreshM[0]}\n${forceNowM[0]}\n${syncNowM[0]}`) + `\nthis.nextPollMs=nextPollMs;this.scheduleNextPoll=scheduleNextPoll;this.syncNow=syncNow;this.refreshSnapshot=refreshSnapshot;`, netBox);
  assert.equal(netBox.nextPollMs(), 1000);
  netBox.ewmaRttMs = 450;
  assert.equal(netBox.nextPollMs(), 1350);
  netBox.ewmaRttMs = 7000;
  assert.equal(netBox.nextPollMs(), 15000);
  netBox.ewmaRttMs = 400;
  assert.equal(netBox.scheduleNextPoll(), 1200);
  netBox.D.hidden = true;
  assert.equal(netBox.scheduleNextPoll(), 0);
  assert.equal(cancelledCount, 1);
  netBox.D.hidden = false; clockNow = 2000; netBox.pollErrors = 3;
  netBox.syncNow();
  assert.equal(netBox.pollErrors, 0);
  assert.equal(sentCalls[0].args.fresh, true);
  pendingResolvers.shift()!({ isError: false, structuredContent: { mode: "snapshot", digest: "d-reveal", server_ms: 1, sessions: [] } });
  await new Promise((r) => setImmediate(r));
  assert.equal(netBox.lastDigest, "d-reveal");
});

test("Clean-Slate triage verdicts, healthy quiet state, warn/compact callouts, grid dismiss/reopen, and A11/A12 regressions", () => {
  const cssSrc = fs.readFileSync(THEME_CSS, "utf8");
  const viewSrc = fs.readFileSync(VIEW_TS, "utf8");
  const ctxSrc = fs.readFileSync(CTX_VIEW_TS, "utf8");
  assert.ok(cssSrc.includes("@media(max-width:959.98px)") && cssSrc.includes(".cr-seg") && cssSrc.includes(".cr-kpi"));
  assert.ok(viewSrc.includes("hostThemeLocked") && ctxSrc.includes("if (r?.[K_ERR] || !sc?.[K_US])"));

  const v = mountViewForTest({ lang: "zh-CN" });
  const wm = { model_short: "Flagship", min_compact_tokens: 260_000, recommend_compact_tokens: 320_000, urgent_compact_tokens: 400_000 };
  v.update({
    snapshot: {
      mode: "snapshot", summary: { shown_main_count: 4, running_main_count: 1 },
      sessions: [
        mkSess("s-ok", "Healthy", { ...wm, is_active: true, latest_context_tokens: 150_000 }),
        mkSess("s-watch", "Watch", { ...wm, latest_context_tokens: 270_000, cache_hit_rate: 88 }),
        mkSess("s-cmp", "Compact", { ...wm, latest_context_tokens: 335_000, cache_hit_rate: 62 }),
        mkSess("s-crit", "Critical", { ...wm, level: "critical", latest_context_tokens: 410_000 }),
      ],
    },
  });
  const insp = v.byCls("cr-insp")[0];
  const inspPill = () => insp.findAll((e) => e.className.includes("cr-pill"))[0];
  assert.equal(inspPill().textContent, "健康");
  assert.ok(insp.textContent.includes("无需操作"));
  assert.ok(v.byCls("cr-att")[0].textContent.includes("3 个会话需关注"));

  v.byAct("row", "s-cmp")[0].dispatchEvent("click");
  assert.equal(inspPill().textContent, "建议压缩");
  v.byAct("row", "s-watch")[0].dispatchEvent("click");
  assert.equal(inspPill().textContent, "关注");

  v.handle.toggleSettings();
  const radios = v.root.findAll((e) => e.getAttribute("role") === "radio");
  assert.equal(radios.length, 3);
  radios[1].dispatchEvent("keydown", { key: "ArrowRight" });
  assert.equal(radios[2].getAttribute("aria-checked"), "true");

  assert.equal(v.handle.closeTransient(), true, "first Escape closes Settings first");
  assert.equal(v.byCls("cr-main")[0].getAttribute("data-insp"), "1");
  assert.equal(v.handle.closeTransient(), true, "second Escape dismisses inspector");
  assert.equal(v.byCls("cr-main")[0].getAttribute("data-insp"), "0");
  v.handle.destroy();
});

test("grid view (data-insp=0) stretches cards to equal row height, collapses subagent trees into 1-line footer, and keeps numeric meta non-truncating", () => {
  const cssSrc = fs.readFileSync(THEME_CSS, "utf8");
  assert.equal(/\.cr-main\[data-insp="0"\]\s*\.cr-list\{[^}]*align-items\s*:\s*start/.test(cssSrc), false);
  assert.ok(cssSrc.includes('.cr-main[data-insp="0"] .cr-item{height:100%;display:flex;flex-direction:column'));
  assert.ok(cssSrc.includes(".cr-meta-k{white-space:nowrap;flex-shrink:0}"));

  const v = mountViewForTest({ lang: "zh-CN" });
  const sub1 = mkSess("sub-1", "worker-1", { is_active: true, is_subagent: true, agent_name: "worker-1", latest_context_tokens: 40_000 });
  const sub2 = mkSess("sub-2", "worker-2", { is_active: true, is_subagent: true, agent_name: "worker-2", live_status: "waiting", latest_context_tokens: 120_000 });
  v.update({
    snapshot: {
      mode: "snapshot", summary: { shown_main_count: 2, running_main_count: 1 },
      sessions: [mkSess("s-with-subs", "With Subs", { is_active: true, cache_hit_rate: 86, turns: 5, subagents: [sub1, sub2] }), mkSess("s-no-subs", "No Subs", { cache_hit_rate: 92, turns: 4 })],
    },
  });
  assert.equal(v.byCls("cr-sub-foot").filter((e) => !e.hidden).length, 0);
  v.byAct("cls")[0].dispatchEvent("click");
  assert.equal(v.byCls("cr-main")[0].getAttribute("data-insp"), "0");
  const foots = v.byCls("cr-sub-foot").filter((e) => !e.hidden);
  assert.equal(foots.length, 1);
  assert.ok(foots[0].textContent.includes("2 个子代理") && foots[0].textContent.includes("1 等待"));
  v.update({ lang: "en" });
  assert.ok(foots[0].textContent.includes("2 subagents") && foots[0].textContent.includes("1 waiting"));
  v.handle.destroy();
});

test("concurrency state machine (#59): stale poll clears spinner/refreshing, tab writes order against overview preloads, and failed newer loads preserve valid datasets", async () => {
  type PendingCall = { tool: string; args: Record<string, unknown>; resolve: (v: Record<string, unknown>) => void; reject: (e: unknown) => void };
  const pending: PendingCall[] = [];
  const v = mountViewForTest({
    callTool: (tool, args) => new Promise((resolve, reject) => { pending.push({ tool, args, resolve, reject }); }),
  });
  v.update({ snapshot: { mode: "snapshot", summary: { shown_main_count: 1 }, sessions: [mkSess("c1", "C1", { is_active: true, turns: 10 })] } });
  const take = (tool: string) => { const idx = pending.findIndex((c) => c.tool === tool); assert.ok(idx >= 0); return pending.splice(idx, 1)[0]; };
  const preTurns = take("turns");
  assert.equal(pending.some((c) => c.tool === "hotspots"), false, "hotspots must wait until turns settles");
  v.byAct("t-turns", "c1")[0].dispatchEvent("click");
  const tabTurns = take("turns");
  tabTurns.resolve({ isError: false, structuredContent: { total_turns: 20, turns: [{ turn: 20, context_tokens: 50000 }] } });
  await new Promise((r) => setImmediate(r));
  preTurns.resolve({ isError: false, structuredContent: { total_turns: 10, turns: [{ turn: 10, context_tokens: 50000 }] } });
  await new Promise((r) => setImmediate(r));
  const preHot = take("hotspots");
  preHot.resolve({ isError: false, structuredContent: { found: true, hotspots: [{ turn: 5, step_idx: 2, delta_tokens: 9000, cause: "diff" }] } });
  await new Promise((r) => setImmediate(r));
  assert.ok(v.byCls("cr-pane")[0].textContent.includes("1/20 turns"), "stale overview preload must not overwrite newer Turns tab");

  v.byAct("t-hotspots", "c1")[0].dispatchEvent("click");
  const failHot = take("hotspots");
  failHot.resolve({ isError: true, content: [{ text: "Hotspots busy" }], structuredContent: { found: false, error: "Hotspots busy" } });
  await new Promise((r) => setImmediate(r));
  assert.ok(v.flashes.includes("Hotspots busy"));
  v.handle.destroy();
});

test("flush inline handoff card (data-view=handoff) omits .sh outer mat and keeps /compact enabled with informational active subagent badge", () => {
  const cssSrc = fs.readFileSync(THEME_CSS, "utf8");
  assert.ok(cssSrc.includes('html[data-view="handoff"],html[data-view="handoff"] body{background:transparent!important;min-height:0!important}'));
  assert.ok(cssSrc.includes('html[data-view="handoff"] .boot-frame{display:none!important}'));
  assert.ok(cssSrc.includes(".cr-ho{margin:0;padding:0;width:100%}"));

  const viewSrc = fs.readFileSync(VIEW_TS, "utf8");
  const ensureM = viewSrc.match(/function ensureHandoffMount\([\s\S]*?\n\}/)!;
  const patchM = viewSrc.match(/function patchHandoffView\([\s\S]*?\n\}/)!;
  assert.ok(ensureM && patchM);
  const doc = new MockDoc(), root = doc.createElement("div");
  const kit = {
    D: doc, DE: doc.documentElement, HC: "handoff_card", HB: "handoff_blocked",
    K_GID: "grant_id", K_HCID: "handoff_conversation_id", K_CS: "compact_status", K_RSC: "running_subagent_count",
    K_CID: "conversation_id", K_CC: "compact_command", K_AAH: "allow_auto_handoff",
    S: String, num: (v: unknown) => Number(v) || 0, L: (i: number, l: LangCode) => I18N[i][+(l === "zh-CN")],
    setViewAttr: (v: string) => { doc.documentElement.dataset.view = v; doc.documentElement.setAttribute("data-view", v); },
    setCh: (e: MockEl, a: Array<MockEl | null | false>) => { e.replaceChildren(...a.filter((x): x is MockEl => Boolean(x))); },
    dv: (c: string, ...x: Array<MockEl | string | null>) => { const el = doc.createElement("div"); el.className = c; for (const ch of x) if (ch) el.appendChild(typeof ch === "string" ? doc.createTextNode(ch) : ch); return el; },
    sp: (c: string, t = "") => { const el = doc.createElement("span"); el.className = c; if (t) el.textContent = t; return el; },
    mkEmb: () => [doc.createElement("span")], mkId: () => null, relayNotes: () => [],
    relayBtns: (_g: unknown, _l: LangCode, _in: boolean, canC: boolean, canN: boolean) => [
      canC ? Object.assign(doc.createElement("button"), { dataset: { a: "c0" } }) : null,
      canN ? Object.assign(doc.createElement("button"), { dataset: { a: "r0" } }) : null,
    ].filter(Boolean),
    isHandoffLocked: () => false, viewHandle: null, uHl: null as MockEl | null, lastHandoffSig: "", mountedMode: "",
    lang: "zh-CN" as LangCode, canCallTools: true, copiedId: null, microMsg: "", handoffStatus: "manual",
    handoffCard: { mode: "handoff_card", kind: "compact", blocked: false, grant_id: "g1", conversation_id: "c1", compact_command: "/compact", running_subagent_count: 2 },
  };
  vm.runInNewContext(stripTs(`${ensureM[0]}\n${patchM[0]}`).replaceAll("L(", "L(") + `\nensureHandoffMount(root);patchHandoffView();`, { ...kit, root });
  assert.equal(doc.documentElement.dataset.view, "handoff");
  assert.equal(root.children[0].className, "cr-ho");
  assert.ok(root.textContent.includes("2 个子代理运行中"));
  assert.equal(root.findAll((e) => e.dataset.a === "c0")[0].disabled, false);
});

test("mountContextView embedded mode: omits standalone header, exposes auto-handoff + prefs, routes ui/message handoff, preserves drafts, and bounds hero retries", async () => {
  const sentMsgs: Array<{ text: string; meta?: Record<string, unknown> }> = [];
  const toolCalls: Array<{ tool: string; args: Record<string, unknown> }> = [];
  let turnCalls = 0;
  const v = mountViewForTest({
    embedded: true, lang: "en",
    callTool: async (tool, args) => {
      toolCalls.push({ tool, args });
      if (tool === "turns") { turnCalls += 1; return { isError: true, content: [{ text: "err" }] }; }
      if (tool === "hotspots") return { isError: true, content: [{ text: "err" }] };
      if (tool === "claim_grant") return { structuredContent: { claimed: true } };
      if (tool === "set_prefs") return { structuredContent: { ui_settings: { fx_rate: args.fx_rate, allow_auto_handoff: true } } };
      return { structuredContent: {} };
    },
    sendMessage: async (text, meta) => { sentMsgs.push({ text, meta }); return { isError: false, _meta: { "com.google.antigravity/message": { conversationId: "new-cid-1" } } }; },
  });

  assert.equal(v.byCls("hd").length, 0, "embedded mode must omit standalone header");
  assert.equal(v.byCls("cr-emb-bar").length, 1, "embedded mode must render .cr-emb-bar");
  assert.equal(v.scope().getAttribute("data-can-msg"), "1");
  assert.equal(v.scope().getAttribute("data-ct"), "1");

  const snap: ContextSnapshotData = {
    daemon_workspace: "/ws/a",
    summary: { running_main_count: 1, shown_main_count: 1 },
    ui_settings: { fx_rate: 7.2, poll_interval_sec: 0, bg_poll_interval_sec: 0, compact_threshold: 360000, allow_auto_handoff: true },
    sessions: [mkSess("s1", "S1", { is_active: true, workspace: "/ws/a" })],
    pending_grant: { grant_id: "g-relay", kind: "handoff", conversation_id: "s1", workspace: "/ws/a", handoff_prompt: "Continue work", compact_command: "/compact", auto_fire: false },
  };
  v.update({ snapshot: snap });
  await new Promise((r) => setImmediate(r));
  assert.equal(turnCalls, 1);

  // Unchanged polls retry hero preload up to 3 times max
  for (let i = 0; i < 5; i += 1) {
    v.update({ snapshot: { unchanged: true } });
    await new Promise((r) => setImmediate(r));
  }
  assert.equal(turnCalls, 3, "hero preload retries must cap at 3 on unchanged polls");

  // Open embedded settings: omits Theme/Lang/Currency and preserves input draft across background rerender
  v.byAct("cfg")[0].dispatchEvent("click");
  const setBox = v.scope().children[2];
  assert.equal(setBox.querySelector('[data-s="lang"]'), null, "embedded settings must omit global lang");
  assert.equal(setBox.querySelector('[data-s="currency_code"]'), null, "embedded settings must omit global currency");
  const fxInp = setBox.querySelector('[data-s="fx_rate"]')!;
  fxInp.value = "7.85";
  v.update({ snapshot: { unchanged: true } });
  assert.equal(setBox.querySelector('[data-s="fx_rate"]')!.value, "7.85", "unsaved fx_rate draft must survive background update");
  v.byAct("svs")[0].dispatchEvent("click");
  await new Promise((r) => setImmediate(r));
  assert.equal(toolCalls.find((c) => c.tool === "set_prefs")?.args.fx_rate, 7.85);

  // Click New chat (r1) -> claims grant, sends ui/message with target:"new", records relay
  v.byAct("r1", "g-relay")[0].dispatchEvent("click");
  await new Promise((r) => setImmediate(r));
  assert.deepEqual(sentMsgs[0], { text: "Continue work", meta: { "com.google.antigravity/message": { target: "new" } } });
  assert.deepEqual(toolCalls.find((c) => c.tool === "record_relay")?.args, { grant_id: "g-relay", handoff_conversation_id: "new-cid-1" });
  v.handle.destroy();
});
