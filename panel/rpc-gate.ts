// Global single-flight MCP host RPC gate (maxInFlight = 1) for Context Radar standalone panel.
// Matches agy-deck/panel/shell.ts: priority FIFO lane for user actions, sequential passive preload lane,
// single coalesced pendingPoll slot for snapshot polls, and one 180ms transient-concurrency retry.

import type { ToolCallOptions, ToolCallParams, ToolCallResult } from "./kit/bridge.ts";

export type HostRpcLane = "priority" | "preload" | "poll";

export interface HostRpcCallOptions extends ToolCallOptions {
  lane?: HostRpcLane;
  isStale?: () => boolean;
}

export interface HostRpcOutcome<T = ToolCallResult> {
  superseded?: boolean;
  result?: T;
  error?: unknown;
  elapsedMs: number;
}

export interface HostRpcScheduler {
  setTimeout(fn: () => void, ms: number): unknown;
  clearTimeout(handle: unknown): void;
}

export interface HostRpcGateStats {
  inFlight: number;
  maxInFlight: number;
  priorityQueued: number;
  preloadQueued: number;
  hasPendingPoll: boolean;
  coalescedPolls: number;
}

export interface HostRpcGate {
  enqueue<T = ToolCallResult>(
    name: string,
    args: Record<string, unknown>,
    opts?: HostRpcCallOptions
  ): Promise<HostRpcOutcome<T>>;
  callTool<T = ToolCallResult>(
    name: string,
    args: Record<string, unknown>,
    opts?: HostRpcCallOptions
  ): Promise<T & { superseded?: boolean; elapsedMs?: number }>;
  dispose(): void;
  getStats(): HostRpcGateStats;
}

export interface HostRpcGateOptions {
  callServerTool: <T = ToolCallResult>(params: ToolCallParams, opts?: ToolCallOptions) => Promise<T>;
  now?: () => number;
  scheduler?: HostRpcScheduler;
  backoffMs?: number;
}

export const TRANSIENT_CONCURRENCY_ERR_RE = /too many concurrent|server busy|relay busy/i;

function extractResultText(res: unknown): string {
  const content = (res as { content?: Array<{ text?: unknown }> } | null | undefined)?.content;
  if (!Array.isArray(content)) return "";
  const first = content.find((c) => typeof c?.text === "string" && c.text.length > 0);
  return typeof first?.text === "string" ? first.text : "";
}

function isTransientConcurrencyError(err: unknown): boolean {
  const msg = err instanceof Error ? err.message : String(err ?? "");
  return TRANSIENT_CONCURRENCY_ERR_RE.test(msg);
}

function isTransientConcurrencyResult(res: unknown): boolean {
  if (!res || typeof res !== "object") return false;
  const r = res as ToolCallResult & {
    isError?: boolean;
    structuredContent?: { error?: unknown };
  };
  if (!r.isError) return false;
  const text = extractResultText(r);
  const scErr = typeof r.structuredContent?.error === "string" ? r.structuredContent.error : "";
  return TRANSIENT_CONCURRENCY_ERR_RE.test(`${text} ${scErr}`);
}

export function createHostRpcGate(options: HostRpcGateOptions): HostRpcGate {
  const nowMs = options.now ?? (() => (typeof performance !== "undefined" ? performance.now() : Date.now()));
  const scheduler: HostRpcScheduler = options.scheduler ?? {
    setTimeout: (fn, ms) => globalThis.setTimeout(fn, ms),
    clearTimeout: (handle) => globalThis.clearTimeout(handle as ReturnType<typeof setTimeout>),
  };
  const backoffMs = options.backoffMs ?? 180;

  interface QueuedRpc {
    name: string;
    args: Record<string, unknown>;
    callOpts?: ToolCallOptions;
    lane: HostRpcLane;
    isStale?: () => boolean;
    resolve: (outcome: HostRpcOutcome<any>) => void;
  }

  let disposed = false;
  let inFlight = 0;
  let maxInFlight = 0;
  let coalescedPolls = 0;
  let retryTimer: unknown = null;
  let retryWake: (() => void) | null = null;
  const priorityQueue: QueuedRpc[] = [];
  const preloadQueue: QueuedRpc[] = [];
  let pendingPoll: QueuedRpc | null = null;

  function isItemStale(item: QueuedRpc): boolean {
    if (disposed) return true;
    if (item.lane === "priority") return false;
    return Boolean(item.isStale?.());
  }

  function waitBackoff(ms: number): Promise<void> {
    return new Promise((resolve) => {
      if (disposed) {
        resolve();
        return;
      }
      retryWake = resolve;
      retryTimer = scheduler.setTimeout(() => {
        retryTimer = null;
        retryWake = null;
        resolve();
      }, ms);
    });
  }

  function takePendingPoll(): QueuedRpc | null {
    if (!pendingPoll) return null;
    const candidate = pendingPoll;
    pendingPoll = null;
    if (isItemStale(candidate)) {
      candidate.resolve({ superseded: true, elapsedMs: 0 });
      return null;
    }
    return candidate;
  }

  function dequeueNext(): QueuedRpc | null {
    while (!disposed) {
      if (priorityQueue.length > 0) {
        return priorityQueue.shift()!;
      }
      if (pendingPoll?.args.fresh) {
        const freshPoll = takePendingPoll();
        if (freshPoll) return freshPoll;
        continue;
      }
      if (preloadQueue.length > 0) {
        const preload = preloadQueue.shift()!;
        if (isItemStale(preload)) {
          preload.resolve({ superseded: true, elapsedMs: 0 });
          continue;
        }
        return preload;
      }
      if (pendingPoll) {
        const bgPoll = takePendingPoll();
        if (bgPoll) return bgPoll;
        continue;
      }
      return null;
    }
    return null;
  }

  function pump(): void {
    if (disposed || inFlight > 0) return;
    const item = dequeueNext();
    if (!item) return;

    inFlight += 1;
    if (inFlight > maxInFlight) maxInFlight = inFlight;

    void (async () => {
      const tStart = nowMs();
      try {
        for (let attempt = 0; attempt < 2; attempt += 1) {
          if (isItemStale(item)) {
            item.resolve({ superseded: true, elapsedMs: Math.max(0, nowMs() - tStart) });
            return;
          }
          try {
            const res = await options.callServerTool(
              { name: item.name, arguments: item.args },
              item.callOpts
            );
            if (attempt === 0 && !disposed && isTransientConcurrencyResult(res)) {
              await waitBackoff(backoffMs);
              continue;
            }
            item.resolve({ result: res, elapsedMs: Math.max(0, nowMs() - tStart) });
            return;
          } catch (err) {
            if (attempt === 0 && !disposed && isTransientConcurrencyError(err)) {
              await waitBackoff(backoffMs);
              continue;
            }
            item.resolve({ error: err, elapsedMs: Math.max(0, nowMs() - tStart) });
            return;
          }
        }
      } finally {
        inFlight -= 1;
        if (!disposed) pump();
      }
    })();
  }

  function enqueue<T = ToolCallResult>(
    name: string,
    args: Record<string, unknown>,
    opts?: HostRpcCallOptions
  ): Promise<HostRpcOutcome<T>> {
    if (disposed) {
      return Promise.resolve({ superseded: true, elapsedMs: 0 });
    }
    const lane: HostRpcLane =
      opts?.lane ?? (name === "context_radar_overview" ? "poll" : "priority");
    const callOpts: ToolCallOptions | undefined =
      opts?.timeout !== undefined || opts?.maxTimeout !== undefined
        ? { timeout: opts.timeout, maxTimeout: opts.maxTimeout }
        : undefined;

    return new Promise<HostRpcOutcome<T>>((resolve) => {
      let nextArgs = args;
      if (lane === "poll" && pendingPoll) {
        const prev = pendingPoll;
        pendingPoll = null;
        if (prev.args.fresh && !nextArgs.fresh) {
          nextArgs = { ...nextArgs, fresh: true };
          delete nextArgs.if_digest;
        }
        coalescedPolls += 1;
        prev.resolve({ superseded: true, elapsedMs: 0 });
      }

      const item: QueuedRpc = {
        name,
        args: nextArgs,
        callOpts,
        lane,
        isStale: opts?.isStale,
        resolve,
      };

      if (lane === "poll") {
        pendingPoll = item;
      } else if (lane === "preload") {
        preloadQueue.push(item);
      } else {
        priorityQueue.push(item);
      }
      pump();
    });
  }

  async function callTool<T = ToolCallResult>(
    name: string,
    args: Record<string, unknown>,
    opts?: HostRpcCallOptions
  ): Promise<T & { superseded?: boolean; elapsedMs?: number }> {
    const outcome = await enqueue<T>(name, args, opts);
    if (outcome.superseded) {
      return {
        isError: true,
        superseded: true,
        elapsedMs: outcome.elapsedMs,
      } as unknown as T & { superseded?: boolean; elapsedMs?: number };
    }
    if (outcome.error !== undefined) {
      throw outcome.error;
    }
    const res = outcome.result;
    if (res && typeof res === "object") {
      return {
        ...(res as Record<string, unknown>),
        elapsedMs: outcome.elapsedMs,
      } as T & { superseded?: boolean; elapsedMs?: number };
    }
    return res as T & { superseded?: boolean; elapsedMs?: number };
  }

  function dispose(): void {
    disposed = true;
    if (retryTimer !== null) {
      scheduler.clearTimeout(retryTimer);
      retryTimer = null;
    }
    if (retryWake) {
      const wake = retryWake;
      retryWake = null;
      wake();
    }
    if (pendingPoll) {
      const dropped = pendingPoll;
      pendingPoll = null;
      dropped.resolve({ superseded: true, elapsedMs: 0 });
    }
    while (preloadQueue.length > 0) {
      preloadQueue.shift()!.resolve({ superseded: true, elapsedMs: 0 });
    }
    while (priorityQueue.length > 0) {
      priorityQueue.shift()!.resolve({ superseded: true, elapsedMs: 0 });
    }
  }

  return {
    enqueue,
    callTool,
    dispose,
    getStats: () => ({
      inFlight,
      maxInFlight,
      priorityQueued: priorityQueue.length,
      preloadQueued: preloadQueue.length,
      hasPendingPoll: pendingPoll !== null,
      coalescedPolls,
    }),
  };
}
