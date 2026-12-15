// Payloads emitted by Rust (src-tauri/src/hud.rs). Rust owns this state; the webview only renders it.
export type Phase = "pill" | "card" | "quicktype" | "settings";

export interface Code {
  lang: string;
  text: string;
}

export interface Content {
  question: string | null;
  bullets: string[];
  code: Code | null;
  pending: boolean;
  error: string | null;
  errorAction: "settings" | null;
}

export interface Line {
  who: "me" | "remote";
  text: string;
  isFinal: boolean;
}

export interface TutorView {
  step: number;
  total: number;
  instruction: string;
  status: string | null;
  /** The step could not be found on screen: offer to plan the rest again. */
  replan: boolean;
}

export interface CompanionLook {
  color: string;
  size: number;
  hz: number;
  tau: number;
}

export interface HudState {
  phase: Phase;
  listening: boolean;
  transcriptLine: string;
  lines: Line[];
  content: Content;
  warning: string | null;
  toast: string | null;
  tutor: TutorView | null;
  companion: boolean;
  companionLook: CompanionLook;
  voiceAsk: boolean;
  /** Asking by voice (hold Ctrl+Alt): listening to the question, then working out the words. */
  voice: "off" | "listening" | "working";
  /** Seconds before a voice hold ends by itself; only set in its last seconds. */
  voiceLeft: number | null;
}

/** Settings panel data (Rust `llm_get`). The API key itself never reaches the webview. */
export interface PresetView {
  id: string;
  label: string;
  needsKey: boolean;
  defaultModel: string;
}

export interface LlmView {
  provider: string;
  model: string;
  defaultModel: string;
  baseUrl: string;
  hasKey: boolean;
  needsKey: boolean;
  presets: PresetView[];
}

/** Local Ollama models for the settings dropdown (Rust `ollama_models`). */
export interface OllamaModel {
  name: string;
  sizeBytes: number;
  fit: "ok" | "tight" | "toobig";
}

export interface OllamaView {
  local: boolean;
  running: boolean;
  /** What happened when Cue made sure Ollama was running: already up, started by Cue, not installed, or did not start. */
  start: "up" | "started" | "notInstalled" | "failed" | null;
  models: OllamaModel[];
  ramGb: number;
  cores: number;
  suggestions: { name: string; sizeGb: number }[];
}
