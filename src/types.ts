// Mirrors of the serialized Rust types (serde camelCase). Keep in sync with
// src-tauri/src/{scan,clean,memory,platform,commands}.rs.

export type NodeId = number;

export type NodeKind = "dir" | "file" | "link";

export interface NodeInfo {
  id: NodeId;
  name: string;
  kind: NodeKind;
  size: number;
  files: number;
  dirs: number;
  childCount: number;
  unreadable: boolean;
}

export interface Crumb {
  id: NodeId;
  name: string;
}

export interface DirListing {
  node: NodeInfo;
  path: string;
  ancestors: Crumb[];
  children: NodeInfo[];
  restCount: number;
  restSize: number;
}

export interface SearchHit {
  node: NodeInfo;
  parentId: NodeId;
  path: string;
}

export interface ExtensionStat {
  extension: string;
  size: number;
  files: number;
}

export interface ScanIssue {
  path: string;
  message: string;
}

export interface TreeProgress {
  scanId: number;
  files: number;
  dirs: number;
  bytes: number;
  errors: number;
  currentPath: string;
  elapsedMs: number;
}

export interface TreeSummary {
  scanId: number;
  rootPath: string;
  totalBytes: number;
  files: number;
  dirs: number;
  nodeCount: number;
  errors: number;
  errorSamples: ScanIssue[];
  elapsedMs: number;
  cancelled: boolean;
}

export interface AppErrorPayload {
  kind: string;
  message: string;
}

export interface TreeDone {
  scanId: number;
  summary: TreeSummary | null;
  error: AppErrorPayload | null;
}

export type DriveKind = "fixed" | "removable" | "network" | "optical" | "ram" | "unknown";

export interface DriveInfo {
  path: string;
  label: string;
  kind: DriveKind;
  total: number | null;
  free: number | null;
}

export interface AppInfo {
  version: string;
  os: string;
  elevated: boolean;
  canRelaunchElevated: boolean;
  debugBuild: boolean;
}

export type Risk = "safe" | "moderate" | "expert";

export type Category =
  | "temp"
  | "cache"
  | "browser"
  | "logs"
  | "crashDumps"
  | "updates"
  | "developer"
  | "buildArtifacts"
  | "recycleBin";

export interface RuleInfo {
  id: string;
  name: string;
  description: string;
  category: Category;
  risk: Risk;
  needsAdmin: boolean;
  needsRoots: boolean;
}

export interface Sample {
  path: string;
  size: number;
}

export interface RuleSummary {
  rule: RuleInfo;
  present: boolean;
  bytes: number;
  files: number;
  locations: number;
  skippedRecent: number;
  samples: Sample[];
  issues: ScanIssue[];
  issueCount: number;
  limitedByElevation: boolean;
}

export interface CleanScanProgress {
  scanId: number;
  completed: number;
  total: number;
  summary: RuleSummary;
}

export interface CleanScanDone {
  scanId: number;
  rules: RuleSummary[];
  totalBytes: number;
  elapsedMs: number;
  cancelled: boolean;
}

export interface CleanScanOptions {
  ruleIds: string[] | null;
  artifactRoots: string[];
}

export interface CleanRequest {
  scanId: number;
  ruleIds: string[];
  dryRun: boolean;
  allowExpert: boolean;
}

export type FailureKind = "inUse" | "permissionDenied" | "notFound" | "protected" | "other";

export interface Failure {
  path: string;
  kind: FailureKind;
  message: string;
}

export interface FailureCounts {
  inUse: number;
  permissionDenied: number;
  notFound: number;
  protected: number;
  other: number;
}

export interface RuleOutcome {
  ruleId: string;
  files: number;
  bytes: number;
  failed: number;
}

export interface CleanReport {
  jobId: number;
  dryRun: boolean;
  files: number;
  bytes: number;
  dirsRemoved: number;
  failures: Failure[];
  failureCounts: FailureCounts;
  rules: RuleOutcome[];
  elapsedMs: number;
  cancelled: boolean;
}

export interface CleanProgress {
  jobId: number;
  processed: number;
  total: number;
  files: number;
  bytes: number;
  failed: number;
  dryRun: boolean;
}

export type MemoryArea = "workingSets" | "systemCache" | "modifiedList" | "standbyList";

export interface MemoryStatus {
  total: number;
  available: number;
  cached: number;
  committed: number;
  commitLimit: number;
  processes: number;
}

export interface AreaOutcome {
  area: MemoryArea;
  ok: boolean;
  message: string;
}

export interface MemoryClearReport {
  before: MemoryStatus;
  after: MemoryStatus;
  outcomes: AreaOutcome[];
  elapsedMs: number;
}
