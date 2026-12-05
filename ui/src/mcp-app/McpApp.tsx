import { App, applyDocumentTheme, applyHostStyleVariables, type McpUiHostContext } from '@modelcontextprotocol/ext-apps/app-with-deps';
import { Check, Copy, Film, FolderDown, Keyboard, Link2, Pencil, Scan, Square, Trash2, X } from 'lucide-react';
import { useEffect, useRef, useState } from 'react';
import { createRoot } from 'react-dom/client';
import { Button } from '../components/ui/button';
import { presetLabel, t } from '../lib/i18n';
import { type AppState, type Clip, type Language } from '../lib/types';
import { cn, formatBytes, formatTime } from '../lib/utils';
import '../index.css';

const app = new App({ name: 'Visual Cue', version: '0.1.0' });

function syncTheme(context?: Partial<McpUiHostContext>) {
  if (context?.theme) {
    applyDocumentTheme(context.theme);
    document.documentElement.classList.toggle('dark', context.theme === 'dark');
  }
  if (context?.styles?.variables) applyHostStyleVariables(context.styles.variables);
}

function isState(value: unknown): value is AppState {
  return !!value && typeof value === 'object' && 'online' in value && 'clips' in value && 'settings' in value;
}

function McpApp() {
  const [state, setState] = useState<AppState>();
  const [connected, setConnected] = useState(false);
  const [canAttach, setCanAttach] = useState(false);
  const [busy, setBusy] = useState(false);
  const [copied, setCopied] = useState('');
  const [attached, setAttached] = useState('');
  const [error, setError] = useState('');
  const request = useRef(false);
  const updated = useRef(false);
  const copyTimer = useRef<number | undefined>(undefined);
  const dialogUntil = useRef(0);
  const lang: Language = state?.settings.language ?? 'en';
  const langRef = useRef<Language>('en');
  langRef.current = lang;
  const copyText = t(lang);

  async function callTool(name: string, args: Record<string, unknown> = {}) {
    const result = await app.callServerTool({ name, arguments: args });
    if (result.isError) {
      const message = result.content.find(item => item.type === 'text');
      throw new Error(message?.text ?? t(langRef.current).opErr);
    }
    if (isState(result.structuredContent)) { updated.current = true; setState(result.structuredContent); }
    return result;
  }

  async function refresh() {
    if (request.current || document.hidden || dialogUntil.current > Date.now()) return;
    request.current = true;
    try { await callTool('app_get_state'); }
    catch { setError(t(langRef.current).readStateErr); }
    finally { request.current = false; }
  }

  useEffect(() => {
    let fallback: number | undefined;
    let poll: number | undefined;
    let alive = true;
    app.ontoolinput = () => { setError(''); };
    app.ontoolresult = result => {
      if (isState(result.structuredContent)) { updated.current = true; setState(result.structuredContent); }
    };
    app.onhostcontextchanged = syncTheme;
    void app.connect().then(() => {
      if (!alive) return;
      setConnected(true);
      setCanAttach(!!app.getHostCapabilities()?.updateModelContext);
      syncTheme(app.getHostContext());
      fallback = window.setTimeout(() => { if (!updated.current) void refresh(); }, 300);
      poll = window.setInterval(() => { void refresh(); }, 4000);
    }).catch(() => { if (alive) setError(t(langRef.current).hostErr); });
    return () => { alive = false; window.clearTimeout(fallback); window.clearTimeout(copyTimer.current); window.clearInterval(poll); };
  }, []);

  async function action(operation: () => Promise<void>) {
    if (request.current) return;
    request.current = true;
    setBusy(true);
    setError('');
    try { await operation(); }
    catch (error) { setError(error instanceof Error ? error.message : copyText.opErr); }
    finally { request.current = false; setBusy(false); }
  }

  function copy(clip: Clip, mode: 'file' | 'keystrokes' = 'file') {
    void action(async () => {
      await callTool('app_copy_clip', { clip_id: clip.clip_id, mode });
      setCopied(`${clip.clip_id}:${mode}`);
      window.clearTimeout(copyTimer.current);
      copyTimer.current = window.setTimeout(() => setCopied(''), 1500);
    });
  }

  function attach(clip: Clip) {
    void action(async () => {
      await callTool('app_get_state', { clip_id: clip.clip_id });
      const eventsLine = clip.events_path ? `\nInteraction events JSON (relative to recording region): ${clip.events_path}` : '';
      const keyBlock = clip.keystrokes_summary ? `\nInteraction timeline:\n${clip.keystrokes_summary}` : '';
      await app.updateModelContext({ content: [{ type: 'text', text: `Recording MP4: ${clip.mp4_path}${eventsLine}\nCall read_file on the MP4 video (and events JSON if attached).${keyBlock}` }] });
      setAttached(clip.clip_id);
    });
  }

  function toggleLanguage() {
    const next: Language = lang === 'en' ? 'zh' : 'en';
    void action(async () => {
      await callTool('app_set_language', { language: next });
    });
  }

  const online = state?.online ?? false;
  const isRecording = state?.status?.state === 'Recording';
  const recent = state?.clips ?? [];
  const config = state?.encoding;
  const status = !state ? copyText.statusConnecting : isRecording ? copyText.statusRecording : online ? copyText.statusOnline : copyText.statusOffline;
  const blocked = !connected || busy;

  return <main className="mx-auto max-w-[1360px] space-y-4 p-3 sm:p-4 lg:p-6">
    <header className="flex min-h-8 flex-wrap items-center gap-2">
      <h1 className="mr-auto font-display text-base font-semibold tracking-tight">Visual Cue</h1>
      <span className="inline-flex items-center gap-1.5 text-xs text-muted-foreground" role="status"><span className={cn('size-2 rounded-full', online ? 'bg-success' : 'bg-warning')} />{status}</span>
      <Button variant="ghost" className="h-7 px-2 font-mono text-[11px] font-semibold" disabled={blocked} aria-label={copyText.langAria} title={copyText.langTip} onClick={toggleLanguage}>{copyText.langBadge}</Button>
      {isRecording ? <>
        <Button disabled={blocked} onClick={() => void action(async () => { await callTool('app_stop_or_cancel', { action: 'stop' }); })}><Square strokeWidth={1.75} />{copyText.stop}</Button>
        <Button disabled={blocked} onClick={() => void action(async () => { await callTool('app_stop_or_cancel', { action: 'cancel' }); })}><X strokeWidth={1.75} />{copyText.cancel}</Button>
      </> : <Button variant="primary" disabled={blocked} onClick={() => void action(async () => { await callTool('wake_clipper_overlay'); await callTool('app_get_state'); })}><Scan strokeWidth={1.75} />{copyText.wakeBtn}</Button>}
    </header>
    {(error || state?.status?.error) && <p role="alert" className="rounded-md border border-border bg-card px-3 py-2 text-xs text-destructive">{error || state?.status?.error}</p>}
    <dl className="grid grid-cols-3 divide-x divide-border rounded-lg border border-border bg-card">
      <div className="min-w-0 px-2.5 py-2.5 sm:px-3.5"><dt className="text-xs text-muted-foreground">{copyText.kpiPreset}</dt><dd className="mt-1 font-display text-lg font-semibold leading-6">{presetLabel(state?.settings.preset ?? 'ultra_lite', lang)}</dd></div>
      <div className="min-w-0 px-2.5 py-2.5 sm:px-3.5"><dt className="text-xs text-muted-foreground">{copyText.kpiLatest}</dt><dd className="mt-1 font-display text-lg font-semibold leading-6">{recent[0] ? formatTime(recent[0].duration_ms) : '—'}</dd></div>
      <div className="min-w-0 px-2.5 py-2.5 sm:px-3.5"><dt className="flex flex-wrap items-center justify-between gap-1 text-xs text-muted-foreground">{copyText.kpiCache}
        <Button className="h-5 gap-1 px-1.5 text-muted-foreground" variant="ghost" disabled={blocked || !online} onClick={() => void action(async () => { await callTool('app_purge_expired'); await callTool('app_get_state'); })}><Trash2 strokeWidth={1.75} />{copyText.purgeBtn}</Button>
      </dt><dd className="mt-1 font-display text-lg font-semibold leading-6">{formatBytes(state?.cache_bytes ?? 0)} <span className="font-sans text-xs font-normal text-muted-foreground">{copyText.clipsCount(state?.cache_count ?? 0)}</span></dd></div>
    </dl>
    <section aria-label={copyText.configAria} className="rounded-lg border border-border bg-card p-3.5">
      <dl className="flex flex-wrap gap-x-4 gap-y-1 text-xs">
        <div className="inline-flex gap-1.5"><dt className="text-muted-foreground">{copyText.hotkey}</dt><dd className="font-mono">{state?.settings.hotkey ?? 'Ctrl+Shift+Y'}</dd></div>
        <div className="inline-flex gap-1.5"><dt className="text-muted-foreground">{copyText.frameRate}</dt><dd>{config?.fps ?? 2} {copyText.fpsUnit}</dd></div>
        <div className="inline-flex gap-1.5"><dt className="text-muted-foreground">{copyText.quality}</dt><dd>{config?.crf ?? 30}</dd></div>
        <div className="inline-flex gap-1.5"><dt className="text-muted-foreground">{config && !config.max_edge ? copyText.scaleLabel : copyText.maxEdge}</dt><dd>{config && !config.max_edge ? `${config.scale_percent}%` : `${config?.max_edge ?? 1280} ${copyText.pxUnit}`}</dd></div>
        <div className="inline-flex gap-1.5"><dt className="text-muted-foreground">{copyText.maxBitrate}</dt><dd>{config?.max_bitrate_kbps ? `${config.max_bitrate_kbps} kbps` : copyText.auto}</dd></div>
        <div className="inline-flex gap-1.5"><dt className="text-muted-foreground">{copyText.mic}</dt><dd>{state?.settings.mic_enabled ? copyText.on : copyText.off}</dd></div>
        <div className="inline-flex gap-1.5"><dt className="text-muted-foreground">{copyText.keyRecord}</dt><dd>{state?.settings.keylog_enabled ? copyText.on : copyText.off}</dd></div>
        <div className="inline-flex gap-1.5"><dt className="text-muted-foreground">{copyText.mouseRecord}</dt><dd>{state?.settings.mouselog_enabled ? copyText.on : copyText.off}</dd></div>
      </dl>
      <p className="mt-2 text-xs leading-5 text-muted-foreground">{copyText.privacyNote}</p>
    </section>
    <section className="overflow-hidden rounded-lg border border-border bg-card" aria-labelledby="recent-label">
      <h2 id="recent-label" className="border-b border-border px-3.5 py-2 text-sm font-semibold">{copyText.recentTitle}</h2>
      <ul className="divide-y divide-border">
        {recent.length === 0 && <li className="flex min-h-20 items-center gap-3 px-3.5 text-xs text-muted-foreground"><span className="grid size-9 place-items-center rounded-md bg-muted"><Film className="size-4" strokeWidth={1.75} /></span>{copyText.noClips}</li>}
        {recent.map(clip => <li key={clip.clip_id} className="grid grid-cols-[56px_minmax(0,1fr)] items-center gap-x-3 gap-y-2 px-3.5 py-2 min-[650px]:grid-cols-[56px_minmax(0,1fr)_auto]">
          {clip.poster ? <img src={clip.poster} alt="" className="aspect-video w-14 rounded border border-border bg-muted object-cover" /> : <span className="grid aspect-video w-14 place-items-center rounded border border-border bg-muted text-muted-foreground"><Film className="size-4" strokeWidth={1.75} /></span>}
          <div className="min-w-0"><p className="text-xs font-medium">{new Date(clip.created_at_ms).toLocaleString(lang === 'zh' ? 'zh-CN' : 'en-US', { hour12: false })}</p>
            <p className="text-xs text-muted-foreground">{formatTime(clip.duration_ms)} · {clip.width} × {clip.height} · {clip.fps} {copyText.fpsUnit} · {formatBytes(clip.size_bytes)}{clip.has_audio && copyText.hasAudio}{clip.has_keystrokes && copyText.clipKeys(clip.keystroke_count ?? 0)}{clip.has_mouse_events && copyText.clipMouse(clip.mouse_event_count ?? 0)}{(clip.annotation_count ?? 0) > 0 && copyText.clipAnnotations(clip.annotation_count ?? 0)}</p></div>
          <div className="col-start-2 flex flex-wrap gap-1 min-[650px]:col-start-auto">
            <Button className="h-7" disabled={blocked || !online} onClick={() => copy(clip, 'file')}>{copied === `${clip.clip_id}:file` ? <Check className="text-success" strokeWidth={1.75} /> : <Copy strokeWidth={1.75} />}{copied === `${clip.clip_id}:file` ? copyText.copied : copyText.copyFile}</Button>
            {(clip.has_keystrokes || clip.has_mouse_events) && <Button className="h-7" disabled={blocked || !online} onClick={() => copy(clip, 'keystrokes')}>{copied === `${clip.clip_id}:keystrokes` ? <Check className="text-success" strokeWidth={1.75} /> : <Keyboard strokeWidth={1.75} />}{copied === `${clip.clip_id}:keystrokes` ? copyText.copied : (clip.has_mouse_events ? copyText.copyEvents : copyText.copyKeys)}</Button>}
            <Button className="h-7" disabled={blocked || !online} onClick={() => void action(async () => { await callTool('app_open_annotator', { clip_id: clip.clip_id }); })}><Pencil strokeWidth={1.75} />{copyText.annotateBtn}</Button>
            {canAttach && <Button className="h-7" disabled={blocked || clip.expires_at_ms <= Date.now()} onClick={() => attach(clip)}>{attached === clip.clip_id ? <Check className="text-success" strokeWidth={1.75} /> : <Link2 strokeWidth={1.75} />}{attached === clip.clip_id ? copyText.attached : copyText.attach}</Button>}
            <Button className="h-7" disabled={blocked || !online} onClick={() => void action(async () => { await callTool('app_save_clip_dialog', { clip_id: clip.clip_id }); dialogUntil.current = Date.now() + 4000; })}><FolderDown strokeWidth={1.75} />{copyText.saveBtn}</Button>
          </div>
        </li>)}
      </ul>
    </section>
  </main>;
}

createRoot(document.getElementById('root')!).render(<McpApp />);
