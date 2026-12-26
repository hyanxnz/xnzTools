// Arguments and results of the `text.*` calls. Offsets and columns are ready for JavaScript strings (UTF-16).

/** `text.csv`: reads CSV as a table, detecting separator, header and column types. */
export interface TextCsvArgs {
  text: string;
  /** One character. Detected when missing. */
  delimiter?: string;
  /** Detected when missing. */
  has_header?: boolean;
  max_rows?: number;
}
export interface TextCsvResult {
  delimiter: string;
  has_header: boolean;
  headers: string[];
  /** At most `max_rows`. */
  rows: string[][];
  total_rows: number;
  /** Labels: `dev.csv.r.<type>`. */
  column_types: ("empty" | "integer" | "number" | "boolean" | "date" | "text")[];
  /** Numbers of rows with more or fewer cells than the header. */
  uneven_rows: number[];
}

/** `text.jwt`: opens a token and checks its signature when given a secret or public key. */
export interface TextJwtArgs {
  token: string;
  /** For HS256, HS384 and HS512. */
  secret?: string;
  /** The secret is written in Base64. */
  secret_base64?: boolean;
  /** PEM, for RS, PS, ES256, ES384 and EdDSA. */
  public_key?: string;
}
export interface TextJwtClaim {
  name: string;
  value: unknown;
  /** Only for claims that are points in time. */
  utc: string | null;
  local: string | null;
  seconds_from_now: number | null;
}
export interface TextJwtResult {
  header: unknown;
  payload: unknown;
  /** Indented JSON with digits and key order as in the token: show these. */
  header_text: string;
  payload_text: string;
  algorithm: string | null;
  claims: TextJwtClaim[];
  /** Labels: `dev.jwt.r.<status>`. */
  status: "expired" | "not_yet_valid" | "active" | "no_expiry";
  /** Labels: `dev.jwt.r.<signature>`. */
  signature: "none" | "unverified" | "valid" | "invalid";
  /** Why the signature could not be checked (English). */
  signature_detail: string | null;
}

/** `text.regex`: matches, groups and replacement of a regular expression. */
export interface TextRegexArgs {
  pattern: string;
  /** Any of `g i m s x`. Without `g` only the first match is returned and replaced. */
  flags?: string;
  text: string;
  /** Understands `$1`, `$<name>`, `$&`, `$$`, `\n` and `\t`. */
  replacement?: string | null;
}
export interface TextRegexMatch {
  start: number;
  end: number;
  /** 1-based. */
  line: number;
  /** `[start, end]` of groups 1, 2, ...; null when the group took no part. */
  groups: ([number, number] | null)[];
}
export interface TextRegexResult {
  /** A mistake in the pattern; `position` is an offset in it. */
  error: { message: string; position: number | null } | null;
  /** Names of groups 1, 2, ...; null when unnamed. */
  group_names: (string | null)[];
  /** At most 10,000. */
  matches: TextRegexMatch[];
  truncated: boolean;
  replaced: string | null;
}

/** `text.markdown`: safe HTML, where raw HTML shows as text and script links have no target. */
export interface TextMarkdownArgs {
  text: string;
  /** Tables, task lists, footnotes, alerts... Default true. */
  gfm?: boolean;
}
export interface TextMarkdownResult {
  html: string;
}

/** `text.markdown_export`: a complete HTML page with its own styles, ready to save. */
export interface TextMarkdownExportArgs {
  text: string;
  gfm?: boolean;
  /** Default: the first heading. */
  title?: string | null;
}
export interface TextMarkdownExportResult {
  html: string;
}

/** `text.unicode`: describes each character, up to 2000. */
export interface TextUnicodeArgs {
  text: string;
}
export interface TextUnicodeChar {
  char: string;
  /** `U+00E9`. */
  codepoint: string;
  /** Official English name. */
  name: string;
  /** General category, such as `Lu`. */
  category: string;
  script: string;
  /** Hexadecimal, separated by spaces. */
  utf8: string;
  utf16: string;
  html: string;
  offset: number;
  invisible: boolean;
  bidi: boolean;
  /** The ASCII character it can be mistaken for. */
  looks_like: string | null;
}
export interface TextUnicodeResult {
  chars: TextUnicodeChar[];
  /** Counts cover the whole text. */
  total: number;
  graphemes: number;
  truncated: boolean;
  invisible: number;
  bidi: number;
  confusable: number;
}

/** `text.diff`: compares two texts, as rows for side by side or unified views and as a patch. */
export interface TextDiffArgs {
  a: string;
  b: string;
  ignore_whitespace?: boolean;
  ignore_case?: boolean;
  /** How finely changes inside a line are marked. Default `word`. */
  granularity?: "line" | "word" | "char";
}
export interface TextDiffSide {
  /** 1-based. */
  line: number;
  parts: { text: string; changed: boolean }[];
}
export interface TextDiffRow {
  /** Labels: `text.diff.r.<kind>`. */
  kind: "equal" | "delete" | "insert" | "replace";
  left: TextDiffSide | null;
  right: TextDiffSide | null;
}
export interface TextDiffResult {
  identical: boolean;
  added: number;
  removed: number;
  /** 0 to 1. */
  similarity: number;
  /** At most 50,000. */
  rows: TextDiffRow[];
  truncated: boolean;
  line_endings_differ: boolean;
  /** Unified patch, always complete; empty when identical. */
  patch: string;
}

/** `text.password_strength`: how long a password would resist, estimated on this computer. */
export interface TextPasswordStrengthArgs {
  password: string;
}
export interface TextPasswordStrengthResult {
  /** Labels: `general.password.r.score_<score>`. */
  score: 0 | 1 | 2 | 3 | 4;
  guesses_log10: number;
  /** Trying on a site, 10 per second. */
  seconds_online: number;
  /** Stolen and well protected, 10 thousand per second. */
  seconds_offline_slow: number;
  /** Stolen and badly protected, 10 billion per second. */
  seconds_offline_fast: number;
  /** Labels: `general.password.r.<code>`. */
  warning: string | null;
  suggestions: string[];
}

/** How a code is drawn; shared by `text.qr` and `text.barcode`. */
export interface TextCodeLook {
  /** Default `svg`. */
  format?: "svg" | "png";
  /** `#rgb`, `#rrggbb` or `#rrggbbaa`. */
  dark?: string;
  /** The same, or `transparent`. */
  light?: string;
  /** Quiet zone in modules. Default: what the standard asks for. */
  margin?: number;
  /** Largest side of a PNG in pixels, 16 to 8192. Default 1024. The real size is the closest whole multiple below. */
  size?: number;
}
export interface TextCodeDrawing {
  svg: string | null;
  png_base64: string | null;
  /** Pixels for PNG, modules for SVG. */
  width: number;
  height: number;
  /** Labels: `general.qr.r.<warning>` and `general.barcode.r.<warning>`. */
  warnings: ("low_contrast" | "inverted" | "small_margin")[];
}

/** `text.qr`: draws a QR code. */
export interface TextQrArgs extends TextCodeLook {
  text: string;
  /** Error correction. Default `M`. */
  ecc?: "L" | "M" | "Q" | "H";
}
export interface TextQrResult extends TextCodeDrawing {
  /** 1 to 40. */
  version: number;
  /** Modules per side, without the margin. */
  modules: number;
}

/** `text.barcode`: draws a barcode, completing or verifying its check digit. */
export interface TextBarcodeArgs extends TextCodeLook {
  text: string;
  /** Labels: `general.barcode.r.<symbology>`. */
  symbology: "ean13" | "ean8" | "upca" | "code128" | "code39" | "itf" | "codabar" | "datamatrix" | "pdf417" | "aztec";
  /** Height of the bars in modules, for linear codes. */
  bar_height?: number;
  /** Writes the content under linear codes. Default true. */
  show_text?: boolean;
}
export interface TextBarcodeResult extends TextCodeDrawing {
  /** What is really encoded, with its check digit. */
  text: string;
}

/** `text.scan`: finds QR codes and barcodes in a picture file. */
export interface TextScanArgs {
  path: string;
}
export interface TextScanCode {
  /** `qr_code`, `ean_13`, `code_128`, `data_matrix`... */
  format: string;
  text: string;
  /** Labels: `general.scan.r.<content>`. */
  content: "url" | "wifi" | "vcard" | "pix" | "email" | "phone" | "sms" | "geo" | "event" | "text";
  /** Wi-Fi: ssid, security, password, hidden. Pix: key, name, city, amount, description, url. Labels: `general.scan.r.<key>`. */
  details: Record<string, string>;
  /** `[x, y]` in pixels of the upright picture. */
  points: [number, number][];
}
export interface TextScanResult {
  width: number;
  height: number;
  codes: TextScanCode[];
}
