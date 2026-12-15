import { invoke } from "@tauri-apps/api/core";
import { useEffect, useRef, useState, type ReactNode } from "react";
import type { CompanionLook, LlmView, OllamaModel, OllamaView } from "../shared/events";
import { act, IconButton, Icons } from "./Chrome";

type Msg = { ok: boolean; text: string } | null;

const field =
  "w-full rounded-lg border border-white/15 bg-black/30 px-3 py-2 text-[13px] text-white outline-none placeholder:text-white/35 focus:border-indigo-300/60 disabled:opacity-50";
const SWATCHES: Record<string, string> = { pink: "#ff6ec7", green: "#5cff9d", blue: "#4dc9ff", yellow: "#ffe45c" };
const MOTIONS = [
  { label: "Smooth", hz: 60 },
  { label: "Balanced", hz: 30 },
];
/** The panel is the focusable phase, so every control is reachable with Tab; this makes the focused one visible. */
const ring = "focus-visible:outline focus-visible:outline-2 focus-visible:outline-offset-1 focus-visible:outline-indigo-300";
const button =
  `${ring} rounded-lg bg-white/10 px-3 py-1.5 text-[12px] font-medium text-white/90 hover:bg-white/20 disabled:opacity-40`;

const gb = (bytes: number) => `${(bytes / 1073741824).toFixed(1)} GB`;

type Choice = { id: string; label: string; selected: boolean; content: ReactNode; className: string };

/**
 * A dropdown drawn inside the panel, not a native <select>: a native dropdown opens in its own window, which would not be
 * hidden from screen capture like the rest of the HUD. Keyboard: Enter, Space or an arrow opens it on the chosen item; arrows,
 * Home and End move; Enter or Space picks; Esc closes it (and keeps Settings open); Tab closes it and moves on.
 */
function Dropdown({ label, listLabel, current, choices, onPick, disabled = false, listClass = "" }: {
  label: string;
  listLabel: string;
  current: ReactNode;
  choices: Choice[];
  onPick: (id: string) => void;
  disabled?: boolean;
  listClass?: string;
}) {
  const [open, setOpen] = useState(false);
  const trigger = useRef<HTMLButtonElement>(null);
  const items = useRef<(HTMLButtonElement | null)[]>([]);
  useEffect(() => {
    if (open) items.current[Math.max(0, choices.findIndex((c) => c.selected))]?.focus();
  }, [open]);
  const close = () => {
    setOpen(false);
    trigger.current?.focus();
  };
  const onListKey = (e: React.KeyboardEvent) => {
    const n = choices.length;
    const at = items.current.findIndex((el) => el === document.activeElement);
    const to = e.key === "ArrowDown" ? (at + 1) % n : e.key === "ArrowUp" ? (at - 1 + n) % n : e.key === "Home" ? 0 : e.key === "End" ? n - 1 : -1;
    if (to >= 0) {
      e.preventDefault();
      items.current[to]?.focus();
    } else if (e.key === "Escape") {
      e.preventDefault();
      e.stopPropagation(); // the first Esc only closes the list; the panel's own Esc handler must not see it
      close();
    } else if (e.key === "Tab") {
      close(); // focus is back on the trigger before the browser moves it on
    }
  };
  return (
    <>
      <button
        ref={trigger}
        type="button"
        aria-label={label}
        aria-haspopup="listbox"
        aria-expanded={open}
        disabled={disabled}
        onMouseDown={(e) => e.preventDefault()}
        onClick={() => setOpen((o) => !o)}
        onKeyDown={(e) => {
          if (e.key === "ArrowDown" || e.key === "ArrowUp") {
            e.preventDefault();
            setOpen(true);
          }
        }}
        className={`${field} focus-visible:ring-2 focus-visible:ring-indigo-300/60 flex items-center justify-between text-left`}
      >
        {current}
        <span className="text-white/40">{open ? "▴" : "▾"}</span>
      </button>
      {open && (
        <div role="listbox" aria-label={listLabel} onKeyDown={onListKey} className={`flex flex-col overflow-hidden rounded-lg border border-white/15 bg-black/40 ${listClass}`}>
          {choices.map((c, i) => (
            <button
              key={c.id}
              ref={(el) => {
                items.current[i] = el;
              }}
              type="button"
              role="option"
              aria-label={c.label}
              aria-selected={c.selected}
              onMouseDown={(e) => e.preventDefault()}
              onClick={() => {
                close();
                onPick(c.id);
              }}
              className={`${c.className} outline-none hover:bg-white/10 focus-visible:bg-white/15`}
            >
              {c.content}
            </button>
          ))}
        </div>
      )}
    </>
  );
}

/** Row that copies `ollama pull <name>` (from Rust: the HUD never takes focus for the clipboard). */
function PullRow({ name, hint }: { name: string; hint: string }) {
  const [done, setDone] = useState(false);
  const [failed, setFailed] = useState(false);
  return (
    <div className="flex items-center gap-2 text-[12px] text-white/70">
      <span className="flex-1">
        {name} <span className="text-white/40">{hint}</span>
      </span>
      <button
        type="button"
        aria-label={`Copy command to download ${name}`}
        onMouseDown={(e) => e.preventDefault()}
        onClick={() =>
          void invoke("ollama_copy_pull", { name }).then(
            () => {
              setDone(true);
              setFailed(false);
            },
            () => {
              setDone(false);
              setFailed(true);
            },
          )
        }
        className={`${ring} rounded-lg bg-white/10 px-2 py-1 text-[11px] hover:bg-white/20`}
      >
        {failed ? "Couldn't copy" : done ? "Copied" : "Copy command"}
      </button>
    </div>
  );
}

/** Dropdown of the models installed in the user's own Ollama. No typing: pick one, or copy the command to get one. */
function ModelPicker({ ol, value, onPick, onRefresh }: { ol: OllamaView; value: string; onPick: (name: string) => void; onRefresh: () => void }) {
  const installed = ol.models.find((m) => m.name === value || m.name === `${value}:latest`);
  const warn = (m: OllamaModel | undefined) =>
    m?.fit === "toobig"
      ? `${m.name} (${gb(m.sizeBytes)}) is probably too big for this computer (${ol.ramGb} GB of memory). It may fail or be very slow.`
      : m?.fit === "tight"
        ? `${m.name} (${gb(m.sizeBytes)}) is a tight fit for ${ol.ramGb} GB of memory and may be slow.`
        : null;
  const note = warn(installed);
  return (
    <div className="flex flex-col gap-1 text-[12px] text-white/60">
      Model
      <Dropdown
        label="Model"
        listLabel="Installed models"
        disabled={!ol.running || ol.models.length === 0}
        current={<span>{value || "No model chosen"}</span>}
        listClass="max-h-40 overflow-y-auto no-scrollbar"
        onPick={onPick}
        choices={ol.models.map((m) => ({
          id: m.name,
          label: m.name,
          selected: m === installed,
          className: `flex justify-between gap-2 px-3 py-1.5 text-left text-[13px] ${m === installed ? "text-indigo-200" : "text-white/85"}`,
          content: (
            <>
              <span>{m.name}</span>
              <span className={m.fit === "ok" ? "text-white/40" : "text-amber-300"}>{gb(m.sizeBytes)}</span>
            </>
          ),
        }))}
      />
      {!ol.running && (
        <div className="flex items-center gap-2">
          <p className="m-0 text-[11px] text-amber-300">
            {ol.start === "notInstalled" ? "Ollama is not installed on this computer. Get it from ollama.com." : "Ollama did not start. Open it yourself, then refresh."}
          </p>
          <button type="button" onMouseDown={(e) => e.preventDefault()} onClick={onRefresh} className={`${ring} rounded border border-white/15 px-2 py-0.5 text-[11px] text-white/70 hover:bg-white/10`}>
            Refresh
          </button>
        </div>
      )}
      {ol.running && ol.models.length === 0 && (
        <div className="flex flex-col gap-1.5">
          <p className="m-0 text-[11px] text-white/50">
            No models downloaded yet. Suggested for this computer ({ol.ramGb} GB of memory, {ol.cores} cores). Copy a command and run it in a terminal.
          </p>
          {ol.suggestions.map((s) => (
            <PullRow key={s.name} name={s.name} hint={`about ${s.sizeGb} GB`} />
          ))}
        </div>
      )}
      {ol.running && ol.models.length > 0 && !installed && value && (
        <div className="flex flex-col gap-1">
          <p className="m-0 text-[11px] text-amber-300">{value} is not downloaded. Pick another model or copy the command.</p>
          <PullRow name={value} hint="" />
        </div>
      )}
      {note && <p className="m-0 text-[11px] text-amber-300">{note}</p>}
    </div>
  );
}

/** Provider + API key. Picking a provider is enough: the address and a default model come from Rust. */
export function SettingsPanel({ companion, voiceAsk, look }: { companion: boolean; voiceAsk: boolean; look: CompanionLook }) {
  const [v, setV] = useState<LlmView | null>(null);
  const [provider, setProvider] = useState("");
  const [model, setModel] = useState("");
  const [baseUrl, setBaseUrl] = useState("");
  const [key, setKey] = useState("");
  const [advanced, setAdvanced] = useState(false);
  const [msg, setMsg] = useState<Msg>(null);
  const [busy, setBusy] = useState(false);
  const root = useRef<HTMLDivElement>(null);
  const keyBox = useRef<HTMLInputElement>(null);
  // The look being edited. The sliders must follow the finger at once; Rust gets the value after a short pause.
  const [draft, setDraft] = useState(look);
  const timer = useRef<number>(0);
  const [lookErr, setLookErr] = useState(""); // a failed save of the cursor look, kept apart from provider messages
  const pending = useRef<CompanionLook | null>(null); // the latest look not yet sent to Rust
  const flush = () => {
    window.clearTimeout(timer.current);
    const next = pending.current;
    pending.current = null;
    if (next)
      invoke("companion_look_set", { ...next }).then(
        () => setLookErr(""),
        (e) => setLookErr(String(e)),
      );
  };
  const change = (patch: Partial<CompanionLook>) => {
    const next = { ...draft, ...patch };
    setDraft(next);
    pending.current = next;
    window.clearTimeout(timer.current);
    timer.current = window.setTimeout(flush, 120);
  };
  useEffect(() => flush, []); // closing Settings inside the pause must not lose the choice
  const [ol, setOl] = useState<OllamaView | null>(null);
  const [olBusy, setOlBusy] = useState(false); // asking Ollama (and starting it if it is not running) can take a few seconds
  const olSeq = useRef(0);
  const refreshOl = () => {
    const mine = ++olSeq.current; // only the newest request may show its result or clear the busy state
    setOlBusy(true);
    void invoke<OllamaView>("ollama_models")
      .then((r) => mine === olSeq.current && setOl(r))
      .catch(() => mine === olSeq.current && setOl(null))
      .finally(() => mine === olSeq.current && setOlBusy(false));
  };

  /** Refresh what Rust knows (key stored? defaults). Form fields are only filled on first load so a slow save cannot undo a newer choice. */
  const load = async (fillForm = false) => {
    const r = await invoke<LlmView>("llm_get");
    setV(r);
    if (fillForm) {
      setProvider(r.provider);
      setModel(r.model);
      setBaseUrl(r.provider === "custom" ? r.baseUrl : "");
    }
  };
  const [loadErr, setLoadErr] = useState(""); // why the first load failed; the panel offers a retry instead of waiting forever
  const firstLoad = () => {
    setLoadErr("");
    load(true).catch((e) => setLoadErr(String(e)));
  };
  useEffect(firstLoad, []);
  // The installed models are read again whenever the service in use changes (Rust reads what was saved).
  useEffect(() => {
    if (v) refreshOl();
  }, [v?.provider, v?.baseUrl, advanced]);
  // Esc is handled on the root, so something inside must hold focus even when there is no text box (e.g. Ollama needs no key).
  useEffect(() => {
    if (v) root.current?.focus({ preventScroll: true });
  }, [v === null]);
  useEffect(() => {
    if (v?.needsKey) keyBox.current?.focus();
  }, [v?.needsKey]);

  if (!v) {
    return (
      <div className="cue-in flex flex-col gap-2 rounded-2xl border border-white/10 bg-[rgba(14,14,20,0.93)] p-4 text-[13px] text-white/50">
        {loadErr ? (
          <>
            <p className="m-0 text-[12px] text-amber-300">Couldn't load settings: {loadErr}</p>
            <div className="flex gap-2">
              <button type="button" className={button} onMouseDown={(e) => e.preventDefault()} onClick={firstLoad}>
                Retry
              </button>
              <button type="button" className={button} onMouseDown={(e) => e.preventDefault()} onClick={() => act("settings")}>
                Close
              </button>
            </div>
          </>
        ) : (
          "Loading…"
        )}
      </div>
    );
  }

  const preset = v.presets.find((p) => p.id === provider);
  const needsKey = preset?.needsKey ?? true;
  const custom = provider === "custom";

  const save = async (): Promise<boolean> => {
    try {
      await invoke("llm_save", { provider, model: custom ? model : model === preset?.defaultModel ? "" : model, baseUrl });
      if (key.trim()) await invoke("key_save", { key });
      setKey("");
      await load();
      return true;
    } catch (e) {
      setMsg({ ok: false, text: String(e) });
      return false;
    }
  };

  const onProvider = (id: string) => {
    const p = v.presets.find((x) => x.id === id);
    setProvider(id);
    setModel(p?.defaultModel ?? "");
    setMsg(null);
    if (id !== "custom")
      void invoke("llm_save", { provider: id, model: "", baseUrl: "" })
        .then(() => load())
        .catch((e) => {
          // Rust kept the old provider: say so and show what it really holds, not the choice that did not take
          setMsg({ ok: false, text: String(e) });
          load(true).catch(() => {});
        });
  };

  const run = async (fn: () => Promise<void>) => {
    setBusy(true);
    setMsg(null);
    try {
      await fn();
    } catch (e) {
      setMsg({ ok: false, text: String(e) });
    } finally {
      setBusy(false);
    }
  };

  return (
    <div
      ref={root}
      tabIndex={-1}
      className="cue-in flex max-h-[460px] flex-col gap-3 overflow-y-auto rounded-2xl border border-white/10 bg-[rgba(14,14,20,0.95)] p-4 outline-none no-scrollbar"
      onKeyDown={(e) => {
        if (e.key === "Escape") act("settings");
      }}
    >
      <div className="flex items-center">
        <span className="flex-1 text-[14px] font-semibold text-white/90">Settings</span>
        <IconButton tabbable label="Close settings" onClick={() => act("settings")}>
          {Icons.close}
        </IconButton>
      </div>

      <div className="flex flex-col gap-1 text-[12px] text-white/60">
        AI provider
        <Dropdown
          label="AI provider"
          listLabel="Providers"
          current={<span>{preset?.label ?? provider}</span>}
          onPick={onProvider}
          choices={v.presets.map((p) => ({
            id: p.id,
            label: p.label,
            selected: p.id === provider,
            className: `px-3 py-1.5 text-left text-[13px] ${p.id === provider ? "text-indigo-200" : "text-white/85"}`,
            content: p.label,
          }))}
        />
      </div>

      <div className="flex items-center gap-3 text-[12px] text-white/60">
        <span className="flex-1">
          Cursor companion
          <span className="block text-[11px] text-white/40">A small guide beside your cursor that shows where to click. Hide or show the panel with Ctrl+Space.</span>
        </span>
        <button
          type="button"
          role="switch"
          aria-checked={companion}
          aria-label="Cursor companion"
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => act("companion_toggle")}
          className={`${ring} relative h-5 w-9 shrink-0 rounded-full transition-colors ${companion ? "bg-indigo-400" : "bg-white/20"}`}
        >
          <span className={`absolute top-0.5 h-4 w-4 rounded-full bg-white transition-all ${companion ? "left-[18px]" : "left-0.5"}`} />
        </button>
      </div>

      <div className="flex items-center gap-3 text-[12px] text-white/60">
        <span className="flex-1">
          Ask by voice
          <span className="block text-[11px] text-white/40">Hold right Ctrl + right Alt, say your question, let go. The microphone is open only while you hold.</span>
        </span>
        <button
          type="button"
          role="switch"
          aria-checked={voiceAsk}
          aria-label="Ask by voice"
          onMouseDown={(e) => e.preventDefault()}
          onClick={() => act("voice_ask_toggle")}
          className={`${ring} relative h-5 w-9 shrink-0 rounded-full transition-colors ${voiceAsk ? "bg-indigo-400" : "bg-white/20"}`}
        >
          <span className={`absolute top-0.5 h-4 w-4 rounded-full bg-white transition-all ${voiceAsk ? "left-[18px]" : "left-0.5"}`} />
        </button>
      </div>

      {companion && (
        <div className="flex flex-col gap-2.5 text-[12px] text-white/60" aria-label="Cursor look">
          <div className="flex items-center gap-2">
            <span className="w-14">Color</span>
            {Object.entries(SWATCHES).map(([name, hex]) => (
              <button
                key={name}
                type="button"
                aria-label={name}
                aria-pressed={draft.color === name}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => change({ color: name })}
                style={{ background: hex }}
                className={`${ring} h-5 w-5 rounded-full ${draft.color === name ? "ring-2 ring-white ring-offset-2 ring-offset-[#0e0e14]" : "opacity-70 hover:opacity-100"}`}
              />
            ))}
          </div>
          <label className="flex items-center gap-2">
            <span className="w-14">Size</span>
            <input aria-label="Size" type="range" min={8} max={22} step={1} className={`${ring} flex-1`} value={draft.size} onChange={(e) => change({ size: Number(e.target.value) })} />
            <span className="w-6 text-right tabular-nums">{draft.size}</span>
          </label>
          <div className="flex items-center gap-2">
            <span className="w-14">Motion</span>
            {MOTIONS.map((m) => (
              <button
                key={m.label}
                type="button"
                aria-pressed={(draft.hz >= 60) === (m.hz >= 60)}
                onMouseDown={(e) => e.preventDefault()}
                onClick={() => change({ hz: m.hz })}
                className={`${ring} rounded-lg px-2.5 py-1 ${(draft.hz >= 60) === (m.hz >= 60) ? "bg-indigo-400 text-white" : "bg-white/10 text-white/80 hover:bg-white/20"}`}
              >
                {m.label}
              </button>
            ))}
          </div>
          <p className="m-0 text-[11px] leading-snug text-white/40">
            {draft.hz >= 60 ? "Smooth follows the cursor most closely but uses more CPU while you move the mouse." : "Balanced is smooth enough for most people and lighter on the CPU."}
          </p>
        </div>
      )}

      <p className="m-0 text-[11px] leading-snug text-white/45">
        Walkthroughs send the front app's name and the labels of its buttons and menus to this provider. Never window titles, tab or file
        names, text fields, anything you typed, or screenshots. In web browsers only the app name is sent.
      </p>

      {needsKey ? (
        <label className="flex flex-col gap-1 text-[12px] text-white/60">
          API key
          <input
            ref={keyBox}
            aria-label="API key"
            type="password"
            autoComplete="off"
            spellCheck={false}
            className={field}
            placeholder={v.hasKey ? "A key is saved. Paste a new one to replace it" : "Paste your API key"}
            value={key}
            onChange={(e) => setKey(e.target.value)}
            onKeyDown={(e) => {
              if (e.key === "Enter") void run(async () => void (await save() && setMsg({ ok: true, text: "Saved" })));
            }}
          />
        </label>
      ) : (
        <p className="text-[12px] text-white/60">No key needed. Make sure Ollama is running on this computer.</p>
      )}

      <div className="flex flex-wrap items-center gap-2">
        <button
          type="button"
          className={button}
          disabled={busy}
          onClick={() => run(async () => void ((await save()) && setMsg({ ok: true, text: "Saved" })))}
        >
          Save
        </button>
        <button
          type="button"
          className={button}
          disabled={busy}
          onClick={() =>
            run(async () => {
              if (!(await save())) return;
              try {
                setMsg({ ok: true, text: await invoke<string>("llm_test") });
              } catch (e) {
                setMsg({ ok: false, text: String(e) });
              }
            })
          }
        >
          Test
        </button>
        {v.hasKey && needsKey && (
          <button
            type="button"
            className={button}
            disabled={busy}
            onClick={() =>
              run(async () => {
                await invoke("key_remove");
                await load();
                setMsg({ ok: true, text: "Key removed" });
              })
            }
          >
            Remove key
          </button>
        )}
        {lookErr && <span className="text-[12px] text-amber-300">{lookErr}</span>}
        {msg && <span className={`text-[12px] ${msg.ok ? "text-emerald-300" : "text-amber-300"}`}>{msg.text}</span>}
      </div>

      <button
        type="button"
        className={`${ring} self-start rounded text-[12px] text-white/45 hover:text-white/80`}
        onClick={() => setAdvanced((a) => !a)}
      >
        {advanced || custom ? "▾" : "▸"} Advanced
      </button>
      {(advanced || custom) && (
        <div className="flex flex-col gap-2">
          {olBusy && provider === "ollama" && v.provider === provider && (ol === null || !ol.running) ? (
            <p className="m-0 text-[12px] text-white/60">Starting Ollama…</p>
          ) : ol?.local && v.provider === provider ? (
            <ModelPicker
              ol={ol}
              onRefresh={refreshOl}
              value={model}
              onPick={(name) => {
                setModel(name);
                void invoke("llm_save", { provider, model: custom || name !== preset?.defaultModel ? name : "", baseUrl: custom ? baseUrl : "" })
                  .then(() => load())
                  .catch((e) => setMsg({ ok: false, text: String(e) }));
              }}
            />
          ) : (
            <label className="flex flex-col gap-1 text-[12px] text-white/60">
              Model
              <input aria-label="Model" className={field} value={model} spellCheck={false} onChange={(e) => setModel(e.target.value)} />
            </label>
          )}
          <label className="flex flex-col gap-1 text-[12px] text-white/60">
            Service address
            <input
              aria-label="Service address"
              className={field}
              value={custom ? baseUrl : v.provider === provider ? v.baseUrl : ""}
              disabled={!custom}
              spellCheck={false}
              placeholder="https://…/v1"
              onChange={(e) => setBaseUrl(e.target.value)}
            />
          </label>
        </div>
      )}

      <p className="text-[11px] leading-snug text-white/40">
        Your key is kept in Windows Credential Manager. When you ask for an answer, your question and a few recent
        transcript lines go to the provider you chose. Audio never leaves this computer.
      </p>
    </div>
  );
}
