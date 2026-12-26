import type { AppError } from "../../lib/types";

// Calls of `xnz-system`. Results that can be missing are `null`; keys marked `?` are left out instead.

// ---- Network ----

export type AdapterKind = "ethernet" | "wifi" | "cellular" | "bluetooth" | "vpn" | "virtual" | "other";
export type AddressScope = "public" | "private" | "link_local" | "loopback" | "carrier_nat";

/** `net.interfaces`: network adapters of this computer. Sends nothing. */
export type NetInterfacesArgs = Record<string, never>;

export interface NetInterfacesResult {
  adapters: NetAdapter[];
}

export interface NetAdapter {
  id: string;
  name: string;
  description: string;
  kind: AdapterKind;
  mac: string | null;
  ipv4: NetAddress[];
  ipv6: NetAddress[];
  gateways: string[];
  dns: string[];
  dhcp: boolean;
  link_bps: number | null;
  mtu: number;
  /** The one internet traffic goes through. */
  primary: boolean;
}

export interface NetAddress {
  address: string;
  prefix: number;
  /** IPv4 only. */
  mask?: string;
  scope: AddressScope;
}

/** `net.public_ip_services`: services `net.public_ip` can ask, the default first. Sends nothing. */
export type NetPublicIpServicesArgs = Record<string, never>;

export interface NetPublicIpServicesResult {
  /** `v4` and `v6` are the addresses contacted. */
  services: { id: string; operator: string; v4: string; v6?: string }[];
}

/** `net.public_ip`: asks the chosen service for the public address. */
export interface NetPublicIpArgs {
  /** Id from `net.public_ip_services`. */
  service?: string;
}

export interface NetPublicIpResult {
  service: string;
  v4: string | null;
  v6: string | null;
}

/** `net.ping`: measures the response time of a host. Reports `NetPingProgress`. */
export interface NetPingArgs {
  host: string;
  /** 1 to 100, default 4. */
  count?: number;
  /** Default 2000. */
  timeout_ms?: number;
  /** Default 1000. */
  interval_ms?: number;
}

export interface NetPingResult {
  host: string;
  address: string;
  replies: PingReply[];
  summary: PingSummary;
}

export interface PingReply {
  status: "ok" | "timeout" | "unreachable" | "ttl_expired" | "error";
  ms: number | null;
  ttl: number | null;
  from: string | null;
}

export interface PingSummary {
  sent: number;
  received: number;
  loss_percent: number;
  min_ms: number | null;
  avg_ms: number | null;
  max_ms: number | null;
  jitter_ms: number | null;
}

export type NetPingProgress =
  | { type: "resolved"; host: string; address: string }
  | { type: "reply"; seq: number; of: number; reply: PingReply; summary: PingSummary };

/** `net.dns`: DNS records of a name, or the name of an IP address. Reports `NetDnsProgress`. */
export interface NetDnsArgs {
  name: string;
  /** Such as `["A", "MX"]`; empty asks for the usual ones. */
  types?: string[];
  /** `system` (default), `cloudflare`, `google`, `quad9`, or an IP address with an optional port. */
  server?: string;
}

export interface NetDnsResult {
  name: string;
  answers: DnsAnswer[];
}

export interface DnsAnswer {
  type: string;
  /** Such as `NOERROR` or `NXDOMAIN`; `null` when nobody answered. */
  rcode: string | null;
  records: DnsRecord[];
  ms: number | null;
  server: string | null;
  authoritative: boolean;
  tcp: boolean;
  error: AppError | null;
}

export interface DnsRecord {
  name: string;
  type: string;
  /** Seconds. */
  ttl: number;
  value: string;
  priority?: number;
}

export type NetDnsProgress =
  { type: "asking"; server: string; types: string[] } | { type: "answer"; answer: DnsAnswer };

/**
 * `net.diagnose`: checks each step of the connection. Contacts the local router, cp.cloudflare.com, 1.1.1.1 and
 * 8.8.8.8. Reports `NetDiagnoseProgress`.
 */
export type NetDiagnoseArgs = Record<string, never>;

export interface NetDiagnoseResult {
  steps: DiagnoseStep[];
  /** Text: `net.diagnose.r.conclusion_<conclusion>`. */
  conclusion:
    | "ok"
    | "ok_with_warnings"
    | "clock_wrong"
    | "captive_portal"
    | "no_adapter"
    | "no_address"
    | "router_unreachable"
    | "no_internet"
    | "dns_broken"
    | "https_blocked";
  /** Outside hosts this check contacts. */
  hosts: string[];
}

export type DiagnoseStepId = "adapter" | "address" | "gateway" | "dns" | "internet" | "https" | "clock";

/** Title: `net.diagnose.r.step_<id>`. Finding: `net.diagnose.r.<code>`, filled with `args`. */
export interface DiagnoseStep {
  id: DiagnoseStepId;
  status: "ok" | "warn" | "fail" | "skipped";
  code: string;
  ms: number | null;
  args: Record<string, string>;
}

export type NetDiagnoseProgress = { type: "running"; id: DiagnoseStepId } | { type: "step"; step: DiagnoseStep };

/** `net.port`: state of TCP ports of a host. Reports `NetPortProgress`. */
export interface NetPortArgs {
  host: string;
  /** Such as `80, 443, 8000-8010`; up to 1024 ports. */
  ports: string;
  /** Default 1500. */
  timeout_ms?: number;
}

export interface NetPortResult {
  host: string;
  address: string;
  ports: PortResult[];
  ms: number;
}

export interface PortResult {
  port: number;
  /** `filtered`: nothing answered in time. */
  state: "open" | "closed" | "filtered";
  ms: number | null;
  /** What usually runs on this port, not what was found there. */
  service: string | null;
}

export type NetPortProgress =
  | { type: "resolved"; host: string; address: string; total: number }
  | { type: "port"; done: number; total: number; result: PortResult };

/** `net.http`: requests a web address and reports each stage. A failed request is a result with `failure`, not an error. */
export interface NetHttpArgs {
  url: string;
  /** Default `GET`. */
  method?: "GET" | "HEAD";
  /** Default 15000. */
  timeout_ms?: number;
}

export interface NetHttpResult {
  redirects: { url: string; status: number; location: string | null; ms: number }[];
  response: HttpResponse | null;
  tls: HttpTls | null;
  failure: { stage: "dns" | "connect" | "tls" | "http"; code: string; detail: string } | null;
}

export interface HttpResponse {
  url: string;
  status: number;
  reason: string | null;
  version: string;
  headers: { name: string; value: string }[];
  timings: {
    dns_ms: number | null;
    connect_ms: number | null;
    tls_ms: number | null;
    first_byte_ms: number | null;
    download_ms: number | null;
    total_ms: number;
  };
  /** At most 2 MiB is downloaded, and `text` holds the first 64 KiB. */
  body: { bytes: number; truncated: boolean; text: string | null };
  security: { name: string; present: boolean }[];
}

export interface HttpTls {
  version: string | null;
  cipher: string | null;
  /** Dates are Unix seconds. */
  certificate: { subject: string; issuer: string; not_before: number; not_after: number } | null;
  trusted: boolean;
  /** Why the system rejected the certificate. */
  problem: string | null;
}

// ---- This computer ----

/** `system.info`: hardware and system of this computer. Takes about a quarter of a second, to measure processor use. */
export type SystemInfoArgs = Record<string, never>;

/** Sizes are in bytes. */
export interface SystemInfoResult {
  hostname: string | null;
  os: { name: string; version: string | null; build: string | null; arch: string; uptime_s: number | null };
  computer: { manufacturer: string | null; model: string | null; board: string | null; bios: string | null };
  cpu: { name: string; cores: number | null; threads: number; usage_percent: number; mhz: number };
  memory: { total: number; used: number };
  gpus: { name: string; memory: number }[];
  disks: SystemDisk[];
  displays: { width: number; height: number; hz: number | null; scale_percent: number | null; primary: boolean }[];
  battery: { percent: number | null; charging: boolean; plugged: boolean; seconds_left: number | null } | null;
  /** Fields to leave out of a copy meant for other people, such as `hostname` and `disks.name`. */
  identifying: string[];
}

export interface SystemDisk {
  mount: string;
  name: string;
  kind: "ssd" | "hdd" | null;
  file_system: string;
  total: number;
  free: number;
  removable: boolean;
}

/** `fonts.list`: installed fonts, by family. The first call reads the font files; later ones are instant. */
export interface FontsListArgs {
  /** Reads the files again. */
  refresh?: boolean;
}

export interface FontsListResult {
  families: FontFamily[];
}

export interface FontFamily {
  name: string;
  monospaced: boolean;
  supports_latin: boolean;
  supports_latin_ext: boolean;
  styles: FontStyle[];
}

export interface FontStyle {
  /** 100 to 900. */
  weight: number;
  italic: boolean;
  /** Percent of the normal width. */
  stretch: number;
  monospaced: boolean;
  postscript_name: string;
  path: string;
  /** Position inside a font collection. */
  index: number;
  supports_latin: boolean;
  supports_latin_ext: boolean;
}

/** `ocr.languages`: text recognition languages installed in Windows, for the `language` option of the OCR tools. */
export type OcrLanguagesArgs = Record<string, never>;

export interface OcrLanguagesResult {
  /** `tag` is a language tag such as `pt-BR`. */
  languages: { tag: string; name: string }[];
}

// ---- Audio recorder ----

export type RecordSource = "microphone" | "computer";
export type RecordEnded = "device_lost" | "size_limit" | "write_failed";

/** `record.devices`: what can be recorded. */
export type RecordDevicesArgs = Record<string, never>;

export interface RecordDevicesResult {
  devices: {
    id: string;
    name: string;
    source: RecordSource;
    default: boolean;
    channels: number;
    sample_rate: number;
  }[];
}

/** `record.start`: starts recording to a WAV file. Only one recording at a time. */
export interface RecordStartArgs {
  /** Id from `record.devices`; the default microphone when left out. */
  device?: string | null;
  path: string;
}

export interface RecordStartResult {
  /** Differs from the one asked for when that file already existed. */
  path: string;
  source: RecordSource;
  channels: number;
  sample_rate: number;
}

/** `record.level`: level since the previous call, for the meter. */
export type RecordLevelArgs = Record<string, never>;

export interface RecordLevelResult {
  state: "recording" | "paused" | "ended";
  seconds: number;
  /** 0 to 1. */
  peak: number;
  rms: number;
  /** Text: `audio.record.r.ended_<ended>`. */
  ended: RecordEnded | null;
}

/** `record.pause` and `record.resume`: hold and continue the recording. */
export type RecordPauseArgs = Record<string, never>;

export interface RecordPauseResult {
  paused: boolean;
}

/** `record.stop`: finishes the file. Also needed after `state` is `ended`. */
export type RecordStopArgs = Record<string, never>;

export interface RecordStopResult {
  path: string;
  seconds: number;
  ended: RecordEnded | null;
  detail: string | null;
}

// ---- Windows integration ----

/** `shell.open`: opens a file or folder with its default program. */
export interface ShellOpenArgs {
  path: string;
}

export interface ShellOpenResult {
  /** The file is a program or script, so it was shown in its folder instead of being run. */
  revealed: boolean;
}

/** `shell.reveal`: shows a file selected in its folder. */
export interface ShellRevealArgs {
  path: string;
}

export type ShellRevealResult = null;

/** `shell.open_url`: opens an http or https address in the browser. */
export interface ShellOpenUrlArgs {
  url: string;
}

export type ShellOpenUrlResult = null;

/** `clipboard.read`: files, text and image in the clipboard. */
export interface ClipboardReadArgs {
  /** Saves the image as a PNG and returns `image_path`. Without it, `has_image` only tells that there is one. */
  image?: boolean;
}

export interface ClipboardReadResult {
  files: string[];
  text?: string;
  has_image: boolean;
  image_path?: string;
}

/** `clipboard.write_files`: copies files, ready to paste in Explorer. */
export interface ClipboardWriteFilesArgs {
  paths: string[];
}

export interface ClipboardWriteFilesResult {
  files: number;
}

/** `clipboard.write_image`: copies the picture in a file. */
export interface ClipboardWriteImageArgs {
  path: string;
}

export interface ClipboardWriteImageResult {
  width: number;
  height: number;
}

/** `integration.status`: which entries exist in the Explorer menus of this user. */
export type IntegrationStatusArgs = Record<string, never>;

export interface IntegrationStatusResult {
  context_menu: boolean;
  send_to: boolean;
  /** Program the entries open. */
  exe: string | null;
  /** That program is gone, for example because a portable copy was moved. Setting the part again repairs it. */
  broken: boolean;
}

/** `integration.set`: adds or removes one entry. Returns the new status. */
export interface IntegrationSetArgs {
  part: "context_menu" | "send_to";
  on: boolean;
  /** Program to open; this one when left out. */
  exe?: string | null;
  /** Text of the menu entry; follows the language of Windows when left out. */
  label?: string | null;
}

export type IntegrationSetResult = IntegrationStatusResult;

/** `components.list`: optional downloads. Sends nothing. */
export type ComponentsListArgs = Record<string, never>;

export type ComponentsListResult = Component[];

export interface Component {
  id: string;
  version: string;
  installed: boolean;
  installed_version: string | null;
  /** Bytes to download. */
  size: number;
  license: string;
  source_url: string;
  homepage: string;
  sha256: string;
}

/** `components.install`: downloads, verifies and unpacks a component. Reports `ComponentsInstallProgress`. */
export interface ComponentsInstallArgs {
  id: string;
}

export type ComponentsInstallResult = Component;

export interface ComponentsInstallProgress {
  phase: "download" | "verify" | "extract" | "done";
  received: number;
  total: number;
}

/** `components.remove`: deletes an installed component. */
export interface ComponentsRemoveArgs {
  id: string;
}

export type ComponentsRemoveResult = Component;
