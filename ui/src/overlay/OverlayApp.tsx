import * as Tabs from '@radix-ui/react-tabs';
import * as Tooltip from '@radix-ui/react-tooltip';
import { Check, Circle, FolderDown, FolderOpen, Keyboard, Mic, MicOff, Mouse, Pencil, Save, Sparkles, Square, X } from 'lucide-react';
import { useEffect, useRef, useState, type PointerEvent } from 'react';
import { createRoot } from 'react-dom/client';
import { invoke } from '@tauri-apps/api/core';
import { getCurrentWebviewWindow } from '@tauri-apps/api/webviewWindow';
import { Annotator } from './Annotator';
import { Button } from '../components/ui/button';
import { Picker, Tip, Toggle } from '../components/ui/controls';
import { presetLabel, t } from '../lib/i18n';
import { presets, type CustomSettings, type Device, type Language, type Monitor, type Preset, type Progress, type Rect, type Settings } from '../lib/types';
import { cn, formatBytes, formatTime } from '../lib/utils';
import '../index.css';

type Context = { settings: Settings; monitor: Monitor; generation: number };
type ToastInfo = {
  clip_id: string; duration_ms: number; size_bytes: number;
  has_keystrokes: boolean; keystroke_count: number;
  has_mouse_events: boolean; mouse_event_count: number;
  copied_with_events: boolean; auto_copied: boolean; language: Language;
};
type Drag = { mode: string; x: number; y: number; rect: Rect };

const nativeWindow = getCurrentWebviewWindow();
const handles = [
  ['nw', 'top-0 left-0 -translate-x-1/2 -translate-y-1/2 cursor-nwse-resize'],
  ['n', 'top-0 left-1/2 -translate-x-1/2 -translate-y-1/2 cursor-ns-resize'],
  ['ne', 'top-0 right-0 translate-x-1/2 -translate-y-1/2 cursor-nesw-resize'],
  ['e', 'top-1/2 right-0 translate-x-1/2 -translate-y-1/2 cursor-ew-resize'],
  ['se', 'bottom-0 right-0 translate-x-1/2 translate-y-1/2 cursor-nwse-resize'],
  ['s', 'bottom-0 left-1/2 -translate-x-1/2 translate-y-1/2 cursor-ns-resize'],
  ['sw', 'bottom-0 left-0 -translate-x-1/2 translate-y-1/2 cursor-nesw-resize'],
  ['w', 'top-1/2 left-0 -translate-x-1/2 -translate-y-1/2 cursor-ew-resize'],
] as const;

const clamp = (value: number, min: number, max: number) => Math.min(Math.max(value, min), Math.max(min, max));

function bounded(rect: Rect, monitor: Monitor): Rect {
  const scale = monitor.scale_factor;
  const limitX = monitor.width / scale;
  const limitY = monitor.height / scale;
  const min = 64 / scale;
  const x = clamp(rect.x, 0, limitX - min);
  const y = clamp(rect.y, 0, limitY - min);
  return { ...rect, x, y, width: clamp(Math.min(rect.x + rect.width, limitX) - x, min, limitX - x), height: clamp(Math.min(rect.y + rect.height, limitY) - y, min, limitY - y) };
}

function pixelSize(start: number, length: number, scale: number, limit: number) {
  limit -= limit % 2;
  const rounded = Math.round(start * scale);
  const offset = Math.min(rounded + rounded % 2, limit - 64);
  const end = Math.round((start + length) * scale);
  const available = Math.max(64, Math.min(end - end % 2, limit) - offset);
  return Math.min(available, Math.max(64, 2 * Math.round(length * scale / 2)));
}

function defaultRect({ monitor, settings }: Context): Rect {
  if (settings.last_region?.monitor_id === monitor.id) return bounded(settings.last_region, monitor);
  const screenWidth = monitor.width / monitor.scale_factor;
  const screenHeight = monitor.height / monitor.scale_factor;
  const width = Math.min(screenWidth * 0.85, settings.custom.width / monitor.scale_factor);
  const height = Math.min(screenHeight * 0.8, settings.custom.height / monitor.scale_factor);
  return bounded({ x: (screenWidth - width) / 2, y: (screenHeight - height) / 2, width, height, monitor_id: monitor.id }, monitor);
}

function NumberField({ label, placeholder, min, max, value, change, reset }: { label: string; placeholder: string; min: number; max: number; value: number | null; change: (value: number | null) => void; reset?: () => void }) {
  return <label className="grid gap-1 text-xs text-muted-foreground">{label}
    <input className="h-8 min-w-0 rounded-md border border-input bg-card px-2 font-mono text-foreground focus-visible:outline-2 focus-visible:outline-ring" type="number" min={min} max={max} value={value ?? ''} placeholder={placeholder}
      onBlur={reset} onChange={event => change(event.target.value === '' ? null : Number(event.target.value))} />
  </label>;
}

function Selection() {
  const [settings, setSettings] = useState<Settings>();
  const [monitor, setMonitor] = useState<Monitor>();
  const [generation, setGeneration] = useState(0);
  const [rect, setRect] = useState<Rect>();
  const [devices, setDevices] = useState<Device[]>([]);
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');
  const [customOpen, setCustomOpen] = useState(false);
  const drag = useRef<Drag | undefined>(undefined);
  const mainRef = useRef<HTMLElement>(null);
  const [widthInput, setWidthInput] = useState<number | null | undefined>();
  const [heightInput, setHeightInput] = useState<number | null | undefined>();

  useEffect(() => {
    if (generation > 0) mainRef.current?.focus();
  }, [generation]);

  useEffect(() => {
    let active = true;
    const update = (context: Context) => {
      if (!active) return;
      setSettings(context.settings);
      setMonitor(context.monitor);
      setGeneration(context.generation);
      setRect(defaultRect(context));
      setCustomOpen(context.settings.preset === 'custom');
      setWidthInput(undefined);
      setHeightInput(undefined);
      setError('');
      setBusy(false);
      requestAnimationFrame(() => requestAnimationFrame(() => { if (active) void invoke('overlay_ready', { generation: context.generation }); }));
    };
    const signal = nativeWindow.listen<Context>('selection-context', event => update(event.payload));
    void signal.then(() => invoke<Context>('overlay_context')).then(update).catch(() => {});
    const failure = nativeWindow.listen<string>('recording-error', event => setError(event.payload));
    return () => { active = false; void signal.then(unlisten => unlisten()); void failure.then(unlisten => unlisten()); };
  }, []);

  const activeLangRef = useRef<Language>('en');
  activeLangRef.current = settings?.language ?? 'en';

  useEffect(() => {
    if (!settings?.mic_enabled) return;
    let active = true;
    invoke<Device[]>('microphones').then(list => {
      if (!active) return;
      setDevices(list);
      setSettings(current => current && ({ ...current, mic_device: list.find(device => device.id === current.mic_device)?.id ?? list[0]?.id ?? null }));
      if (!list.length) setError(t(activeLangRef.current).noMic);
    }).catch(() => { if (active) setError(t(activeLangRef.current).listMicErr); });
    return () => { active = false; };
  }, [settings?.mic_enabled]);

  if (!settings || !monitor || !rect) return null;
  const lang: Language = settings.language ?? 'en';
  const copy = t(lang);
  const scale = monitor.scale_factor;
  const screenWidth = monitor.width / scale;
  const screenHeight = monitor.height / scale;
  const pixelWidth = pixelSize(rect.x, rect.width, scale, monitor.width);
  const pixelHeight = pixelSize(rect.y, rect.height, scale, monitor.height);
  const custom = settings.preset === 'custom';
  const toolbarWidth = Math.min(settings.mic_enabled ? 608 : 472, screenWidth - 12);
  const flip = rect.y + rect.height + (customOpen ? 142 : 46) > screenHeight && rect.y > (customOpen ? 138 : 43);
  const barTop = flip ? rect.y - 39 : clamp(rect.y + rect.height + 7, 6, screenHeight - (customOpen ? 142 : 38));
  const patch = (values: Partial<Settings>) => setSettings(current => current && { ...current, ...values });
  const patchCustom = (values: Partial<CustomSettings>) => patch({ custom: { ...settings.custom, ...values } });

  function pointerDown(event: PointerEvent<HTMLDivElement>) {
    if (event.button !== 0 || !rect) return;
    const mode = (event.target as HTMLElement).dataset.handle ?? 'new';
    drag.current = { mode, x: event.clientX, y: event.clientY, rect };
    setWidthInput(undefined);
    setHeightInput(undefined);
    event.currentTarget.setPointerCapture(event.pointerId);
  }

  function pointerMove(event: PointerEvent<HTMLDivElement>) {
    if (!drag.current || !monitor) return;
    const { mode, x, y, rect: original } = drag.current;
    const dx = event.clientX - x;
    const dy = event.clientY - y;
    let next = { ...original };
    const min = 64 / scale;
    if (mode === 'new') {
      if (Math.abs(dx) + Math.abs(dy) < 3) return;
      next = { ...original, x: Math.min(x, event.clientX), y: Math.min(y, event.clientY), width: Math.abs(dx), height: Math.abs(dy) };
    } else if (mode === 'move') {
      next.x = clamp(original.x + dx, 0, screenWidth - original.width);
      next.y = clamp(original.y + dy, 0, screenHeight - original.height);
    } else {
      const right = original.x + original.width;
      const bottom = original.y + original.height;
      if (mode.includes('w')) { next.x = clamp(original.x + dx, 0, right - min); next.width = right - next.x; }
      if (mode.includes('n')) { next.y = clamp(original.y + dy, 0, bottom - min); next.height = bottom - next.y; }
      if (mode.includes('e')) next.width = clamp(original.width + dx, min, screenWidth - original.x);
      if (mode.includes('s')) next.height = clamp(original.height + dy, min, screenHeight - original.y);
    }
    setRect(bounded(next, monitor));
  }

  async function start() {
    if (!rect || !settings || busy) return;
    setError('');
    setBusy(true);
    try { await invoke('start_recording', { rect, generation, settings: { ...settings, custom: { ...settings.custom, width: pixelWidth, height: pixelHeight } } }); }
    catch (error) { setError(String(error)); }
    finally { setBusy(false); }
  }

  async function pickTarget() {
    try {
      const target = await invoke<string | null>('pick_save_target');
      if (target) patch({ save_target_path: target, save_enabled: true });
    } catch (error) { setError(String(error)); }
  }

  function toggleLanguage() {
    const next: Language = lang === 'en' ? 'zh' : 'en';
    patch({ language: next });
    void invoke('set_language', { language: next }).catch(() => {});
  }

  return <main ref={mainRef} className="relative h-screen w-screen overflow-hidden select-none" tabIndex={-1} onKeyDown={event => {
    if (event.defaultPrevented) return;
    if (event.key === 'Escape') void invoke('cancel_selection');
    if (event.key === 'Enter' && !['BUTTON', 'INPUT'].includes((event.target as HTMLElement).tagName)) void start();
  }}>
    <div className="absolute inset-0 cursor-crosshair touch-none" onPointerDown={pointerDown} onPointerMove={pointerMove} onPointerUp={() => { drag.current = undefined; }} onPointerCancel={() => { drag.current = undefined; }}>
      <div data-handle="move" className="absolute cursor-move border-2 border-emerald-400 shadow-[0_0_0_120vmax_rgba(9,9,11,.56)]" style={{ left: rect.x, top: rect.y, width: rect.width, height: rect.height }}>
        <span className="pointer-events-none absolute left-2 top-2 whitespace-nowrap rounded bg-zinc-950/85 px-2 py-0.5 font-mono text-xs text-white">{copy.pixels(pixelWidth, pixelHeight)}</span>
        {handles.map(([handle, position]) => <span key={handle} data-handle={handle} className={cn('absolute size-2.5 rounded-[2px] border border-zinc-900 bg-emerald-300', position)} />)}
      </div>
    </div>
    <section className="absolute flex flex-col" style={{ top: barTop, left: clamp(rect.x + rect.width / 2 - toolbarWidth / 2, 6, screenWidth - toolbarWidth - 6), width: toolbarWidth }} aria-label={copy.toolbarAria}>
      <div className="z-10 flex h-8 items-center gap-1 rounded-lg border border-border bg-card px-0.5 text-foreground shadow-md">
        <Tabs.Root value={settings.preset} onValueChange={value => { patch({ preset: value as Preset }); setCustomOpen(value === 'custom'); }}>
          <Tabs.List className="relative grid h-7 grid-cols-3 items-center rounded-md bg-muted p-0.5" aria-label={copy.presetsAria}>
            <span className="preset-indicator absolute inset-y-0.5 left-0.5 w-[calc((100%-4px)/3)] rounded bg-card" style={{ transform: `translateX(${100 * presets.findIndex(p => p.id === settings.preset)}%)` }} />
            {presets.map(preset => <Tabs.Trigger key={preset.id} value={preset.id} onClick={() => { if (preset.id === 'custom' && custom) setCustomOpen(open => !open); }} className="relative rounded px-1.5 text-xs font-medium whitespace-nowrap text-muted-foreground focus-visible:outline-2 focus-visible:outline-ring data-[state=active]:text-foreground">{presetLabel(preset.id, lang)}</Tabs.Trigger>)}
          </Tabs.List>
        </Tabs.Root>
        <div className="ml-auto flex min-w-0 items-center gap-0.5">
          <Tip text={copy.mic}><Toggle aria-label={copy.mic} checked={settings.mic_enabled} onCheckedChange={enabled => { setError(''); patch({ mic_enabled: enabled }); }}>{settings.mic_enabled ? <Mic strokeWidth={1.75} /> : <MicOff strokeWidth={1.75} />}</Toggle></Tip>
          {settings.mic_enabled && <div className="w-28 min-w-0 [&_button]:h-7"><Picker label={copy.pickMic} value={settings.mic_device ?? ''} options={devices} onChange={mic_device => patch({ mic_device })} /></div>}
          <Tip text={settings.keylog_enabled ? copy.keyOn : copy.keyOff}><Toggle aria-label={copy.keyAria} checked={settings.keylog_enabled} onCheckedChange={keylog_enabled => patch({ keylog_enabled })}><Keyboard strokeWidth={1.75} /></Toggle></Tip>
          <Tip text={settings.mouselog_enabled ? copy.mouseOn : copy.mouseOff}><Toggle aria-label={copy.mouseAria} checked={settings.mouselog_enabled} onCheckedChange={mouselog_enabled => patch({ mouselog_enabled })}><Mouse strokeWidth={1.75} /></Toggle></Tip>
          <Tip text={copy.saveAs}><Toggle aria-label={copy.saveAs} checked={settings.save_enabled} onCheckedChange={save_enabled => { patch({ save_enabled }); if (save_enabled && !settings.save_target_path) void pickTarget(); }}><Save strokeWidth={1.75} /></Toggle></Tip>
          {settings.save_enabled && <Tip text={settings.save_target_path ?? copy.pickFolder}><Button variant="icon" aria-label={copy.pickFolder} onClick={() => void pickTarget()}><FolderOpen strokeWidth={1.75} /></Button></Tip>}
          <Tip text={copy.langTip}><Button variant="ghost" className="size-7 px-0 font-mono text-[11px] font-semibold" aria-label={copy.langAria} onClick={toggleLanguage}>{copy.langBadge}</Button></Tip>
        </div>
        <Button variant="primary" className="h-7" disabled={busy} onClick={() => void start()}><Circle strokeWidth={1.75} />{copy.startBtn}</Button>
      </div>
      <div className={cn('options-drawer', flip && 'absolute inset-x-0 bottom-full')} data-open={customOpen}>
        <div className="overflow-hidden"><div className="my-1 grid grid-cols-3 gap-1.5 rounded-lg border border-border bg-card p-2 shadow-md">
          <NumberField label={copy.widthLabel} placeholder={copy.auto} min={64} max={monitor.width} value={widthInput === undefined ? pixelWidth : widthInput} reset={() => setWidthInput(undefined)} change={value => { setWidthInput(value); if (value && value >= 64) setRect(bounded({ ...rect, x: Math.min(rect.x, Math.max(0, screenWidth - value / scale)), width: value / scale }, monitor)); }} />
          <NumberField label={copy.heightLabel} placeholder={copy.auto} min={64} max={monitor.height} value={heightInput === undefined ? pixelHeight : heightInput} reset={() => setHeightInput(undefined)} change={value => { setHeightInput(value); if (value && value >= 64) setRect(bounded({ ...rect, y: Math.min(rect.y, Math.max(0, screenHeight - value / scale)), height: value / scale }, monitor)); }} />
          <label className="grid gap-1 text-xs text-muted-foreground">{copy.scaleLabel}<Picker label={copy.scaleLabel} value={String(settings.custom.scale_percent)} options={[100, 75, 50].map(scale => ({ id: String(scale), name: `${scale}%` }))} onChange={value => patchCustom({ scale_percent: Number(value) })} /></label>
          <NumberField label={copy.fpsLabel} placeholder={copy.auto} min={1} max={30} value={settings.custom.fps} change={value => patchCustom({ fps: value ?? 0 })} />
          <NumberField label={copy.bitrateLabel} placeholder={copy.auto} min={100} max={5000} value={settings.custom.max_bitrate_kbps} change={value => patchCustom({ max_bitrate_kbps: value })} />
          <NumberField label={copy.crfLabel} placeholder={copy.auto} min={18} max={36} value={settings.custom.crf} change={value => patchCustom({ crf: value ?? 0 })} />
        </div></div>
      </div>
      {error && <p role="alert" className="mt-1 rounded-md border border-border bg-card px-2 py-1 text-xs text-destructive">{error}</p>}
    </section>
  </main>;
}

function Hud() {
  const [progress, setProgress] = useState<Progress>({ elapsed_ms: 0, bytes: 0, frames: 0 });
  const [audioLevel, setAudioLevel] = useState(0);
  const [pressedKeys, setPressedKeys] = useState<string[]>([]);
  const [laserActive, setLaserActive] = useState(false);
  const [pending, setPending] = useState(false);
  const params = new URLSearchParams(window.location.search);
  const mic = params.get('mic') === '1';
  const keylog = params.get('keylog') === '1';
  const mouse = params.get('mouse') === '1';
  const laser = params.get('laser') === '1';
  const lang: Language = params.get('lang') === 'zh' ? 'zh' : 'en';
  const copy = t(lang);
  const inputLive = keylog || mouse;
  const lastAudioAt = useRef(0);
  const pressedAt = useRef(0);
  const clearKeysTimer = useRef<number | undefined>(undefined);

  useEffect(() => {
    const listen = nativeWindow.listen<Progress>('recording-progress', event => setProgress(event.payload));
    const audioListen = mic
      ? nativeWindow.listen<number>('recording-audio-level', event => {
          lastAudioAt.current = Date.now();
          setAudioLevel(prev => Math.max(event.payload, Math.round(prev * 0.45)));
        })
      : undefined;
    const keysListen = inputLive
      ? nativeWindow.listen<string[]>('recording-keys', event => {
          window.clearTimeout(clearKeysTimer.current);
          const keys = event.payload;
          if (keys.length > 0) {
            pressedAt.current = Date.now();
            setPressedKeys(keys);
            if (keys.some(k => k === 'Wheel ↑' || k === 'Wheel ↓')) {
              const stripped = keys.filter(k => k !== 'Wheel ↑' && k !== 'Wheel ↓');
              clearKeysTimer.current = window.setTimeout(() => setPressedKeys(stripped), 350);
            }
          } else {
            const elapsed = Date.now() - pressedAt.current;
            if (elapsed >= 220) {
              setPressedKeys([]);
            } else {
              clearKeysTimer.current = window.setTimeout(() => setPressedKeys([]), 220 - elapsed);
            }
          }
        })
      : undefined;
    const laserListen = laser
      ? nativeWindow.listen<boolean>('recording-laser', event => setLaserActive(event.payload))
      : undefined;
    const decay = mic
      ? window.setInterval(() => {
          if (Date.now() - lastAudioAt.current > 110) {
            setAudioLevel(prev => (prev <= 2 ? 0 : Math.floor(prev * 0.65)));
          }
        }, 90)
      : undefined;
    void listen.then(() => requestAnimationFrame(() => { void invoke('hud_ready'); }));
    return () => {
      void listen.then(unlisten => unlisten());
      if (audioListen) void audioListen.then(unlisten => unlisten());
      if (keysListen) void keysListen.then(unlisten => unlisten());
      if (laserListen) void laserListen.then(unlisten => unlisten());
      if (decay) window.clearInterval(decay);
      window.clearTimeout(clearKeysTimer.current);
    };
  }, [mic, inputLive, laser]);

  function end(action: 'stop' | 'cancel') {
    setPending(true);
    void invoke('hud_action', { action }).catch(() => setPending(false));
  }

  const activeBars = Math.round((audioLevel / 100) * 10);
  const LiveIcon = mouse && !keylog ? Mouse : Keyboard;
  return <main className="flex h-8 w-full items-center gap-1.5 rounded-lg border border-border bg-card px-1.5 text-xs">
    <span className="ml-0.5 size-2 shrink-0 rounded-full bg-success" aria-label={copy.recording} />
    {mic && <span className="inline-flex shrink-0 items-center gap-1 rounded bg-muted/70 px-1.5 py-0.5" aria-label={copy.micVol(audioLevel)}>
      <Mic className="size-3 shrink-0 text-success" strokeWidth={1.75} />
      <span className="inline-flex items-end gap-[2px]" aria-hidden="true">
        {[0, 1, 2, 3, 4, 5, 6, 7, 8, 9].map(idx => {
          const on = idx < activeBars;
          const color = !on ? 'bg-input/60' : idx >= 9 ? 'bg-destructive' : idx >= 7 ? 'bg-warning' : 'bg-success';
          return <span key={idx} className={cn('h-3 w-[3px] rounded-[1px] transition-colors duration-75', color)} />;
        })}
      </span>
    </span>}
    {inputLive && <span className="inline-flex h-6 w-[148px] shrink-0 items-center gap-1 overflow-hidden rounded bg-muted/70 px-1.5" aria-label={pressedKeys.length ? copy.currentInput(pressedKeys.join('+')) : copy.waitingInput}>
      <LiveIcon className={cn('size-3 shrink-0', pressedKeys.length ? 'text-success' : 'text-muted-foreground')} strokeWidth={1.75} />
      {pressedKeys.length ? (
        <span className="inline-flex min-w-0 items-center gap-0.5 overflow-hidden">
          {pressedKeys.map((key, idx) => {
            const isMod = key === 'Ctrl' || key === 'Shift' || key === 'Alt' || key === 'Win';
            const isMouseAccent = key === 'LMB' || key === 'MMB' || key === 'Wheel ↑' || key === 'Wheel ↓';
            const isMouseWarn = key === 'RMB';
            return <span key={`${key}-${idx}`} className="inline-flex shrink-0 items-center gap-0.5">
              {idx > 0 && <span className="text-[10px] text-muted-foreground">+</span>}
              <kbd className={cn(
                'inline-flex h-[18px] min-w-[20px] items-center justify-center rounded border px-1 font-mono text-[10px] font-semibold leading-none text-foreground shadow-[0_1px_0_0_var(--border)]',
                isMouseAccent ? 'border-success/50 bg-success/10' : isMouseWarn ? 'border-warning/60 bg-warning/10' : isMod ? 'border-foreground/30 bg-card' : 'border-border bg-background',
              )}>{key}</kbd>
            </span>;
          })}
        </span>
      ) : (
        <span className="truncate text-[11px] text-muted-foreground">{mouse && !keylog ? copy.waitingMouse : copy.waitingKey}</span>
      )}
    </span>}
    {laser && <span className={cn(
      'inline-flex h-6 shrink-0 items-center gap-1 rounded px-1.5 text-[11px] font-medium transition-colors',
      laserActive ? 'bg-destructive/15 text-destructive' : 'bg-muted/70 text-muted-foreground',
    )}>
      <Sparkles className={cn('size-3 shrink-0', laserActive && 'animate-pulse text-destructive')} strokeWidth={1.75} />
      <span>{laserActive ? copy.laserActive : copy.laserIdle}</span>
    </span>}
    <span className="font-mono">{formatTime(progress.elapsed_ms)}</span><span className="text-muted-foreground">·</span><span className="min-w-0 flex-1 truncate font-mono text-muted-foreground">{formatBytes(progress.bytes, lang)}</span>
    <Button variant="ghost" className="h-7 px-1.5" disabled={pending} onClick={() => end('stop')}><Square strokeWidth={1.75} />{copy.stop}</Button>
    <Button variant="ghost" className="h-7 px-1.5" disabled={pending} onClick={() => end('cancel')}><X strokeWidth={1.75} />{copy.cancel}</Button>
  </main>;
}

function Toast() {
  const [info, setInfo] = useState<ToastInfo>();
  const [fading, setFading] = useState(false);
  const [fadeMs, setFadeMs] = useState(5000);
  const [copiedKeys, setCopiedKeys] = useState(false);
  const fadeTimer = useRef<number | undefined>(undefined);
  const dismissTimer = useRef<number | undefined>(undefined);

  function clearTimers() {
    window.clearTimeout(fadeTimer.current);
    window.clearTimeout(dismissTimer.current);
  }

  function scheduleTimers(holdMs: number, fadeDurationMs: number) {
    clearTimers();
    setFading(false);
    setFadeMs(fadeDurationMs);
    fadeTimer.current = window.setTimeout(() => setFading(true), holdMs);
    dismissTimer.current = window.setTimeout(() => { void invoke('toast_dismiss'); }, holdMs + fadeDurationMs);
  }

  useEffect(() => {
    let active = true;
    void invoke<ToastInfo>('toast_context').then(data => {
      if (!active) return;
      setInfo(data);
      requestAnimationFrame(() => requestAnimationFrame(() => {
        if (!active) return;
        void invoke('toast_ready');
        scheduleTimers(5000, 5000);
      }));
    }).catch(() => { void invoke('toast_dismiss'); });
    return () => { active = false; clearTimers(); };
  }, []);

  if (!info) return null;
  const copy = t(info.language ?? 'en');
  const hasActions = info.has_keystrokes || info.has_mouse_events;
  const CopyActionIcon = info.has_mouse_events && !info.has_keystrokes ? Mouse : Keyboard;
  return <main
    onPointerEnter={() => { clearTimers(); setFading(false); }}
    onPointerLeave={() => scheduleTimers(2000, 3000)}
    style={{ opacity: fading ? 0 : 1, transition: `opacity ${fadeMs}ms linear` }}
    className="flex h-10 w-full items-center gap-1.5 rounded-lg border border-border bg-card px-2.5 text-xs text-foreground shadow-md">
    <span className="size-2 shrink-0 rounded-full bg-success" aria-hidden="true" />
    <span className="min-w-0 flex-1 truncate">
      {info.auto_copied ? (info.copied_with_events ? copy.copiedVideoEvents : copy.copied) : copy.done} · <span className="font-mono">{formatTime(info.duration_ms)}</span> · <span className="font-mono">{formatBytes(info.size_bytes, info.language ?? 'en')}</span>
      {info.has_keystrokes && <span className="text-muted-foreground">{copy.keysShort(info.keystroke_count)}</span>}
      {info.has_mouse_events && <span className="text-muted-foreground">{copy.mouseShort(info.mouse_event_count)}</span>}
    </span>
    {hasActions && <Button variant="ghost" className="h-7 px-1.5" onClick={() => {
      void invoke('toast_copy_keys', { clipId: info.clip_id }).then(() => setCopiedKeys(true));
    }}>{copiedKeys ? <Check className="text-success" strokeWidth={1.75} /> : <CopyActionIcon strokeWidth={1.75} />}{copiedKeys ? copy.copied : (info.has_mouse_events ? copy.eventsBtn : copy.keysBtn)}</Button>}
    <Button variant="ghost" className="h-7 px-1.5" onClick={() => { clearTimers(); void invoke('toast_annotate', { clipId: info.clip_id }); }}><Pencil strokeWidth={1.75} />{copy.annotateBtn}</Button>
    <Button variant="primary" className="h-7 px-2" onClick={() => { clearTimers(); void invoke('toast_save', { clipId: info.clip_id }); }}><FolderDown strokeWidth={1.75} />{copy.saveBtn}</Button>
    <Button variant="icon" className="size-7" aria-label={copy.close} onClick={() => { clearTimers(); void invoke('toast_dismiss'); }}><X strokeWidth={1.75} /></Button>
  </main>;
}

if (window.matchMedia('(prefers-color-scheme: dark)').matches) document.documentElement.classList.add('dark');
createRoot(document.getElementById('root')!).render(<Tooltip.Provider delayDuration={350}>{nativeWindow.label === 'hud' ? <Hud /> : nativeWindow.label === 'toast' ? <Toast /> : nativeWindow.label === 'annotator' ? <Annotator /> : <Selection />}</Tooltip.Provider>);
