export const presets = [
  { id: 'ultra_lite', label: 'Lite 2f' },
  { id: 'interactive', label: 'Smooth 5f' },
  { id: 'custom', label: 'Custom' },
] as const;

export type Preset = (typeof presets)[number]['id'];
export type Language = 'en' | 'zh';
export type Rect = { x: number; y: number; width: number; height: number; monitor_id: string };
export type Monitor = { id: string; x: number; y: number; width: number; height: number; scale_factor: number };
export type Device = { id: string; name: string };
export type CustomSettings = {
  width: number; height: number; scale_percent: number; fps: number; max_bitrate_kbps: number | null; crf: number;
};
export type Settings = {
  preset: Preset; custom: CustomSettings; mic_enabled: boolean; mic_device: string | null;
  keylog_enabled: boolean; mouselog_enabled: boolean; language: Language;
  save_enabled: boolean; save_target_path: string | null; hotkey: string;
  auto_copy_clipboard: boolean; max_duration_sec: number; last_region: Rect | null;
};
export type AnnotationTool = 'laser' | 'rect' | 'arrow';
export type AnnotationPoint = { t_ms: number; x: number; y: number; x_norm: number; y_norm: number };
export type AnnotationBbox = {
  x: number; y: number; width: number; height: number;
  x_norm: number; y_norm: number; w_norm: number; h_norm: number;
};
export type Annotation = {
  id: number; tool: AnnotationTool; color: string; t_start_ms: number; t_end_ms: number;
  points: AnnotationPoint[]; bbox?: AnnotationBbox; note?: string;
  before_video_start?: boolean; after_video_end?: boolean;
};
export type AnnotatorContext = {
  clip_id: string; width: number; height: number; region_height?: number; banner_height_px?: number;
  duration_ms: number; fps: number;
  language: Language; existing_count?: number; annotations: Annotation[];
};
export type Progress = { elapsed_ms: number; bytes: number; frames: number };
export type Clip = {
  clip_id: string; mp4_path: string; events_path?: string; created_at_ms: number; duration_ms: number;
  width: number; height: number; region_height?: number; banner_height_px?: number;
  fps: number; size_bytes: number; has_audio: boolean;
  has_keystrokes?: boolean; keystroke_count?: number; has_mouse_events?: boolean; mouse_event_count?: number;
  annotation_count?: number; keystrokes_summary?: string;
  expires_at_ms: number; poster?: string;
};
export type AppState = {
  online: boolean; status: { state: 'Idle' | 'Selecting' | 'Recording'; error?: string } | null;
  settings: Settings; cache_count: number; cache_bytes: number; clips: Clip[];
  encoding: { fps: number; crf: number; max_edge: number | null; scale_percent: number; max_bitrate_kbps: number | null };
};
