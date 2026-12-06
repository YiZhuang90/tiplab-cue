import { invoke } from '@tauri-apps/api/core';
import { ArrowUpRight, Check, ChevronLeft, ChevronRight, Pause, Play, Sparkles, Square, Trash2, Undo2, X } from 'lucide-react';
import { useEffect, useRef, useState, type PointerEvent } from 'react';
import { Button } from '../components/ui/button';
import { Tip } from '../components/ui/controls';
import { t } from '../lib/i18n';
import type { Annotation, AnnotationPoint, AnnotationTool, AnnotatorContext, Language } from '../lib/types';
import { cn, formatTime } from '../lib/utils';

const COLORS = ['#ef4444', '#f59e0b', '#22c55e', '#38bdf8'] as const;
const SPEEDS = [0.25, 0.5, 1, 2] as const;

const clamp = (v: number, min: number, max: number) => Math.min(Math.max(v, min), Math.max(min, max));

function drawBadge(ctx: CanvasRenderingContext2D, id: number, x: number, y: number, color: string, w: number, h: number) {
  const badgeW = id >= 10 ? 30 : 24;
  const badgeH = 18;
  const bx = clamp(x, 2, w - badgeW - 2);
  const by = clamp(y, 2, h - badgeH - 2);
  ctx.save();
  ctx.fillStyle = color;
  ctx.strokeStyle = '#09090b';
  ctx.lineWidth = 1;
  ctx.beginPath();
  ctx.roundRect(bx, by, badgeW, badgeH, 4);
  ctx.fill();
  ctx.stroke();
  ctx.fillStyle = '#fafafa';
  ctx.font = 'bold 12px "Microsoft YaHei UI", sans-serif';
  ctx.textAlign = 'center';
  ctx.textBaseline = 'middle';
  ctx.fillText(`#${id}`, bx + badgeW / 2, by + badgeH / 2 + 0.5);
  ctx.restore();
}

function drawAnnotation(ctx: CanvasRenderingContext2D, ann: Annotation, curMs: number, stageW: number, stageH: number, isDraft: boolean) {
  if (ann.tool === 'laser') {
    const pts = ann.points;
    if (!pts.length) return;
    if (pts.length === 1) {
      const p = pts[0];
      const age = curMs - p.t_ms;
      if (!isDraft && (age < -60 || age > 1250)) return;
      const fade = isDraft ? 1 : age <= 450 ? 1 : age <= 900 ? 0.58 : 0.25;
      ctx.save();
      ctx.globalAlpha = 0.45 * fade;
      ctx.fillStyle = ann.color;
      ctx.beginPath();
      ctx.arc(p.x, p.y, 4.5, 0, Math.PI * 2);
      ctx.fill();
      ctx.globalAlpha = 0.92 * fade;
      ctx.fillStyle = '#fafafa';
      ctx.beginPath();
      ctx.arc(p.x, p.y, 2, 0, Math.PI * 2);
      ctx.fill();
      ctx.restore();
      return;
    }
    for (let i = 0; i < pts.length - 1; i++) {
      const p1 = pts[i];
      const p2 = pts[i + 1];
      const age = curMs - p1.t_ms;
      if (!isDraft && (age < -60 || age > 1250)) continue;
      const fade = isDraft ? 1 : age <= 450 ? 1 : age <= 900 ? 0.58 : 0.25;
      ctx.save();
      ctx.lineCap = 'round';
      ctx.lineJoin = 'round';
      ctx.globalAlpha = 0.45 * fade;
      ctx.strokeStyle = ann.color;
      ctx.lineWidth = 9;
      ctx.beginPath();
      ctx.moveTo(p1.x, p1.y);
      ctx.lineTo(p2.x, p2.y);
      ctx.stroke();
      ctx.globalAlpha = 0.92 * fade;
      ctx.strokeStyle = '#fafafa';
      ctx.lineWidth = 3.5;
      ctx.beginPath();
      ctx.moveTo(p1.x, p1.y);
      ctx.lineTo(p2.x, p2.y);
      ctx.stroke();
      ctx.restore();
    }
    return;
  }

  if (!isDraft && (curMs < ann.t_start_ms || curMs > ann.t_end_ms)) return;

  if (ann.tool === 'rect') {
    const b = ann.bbox;
    if (!b || b.width < 4 || b.height < 4) return;
    ctx.save();
    ctx.strokeStyle = ann.color;
    ctx.lineWidth = 3;
    ctx.beginPath();
    ctx.roundRect(b.x, b.y, b.width, b.height, 6);
    ctx.stroke();
    ctx.restore();
    drawBadge(ctx, ann.id, b.x, b.y - 20, ann.color, stageW, stageH);
    return;
  }

  if (ann.tool === 'arrow' && ann.points.length >= 2) {
    const p0 = ann.points[0];
    const p1 = ann.points[ann.points.length - 1];
    const dx = p1.x - p0.x;
    const dy = p1.y - p0.y;
    const len = Math.hypot(dx, dy);
    if (len < 4) return;
    const ux = dx / len;
    const uy = dy / len;
    const px = -uy;
    const py = ux;
    const headLen = clamp(len * 0.28, 14, 24);
    const headHalf = 8.5;
    const sx2 = p1.x - ux * headLen * 0.7;
    const sy2 = p1.y - uy * headLen * 0.7;
    ctx.save();
    ctx.strokeStyle = ann.color;
    ctx.fillStyle = ann.color;
    ctx.lineWidth = 4;
    ctx.lineCap = 'round';
    ctx.beginPath();
    ctx.moveTo(p0.x, p0.y);
    ctx.lineTo(sx2, sy2);
    ctx.stroke();
    const bx = p1.x - ux * headLen;
    const by = p1.y - uy * headLen;
    ctx.beginPath();
    ctx.moveTo(p1.x, p1.y);
    ctx.lineTo(bx + px * headHalf, by + py * headHalf);
    ctx.lineTo(bx - px * headHalf, by - py * headHalf);
    ctx.closePath();
    ctx.fill();
    ctx.restore();
    drawBadge(ctx, ann.id, p0.x - 10, p0.y - 22, ann.color, stageW, stageH);
  }
}

export function Annotator() {
  const params = new URLSearchParams(window.location.search);
  const clipId = params.get('clip_id') ?? '';
  const [ctx, setCtx] = useState<AnnotatorContext>();
  const [videoUrl, setVideoUrl] = useState('');
  const [tool, setTool] = useState<AnnotationTool>('laser');
  const [color, setColor] = useState<string>(COLORS[0]);
  const [speed, setSpeed] = useState<number>(1);
  const [playing, setPlaying] = useState(false);
  const [nowMs, setNowMs] = useState(0);
  const [durationMs, setDurationMs] = useState(0);
  const [annotations, setAnnotations] = useState<Annotation[]>([]);
  const [stageSize, setStageSize] = useState({ w: 640, h: 360 });
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState('');

  const stageWrapRef = useRef<HTMLDivElement>(null);
  const videoRef = useRef<HTMLVideoElement>(null);
  const canvasRef = useRef<HTMLCanvasElement>(null);
  const draftRef = useRef<Annotation | undefined>(undefined);
  const annRef = useRef<Annotation[]>([]);
  annRef.current = annotations;

  useEffect(() => {
    if (!clipId) return;
    let active = true;
    let objectUrl = '';
    void Promise.all([
      invoke<AnnotatorContext>('annotator_context', { clipId }),
      invoke<ArrayBuffer | number[]>('annotator_video', { clipId }),
    ]).then(([meta, raw]) => {
      if (!active) return;
      const bytes = raw instanceof ArrayBuffer ? new Uint8Array(raw) : new Uint8Array(raw);
      objectUrl = URL.createObjectURL(new Blob([bytes], { type: 'video/mp4' }));
      setCtx(meta);
      setDurationMs(meta.duration_ms);
      setVideoUrl(objectUrl);
    }).catch(err => { if (active) setError(String(err)); });
    return () => {
      active = false;
      if (objectUrl) URL.revokeObjectURL(objectUrl);
    };
  }, [clipId]);

  useEffect(() => {
    const el = stageWrapRef.current;
    if (!el || !ctx) return;
    const fit = () => {
      const cw = Math.max(160, el.clientWidth - 20);
      const ch = Math.max(120, el.clientHeight - 20);
      const scale = Math.min(cw / ctx.width, ch / ctx.height);
      setStageSize({
        w: Math.max(160, Math.round(ctx.width * scale)),
        h: Math.max(90, Math.round(ctx.height * scale)),
      });
    };
    fit();
    const observer = new ResizeObserver(fit);
    observer.observe(el);
    return () => observer.disconnect();
  }, [ctx]);

  useEffect(() => {
    if (videoRef.current) videoRef.current.playbackRate = speed;
  }, [speed, videoUrl]);

  useEffect(() => {
    let raf = 0;
    const render = () => {
      const canvas = canvasRef.current;
      const video = videoRef.current;
      if (canvas && ctx) {
        const g = canvas.getContext('2d');
        const curMs = video ? Math.round(video.currentTime * 1000) : nowMs;
        if (g) {
          g.clearRect(0, 0, ctx.width, ctx.height);
          for (const ann of annRef.current) drawAnnotation(g, ann, curMs, ctx.width, ctx.height, false);
          if (draftRef.current) drawAnnotation(g, draftRef.current, curMs, ctx.width, ctx.height, true);
        }
      }
      raf = requestAnimationFrame(render);
    };
    raf = requestAnimationFrame(render);
    return () => cancelAnimationFrame(raf);
  }, [ctx, nowMs]);

  function togglePlay() {
    const v = videoRef.current;
    if (!v) return;
    if (v.paused) {
      if (v.ended) v.currentTime = 0;
      void v.play();
    } else {
      v.pause();
    }
  }

  function stepFrame(dir: -1 | 1) {
    const v = videoRef.current;
    if (!v || !ctx) return;
    v.pause();
    const delta = 1 / Math.max(ctx.fps, 10);
    v.currentTime = clamp(v.currentTime + dir * delta, 0, (v.duration || durationMs / 1000));
    setNowMs(Math.round(v.currentTime * 1000));
  }

  useEffect(() => {
    const onKey = (e: KeyboardEvent) => {
      if (busy) return;
      if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === 'z') {
        e.preventDefault();
        setAnnotations(prev => prev.slice(0, -1));
      } else if (e.key === ' ') {
        e.preventDefault();
        togglePlay();
      } else if (e.key === 'ArrowLeft') {
        e.preventDefault();
        stepFrame(-1);
      } else if (e.key === 'ArrowRight') {
        e.preventDefault();
        stepFrame(1);
      } else if (e.key === 'Escape') {
        void invoke('annotator_close');
      }
    };
    window.addEventListener('keydown', onKey);
    return () => window.removeEventListener('keydown', onKey);
  });

  function mapPoint(e: PointerEvent<HTMLCanvasElement>): AnnotationPoint | undefined {
    const canvas = canvasRef.current;
    if (!canvas || !ctx) return undefined;
    const rect = canvas.getBoundingClientRect();
    const regionH = ctx.region_height || ctx.height;
    const x = Math.round(clamp((e.clientX - rect.left) / Math.max(1, rect.width), 0, 1) * ctx.width);
    const y = Math.round(clamp((e.clientY - rect.top) / Math.max(1, rect.height), 0, 1) * ctx.height);
    const t_ms = videoRef.current ? Math.round(videoRef.current.currentTime * 1000) : nowMs;
    return {
      t_ms,
      x,
      y,
      x_norm: Math.round((x / ctx.width) * 10000) / 10000,
      y_norm: Math.round((y / regionH) * 10000) / 10000,
    };
  }

  function pointerDown(e: PointerEvent<HTMLCanvasElement>) {
    if (e.button !== 0 || busy || !ctx) return;
    const pt = mapPoint(e);
    if (!pt) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    const nextId = (ctx.existing_count ?? 0) + annotations.length + 1;
    draftRef.current = {
      id: nextId,
      tool,
      color,
      t_start_ms: pt.t_ms,
      t_end_ms: Math.min(durationMs || ctx.duration_ms, pt.t_ms + (tool === 'laser' ? 1250 : 2000)),
      points: [pt],
    };
  }

  function pointerMove(e: PointerEvent<HTMLCanvasElement>) {
    const draft = draftRef.current;
    if (!draft || !ctx) return;
    const pt = mapPoint(e);
    if (!pt) return;
    if (draft.tool === 'laser') {
      const last = draft.points[draft.points.length - 1];
      if (Math.hypot(pt.x - last.x, pt.y - last.y) >= 4) {
        draft.points.push(pt);
        draft.t_end_ms = Math.min(durationMs || ctx.duration_ms, pt.t_ms + 1250);
      }
      return;
    }
    const start = draft.points[0];
    draft.points = [start, pt];
    if (draft.tool === 'rect') {
      const regionH = ctx.region_height || ctx.height;
      const rx = Math.min(start.x, pt.x);
      const ry = Math.min(start.y, pt.y);
      const rw = Math.abs(pt.x - start.x);
      const rh = Math.abs(pt.y - start.y);
      draft.bbox = {
        x: rx,
        y: ry,
        width: rw,
        height: rh,
        x_norm: Math.round((rx / ctx.width) * 10000) / 10000,
        y_norm: Math.round((ry / regionH) * 10000) / 10000,
        w_norm: Math.round((rw / ctx.width) * 10000) / 10000,
        h_norm: Math.round((rh / regionH) * 10000) / 10000,
      };
    }
  }

  function pointerUp() {
    const draft = draftRef.current;
    draftRef.current = undefined;
    if (!draft) return;
    if (draft.tool === 'rect' && (!draft.bbox || draft.bbox.width < 8 || draft.bbox.height < 8)) return;
    if (draft.tool === 'arrow' && (draft.points.length < 2 || Math.hypot(draft.points[1].x - draft.points[0].x, draft.points[1].y - draft.points[0].y) < 8)) return;
    setAnnotations(prev => [...prev, draft]);
  }

  async function apply() {
    if (!ctx || busy) return;
    if (annotations.length === 0) {
      await invoke('annotator_close');
      return;
    }
    setBusy(true);
    setError('');
    try {
      await invoke('annotator_apply', { clipId: ctx.clip_id, annotations });
    } catch (err) {
      setError(String(err));
      setBusy(false);
    }
  }

  const lang: Language = ctx?.language ?? 'en';
  const copy = t(lang);
  const totalMs = Math.max(durationMs, 1);

  return <main className="flex h-screen w-screen flex-col overflow-hidden bg-background text-foreground select-none">
    <header className="flex h-11 shrink-0 items-center gap-1.5 border-b border-border bg-card px-2.5 text-xs">
      <span className="font-display text-sm font-semibold tracking-tight">{copy.annTitle}</span>
      <div className="ml-2 inline-flex h-7 items-center rounded-md bg-muted p-0.5">
        {([
          ['laser', Sparkles, copy.toolLaser],
          ['rect', Square, copy.toolRect],
          ['arrow', ArrowUpRight, copy.toolArrow],
        ] as const).map(([id, Icon, label]) => (
          <Button key={id} variant="ghost" className={cn('h-6 px-2 text-xs', tool === id && 'bg-card text-foreground shadow-xs')} onClick={() => setTool(id)}>
            <Icon strokeWidth={1.75} />{label}
          </Button>
        ))}
      </div>
      <div className="inline-flex items-center gap-1 px-1">
        {COLORS.map(c => (
          <button key={c} type="button" aria-label={c} onClick={() => setColor(c)}
            className={cn('size-4 rounded-full border transition-transform', color === c ? 'scale-110 border-foreground ring-2 ring-ring' : 'border-border')}
            style={{ backgroundColor: c }} />
        ))}
      </div>
      <Tip text={`${copy.undo} (Ctrl+Z)`}><Button variant="icon" disabled={busy || !annotations.length} onClick={() => setAnnotations(prev => prev.slice(0, -1))}><Undo2 strokeWidth={1.75} /></Button></Tip>
      <Tip text={copy.clearAll}><Button variant="icon" disabled={busy || !annotations.length} onClick={() => setAnnotations([])}><Trash2 strokeWidth={1.75} /></Button></Tip>
      <span className="ml-auto font-mono text-xs text-muted-foreground tabular-nums">{copy.annCount(annotations.length)}</span>
      <Button variant="ghost" className="h-7" disabled={busy} onClick={() => { void invoke('annotator_close'); }}><X strokeWidth={1.75} />{copy.cancel}</Button>
      <Button variant="primary" className="h-7" disabled={busy} onClick={() => { void apply(); }}><Check strokeWidth={1.75} />{busy ? copy.burning : copy.applyCopy}</Button>
    </header>

    {error && <p role="alert" className="border-b border-border bg-card px-3 py-1.5 text-xs text-destructive">{error}</p>}

    <section ref={stageWrapRef} className="relative flex min-h-0 flex-1 items-center justify-center overflow-hidden bg-zinc-950">
      {videoUrl && ctx ? (
        <div className="relative overflow-hidden rounded-md border border-border bg-black shadow-lg" style={{ width: stageSize.w, height: stageSize.h }}>
          <video ref={videoRef} src={videoUrl} className="block size-full object-fill" playsInline
            onLoadedMetadata={() => {
              const v = videoRef.current;
              if (v && Number.isFinite(v.duration) && v.duration > 0) setDurationMs(Math.round(v.duration * 1000));
            }}
            onTimeUpdate={() => { if (videoRef.current) setNowMs(Math.round(videoRef.current.currentTime * 1000)); }}
            onPlay={() => setPlaying(true)}
            onPause={() => setPlaying(false)}
            onEnded={() => setPlaying(false)} />
          <canvas ref={canvasRef} width={ctx.width} height={ctx.height}
            className="absolute inset-0 size-full cursor-crosshair touch-none"
            onPointerDown={pointerDown} onPointerMove={pointerMove} onPointerUp={pointerUp} onPointerCancel={pointerUp} />
        </div>
      ) : (
        <span className="text-xs text-muted-foreground">{copy.annEmptyHint}</span>
      )}
    </section>

    <footer className="flex h-11 shrink-0 items-center gap-2 border-t border-border bg-card px-2.5 text-xs">
      <Tip text={`${copy.playPause} (Space)`}><Button variant="icon" onClick={togglePlay}>{playing ? <Pause strokeWidth={1.75} /> : <Play strokeWidth={1.75} />}</Button></Tip>
      <Tip text={`${copy.stepBack} (←)`}><Button variant="icon" onClick={() => stepFrame(-1)}><ChevronLeft strokeWidth={1.75} /></Button></Tip>
      <Tip text={`${copy.stepForward} (→)`}><Button variant="icon" onClick={() => stepFrame(1)}><ChevronRight strokeWidth={1.75} /></Button></Tip>

      <div className="relative flex flex-1 items-center">
        <input type="range" min={0} max={totalMs} step={10} value={Math.min(nowMs, totalMs)}
          onChange={e => {
            const ms = Number(e.target.value);
            if (videoRef.current) videoRef.current.currentTime = ms / 1000;
            setNowMs(ms);
          }}
          className="h-1.5 w-full cursor-pointer accent-emerald-500" />
        {annotations.map(ann => (
          <span key={ann.id} className="pointer-events-none absolute top-1/2 size-2 -translate-x-1/2 -translate-y-1/2 rounded-full border border-zinc-950"
            style={{ left: `${clamp((ann.t_start_ms / totalMs) * 100, 0, 100)}%`, backgroundColor: ann.color }} />
        ))}
      </div>

      <span className="font-mono text-xs text-muted-foreground tabular-nums">{formatTime(nowMs)} / {formatTime(totalMs)}</span>

      <div className="inline-flex h-7 items-center rounded-md bg-muted p-0.5" role="group" aria-label={copy.speedAria}>
        {SPEEDS.map(s => (
          <Button key={s} variant="ghost" className={cn('h-6 px-1.5 font-mono text-[11px]', speed === s && 'bg-card text-foreground shadow-xs')} onClick={() => setSpeed(s)}>
            {s}x
          </Button>
        ))}
      </div>
    </footer>
  </main>;
}
