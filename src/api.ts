// Typed wrappers around Tauri commands and events. Views import from here
// only, so a renamed command or payload field breaks the type-check in one place.

import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";
import type {
  AppErrorPayload,
  AppInfo,
  CleanProgress,
  CleanReport,
  CleanRequest,
  CleanScanDone,
  CleanScanOptions,
  CleanScanProgress,
  DirListing,
  DriveInfo,
  ExtensionStat,
  MemoryArea,
  MemoryClearReport,
  MemoryStatus,
  NodeId,
  RuleInfo,
  SearchHit,
  TreeDone,
  TreeProgress,
} from "./types";

export const EVENTS = {
  treeProgress: "tree:progress",
  treeDone: "tree:done",
  cleanScanProgress: "clean-scan:progress",
  cleanScanDone: "clean-scan:done",
  cleanProgress: "clean:progress",
} as const;

interface EventPayloads {
  [EVENTS.treeProgress]: TreeProgress;
  [EVENTS.treeDone]: TreeDone;
  [EVENTS.cleanScanProgress]: CleanScanProgress;
  [EVENTS.cleanScanDone]: CleanScanDone;
  [EVENTS.cleanProgress]: CleanProgress;
}

export function on<K extends keyof EventPayloads>(
  event: K,
  handler: (payload: EventPayloads[K]) => void,
): Promise<UnlistenFn> {
  return listen<EventPayloads[K]>(event, (e) => handler(e.payload));
}

/** Error thrown by every wrapper; `kind` mirrors the Rust `AppError` variant. */
export class ApiError extends Error {
  constructor(
    readonly kind: string,
    message: string,
  ) {
    super(message);
    this.name = "ApiError";
  }
}

function isPayload(e: unknown): e is AppErrorPayload {
  return typeof e === "object" && e !== null && "kind" in e && "message" in e;
}

async function call<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await invoke<T>(cmd, args);
  } catch (e) {
    if (isPayload(e)) throw new ApiError(e.kind, e.message);
    throw new ApiError("other", String(e));
  }
}

export const api = {
  appInfo: () => call<AppInfo>("app_info"),
  listDrives: () => call<DriveInfo[]>("list_drives"),

  startTreeScan: (path: string) => call<number>("start_tree_scan", { path }),
  cancelJob: (jobId: number) => call<boolean>("cancel_job", { jobId }),
  releaseTree: (scanId: number) => call<void>("release_tree", { scanId }),
  treeList: (scanId: number, nodeId: NodeId, limit?: number) =>
    call<DirListing>("tree_list", { scanId, nodeId, limit }),
  treeSearch: (scanId: number, query: string, within?: NodeId, limit?: number) =>
    call<SearchHit[]>("tree_search", { scanId, query, within, limit }),
  treeExtensions: (scanId: number, nodeId: NodeId, limit?: number) =>
    call<ExtensionStat[]>("tree_extensions", { scanId, nodeId, limit }),

  cleanRules: () => call<RuleInfo[]>("clean_rules"),
  startCleanScan: (options: CleanScanOptions) => call<number>("start_clean_scan", { options }),
  runClean: (request: CleanRequest) => call<CleanReport>("run_clean", { request }),

  memoryStatus: () => call<MemoryStatus>("memory_status"),
  clearMemory: (areas: MemoryArea[]) => call<MemoryClearReport>("clear_memory", { areas }),

  relaunchAsAdmin: () => call<void>("relaunch_as_admin"),
};

export function errorMessage(e: unknown): string {
  if (e instanceof Error) return e.message;
  return String(e);
}
