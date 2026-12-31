'use client';

import { useEffect, useRef, useState } from 'react';
import { FRAME_PRESETS } from '@/lib/site/enquadreEngine';

function MaskIcon({
  name,
  size = 14,
  className = '',
}: {
  name: string;
  size?: number;
  className?: string;
}) {
  return (
    <span
      className={`app-ic ${className}`.trim()}
      aria-hidden="true"
      style={{
        width: size,
        height: size,
        WebkitMaskImage: `url(/app-icons/${name})`,
        maskImage: `url(/app-icons/${name})`,
      }}
    />
  );
}

/**
 * Tracks whether a showcase section is visible on screen and respects prefers-reduced-motion
 * so card micro-animations run only while visible and never burn CPU off-screen.
 */
function useShowcaseActive(ref: React.RefObject<HTMLDivElement | null>): boolean {
  const [active, setActive] = useState(false);

  useEffect(() => {
    if (typeof window === 'undefined') return;
    if (window.matchMedia('(prefers-reduced-motion: reduce)').matches) {
      setActive(false);
      return;
    }

    let inView = true;
    const sync = () => setActive(inView && !document.hidden);

    const el = ref.current;
    let observer: IntersectionObserver | null = null;
    if (el && typeof IntersectionObserver !== 'undefined') {
      observer = new IntersectionObserver(
        (entries) => {
          inView = entries.some((e) => e.isIntersecting);
          sync();
        },
        { threshold: 0.1 }
      );
      observer.observe(el);
    }

    sync();
    document.addEventListener('visibilitychange', sync);
    return () => {
      observer?.disconnect();
      document.removeEventListener('visibilitychange', sync);
    };
  }, [ref]);

  return active;
}

// Miniature cursor matching CaptureDemo's SVG pointer and crosshair shapes, positioned purely via transform.
function MiniCursor({
  xPct,
  yPct,
  kind = 'crosshair',
  clicking = false,
  visible = true,
}: {
  xPct: number;
  yPct: number;
  kind?: 'arrow' | 'crosshair';
  clicking?: boolean;
  visible?: boolean;
}) {
  return (
    <span
      className={`feat-mini-cursor${visible ? ' is-vis' : ''}${kind === 'crosshair' ? ' is-cross' : ''}${clicking ? ' is-click' : ''}`}
      aria-hidden="true"
      style={{ left: `${xPct}%`, top: `${yPct}%` }}
    >
      <svg className="feat-cur-cross" width="18" height="18" viewBox="0 0 24 24" fill="none">
        <line x1="12" y1="2" x2="12" y2="9" stroke="#131315" strokeWidth="3.6" strokeLinecap="round" />
        <line x1="12" y1="15" x2="12" y2="22" stroke="#131315" strokeWidth="3.6" strokeLinecap="round" />
        <line x1="2" y1="12" x2="9" y2="12" stroke="#131315" strokeWidth="3.6" strokeLinecap="round" />
        <line x1="15" y1="12" x2="22" y2="12" stroke="#131315" strokeWidth="3.6" strokeLinecap="round" />
        <line x1="12" y1="2" x2="12" y2="9" stroke="#fafafa" strokeWidth="1.7" strokeLinecap="round" />
        <line x1="12" y1="15" x2="12" y2="22" stroke="#fafafa" strokeWidth="1.7" strokeLinecap="round" />
        <line x1="2" y1="12" x2="9" y2="12" stroke="#fafafa" strokeWidth="1.7" strokeLinecap="round" />
        <line x1="15" y1="12" x2="22" y2="12" stroke="#fafafa" strokeWidth="1.7" strokeLinecap="round" />
        <circle cx="12" cy="12" r="1.7" fill="#e07a95" />
      </svg>
      <svg className="feat-cur-arrow" width="16" height="18" viewBox="0 0 22 24" fill="none">
        <path
          d="M4.2 3.6L4.2 19.8L8.5 15.8L11.5 22.2L14.1 21L11.1 14.7L17 14.5L4.2 3.6Z"
          fill="rgba(0, 0, 0, 0.45)"
        />
        <path
          d="M3 2L3 18.2L7.3 14.2L10.3 20.6L12.9 19.4L9.9 13.1L15.8 12.9L3 2Z"
          fill="#141417"
          stroke="#fafafa"
          strokeWidth="1.6"
          strokeLinejoin="round"
        />
      </svg>
      <span className="feat-cur-ripple" />
    </span>
  );
}

const SNAP_TARGETS = {
  pane: {
    x: 5.5,
    y: 26,
    w: 54,
    h: 54,
    label: '936 × 392',
    cx: 35,
    cy: 53,
    showBar: true,
    soft: false,
  },
  term: {
    x: 64,
    y: 17,
    w: 32,
    h: 64,
    label: '476 × 488',
    cx: 80,
    cy: 48,
    showBar: false,
    soft: true,
  },
  window: {
    x: 4,
    y: 13,
    w: 57,
    h: 71,
    label: '1008 × 712',
    cx: 17,
    cy: 20,
    showBar: false,
    soft: true,
  },
} as const;

const SNAP_ORDER = ['term', 'window', 'pane'] as const;
type SnapTargetId = (typeof SNAP_ORDER)[number];

type QuickTab = 'quick' | 'delay' | 'nudge';

const REDACT_MODES = ['pixelate', 'blur', 'black', 'spotlight'] as const;
type RedactMode = (typeof REDACT_MODES)[number];

const CROP_MODES = ['16:9', '1:1', 'rotate', 'flip'] as const;
type CropMode = (typeof CROP_MODES)[number];

const FEATURED_PRESET_INDICES = [4, 0, 2, 3, 6, 8] as const;

export function CaptureVisualGrid() {
  const gridRef = useRef<HTMLDivElement | null>(null);
  const visible = useShowcaseActive(gridRef);

  // Card 1: Interactive miniature Alloy desktop matching CaptureDemo's low-key window magnetism.
  const [snapTarget, setSnapTarget] = useState<SnapTargetId>('pane');
  const [snapPaused, setSnapPaused] = useState(false);
  const [snapInteractive, setSnapInteractive] = useState(false);

  // Card 2: Interactive 3-mode capture workflow studio (Quick copy, Delay 3s, 1 px nudge).
  const [quickTab, setQuickTab] = useState<QuickTab>('quick');
  const [quickPaused, setQuickPaused] = useState(false);
  const [quickStep, setQuickStep] = useState(2);
  const [nudgePos, setNudgePos] = useState({ x: 142, y: 88, w: 480, h: 220 });
  const [nudgeResize, setNudgeResize] = useState(false);
  const [activeKey, setActiveKey] = useState<'left' | 'up' | 'down' | 'right' | null>(null);

  useEffect(() => {
    if (!visible || snapPaused) return;
    const id = setInterval(() => {
      setSnapTarget((cur) => SNAP_ORDER[(SNAP_ORDER.indexOf(cur) + 1) % SNAP_ORDER.length]);
    }, 2200);
    return () => clearInterval(id);
  }, [visible, snapPaused]);

  useEffect(() => {
    if (!visible || quickPaused) return;
    if (quickTab === 'nudge') {
      const seq: Array<'right' | 'down' | 'left' | 'up'> = ['right', 'right', 'down', 'left', 'left', 'up'];
      let idx = 0;
      const id = setInterval(() => {
        const dir = seq[idx % seq.length];
        idx += 1;
        setActiveKey(dir);
        setNudgePos((p) => ({
          ...p,
          x: p.x + (dir === 'right' ? 1 : dir === 'left' ? -1 : 0),
          y: p.y + (dir === 'down' ? 1 : dir === 'up' ? -1 : 0),
        }));
      }, 900);
      return () => {
        clearInterval(id);
        setActiveKey(null);
      };
    }
    const id = setInterval(() => {
      setQuickStep((s) => (s + 1) % 4);
    }, 1000);
    return () => clearInterval(id);
  }, [visible, quickPaused, quickTab]);

  const applyNudge = (dir: 'left' | 'up' | 'down' | 'right') => {
    setQuickPaused(true);
    setActiveKey(dir);
    setNudgePos((p) => {
      if (nudgeResize) {
        return {
          ...p,
          w: Math.max(120, Math.min(640, p.w + (dir === 'right' ? 1 : dir === 'left' ? -1 : 0))),
          h: Math.max(80, Math.min(360, p.h + (dir === 'down' ? 1 : dir === 'up' ? -1 : 0))),
        };
      }
      return {
        ...p,
        x: Math.max(100, Math.min(240, p.x + (dir === 'right' ? 1 : dir === 'left' ? -1 : 0))),
        y: Math.max(60, Math.min(180, p.y + (dir === 'down' ? 1 : dir === 'up' ? -1 : 0))),
      };
    });
  };

  const snap = SNAP_TARGETS[snapTarget];
  const scrimClip = `polygon(evenodd, 0% 0%, 100% 0%, 100% 100%, 0% 100%, 0% 0%, ${snap.x}% ${snap.y}%, ${snap.x + snap.w}% ${snap.y}%, ${snap.x + snap.w}% ${snap.y + snap.h}%, ${snap.x}% ${snap.y + snap.h}%, ${snap.x}% ${snap.y}%)`;

  const delayCount = quickStep < 3 ? 3 - quickStep : 0;
  const quickDrawn = quickStep >= 1;
  const quickCopied = quickStep >= 2;

  const nudgeDx = nudgePos.x - 142;
  const nudgeDy = nudgePos.y - 88;
  const nudgeDw = nudgePos.w - 480;
  const nudgeDh = nudgePos.h - 220;

  return (
    <div ref={gridRef} className="feat-grid">
      {/* Card 1: Window & region snapping (miniature Alloy desktop matching CaptureDemo) */}
      <div
        className="feat-card"
        onMouseEnter={() => {
          setSnapPaused(true);
          setSnapInteractive(true);
        }}
        onMouseLeave={() => {
          setSnapPaused(false);
          setSnapInteractive(false);
        }}
      >
        <div className="feat-stage feat-stage-capture">
          <div className="feat-mini-controls">
            {(
              [
                ['term', 'settings.txt'],
                ['window', 'Full window'],
                ['pane', 'Table pane'],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                className={`feat-chip${snapTarget === id ? ' is-on' : ''}`}
                onClick={() => {
                  setSnapPaused(true);
                  setSnapTarget(id);
                }}
              >
                {label}
              </button>
            ))}
          </div>

          <div className="feat-mini-desktop">
            {/* Left window: light benchmark app */}
            <div
              className="feat-md-docs"
              onMouseEnter={() => setSnapTarget('window')}
              onClick={() => setSnapTarget('window')}
            >
              <div className="feat-md-bar feat-md-bar-light">
                <span className="feat-md-dots" aria-hidden="true">
                  <i />
                  <i />
                  <i />
                </span>
                <span className="feat-md-title-light">Windows (0.1.9)</span>
              </div>
              <div
                className="feat-md-table"
                onMouseEnter={(e) => {
                  e.stopPropagation();
                  setSnapTarget('pane');
                }}
                onClick={(e) => {
                  e.stopPropagation();
                  setSnapTarget('pane');
                }}
              >
                <div className="feat-md-row is-head">
                  <span>Tool</span>
                  <span>Capture</span>
                </div>
                <div className="feat-md-row is-enq">
                  <span>enquadre 0.1.11</span>
                  <span>59.3 ms</span>
                </div>
                <div className="feat-md-row">
                  <span>ksnip 1.10</span>
                  <span>120.6 ms</span>
                </div>
                <div className="feat-md-row">
                  <span>Snipaste 2.11</span>
                  <span>135.6 ms</span>
                </div>
              </div>
            </div>

            {/* Right window: dark Alloy settings.txt */}
            <div
              className="feat-md-term"
              onMouseEnter={() => setSnapTarget('term')}
              onClick={() => setSnapTarget('term')}
            >
              <div className="feat-md-bar feat-md-bar-dark">
                <span>settings.txt</span>
              </div>
              <div className="feat-md-code">
                <div>
                  <span className="feat-ck">snap</span> <span className="feat-cb">true</span>
                </div>
                <div>
                  <span className="feat-ck">loupe</span> <span className="feat-cb">true</span>
                </div>
                <div>
                  <span className="feat-ck">ocr</span> <span className="feat-cw">system</span>
                </div>
                <div>
                  <span className="feat-ck">after</span> <span className="feat-cw">up.sh</span>
                </div>
              </div>
            </div>

            {/* Bottom taskbar matching CaptureDemo */}
            <div className="feat-md-taskbar" aria-hidden="true">
              <span className="feat-md-tray-dot" />
              <span>15:14</span>
            </div>

            {/* Dim overlay cutout (zero box-shadow repaint) */}
            <div
              className="feat-md-scrim"
              aria-hidden="true"
              style={{ clipPath: scrimClip }}
            />

            {/* Wine selection / low-key snap outline */}
            <div
              className={`feat-md-sel${snap.soft ? ' is-soft' : ''}`}
              style={{
                left: `${snap.x}%`,
                top: `${snap.y}%`,
                width: `${snap.w}%`,
                height: `${snap.h}%`,
              }}
            >
              <span className="enq-panel feat-md-badge">{snap.label}</span>
              <span className={`enq-panel feat-md-actions${snap.showBar ? ' is-vis' : ''}`}>
                <MaskIcon name="copy.svg" size={10} />
                <MaskIcon name="download.svg" size={10} />
                <MaskIcon name="pen.svg" size={10} />
              </span>
            </div>

            <MiniCursor
              xPct={snap.cx}
              yPct={snap.cy}
              kind="crosshair"
              visible={!snapInteractive}
            />
          </div>
        </div>
        <div className="feat-meta">
          <h3>Window and region snapping</h3>
          <p>Hover to snap onto windows or inner panes, or drag a custom region cleanly.</p>
        </div>
      </div>

      {/* Card 2: Quick actions, delay, and 1 px pixel nudging */}
      <div
        className="feat-card"
        onMouseEnter={() => setQuickPaused(true)}
        onMouseLeave={() => {
          setQuickPaused(false);
          setActiveKey(null);
        }}
      >
        <div className="feat-stage feat-stage-capture">
          <div className="feat-mini-controls">
            {(
              [
                ['quick', 'Quick copy'],
                ['delay', 'Delay 3s'],
                ['nudge', '1 px nudge'],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                className={`feat-chip${quickTab === id ? ' is-on' : ''}`}
                onClick={() => {
                  setQuickTab(id);
                  setQuickStep(id === 'delay' ? 0 : 1);
                }}
              >
                {label}
              </button>
            ))}
          </div>

          {quickTab === 'quick' ? (
            <div className="feat-mini-desktop feat-qk-stage">
              <div className="feat-qk-win">
                <div className="feat-md-bar feat-md-bar-dark">
                  <span>Windows (0.1.9) · terminal</span>
                </div>
                <div className="feat-qk-lines">
                  <div>
                    <span className="feat-ck">$</span> <span className="feat-cv">enquadre --status</span>
                  </div>
                  <div>
                    <span className="feat-ck">capture</span> <span className="feat-cw">59.3 ms</span>
                  </div>
                  <div>
                    <span className="feat-ck">idle_ram</span> <span className="feat-cb">1.2 MiB</span>
                  </div>
                </div>
              </div>

              <div
                className={`feat-qk-marquee${quickDrawn ? ' is-drawn' : ''}${quickCopied ? ' is-done' : ''}`}
              >
                <span className="enq-panel feat-md-badge">480 × 220</span>
              </div>

              <div className={`enq-panel feat-qk-toast${quickCopied ? ' is-vis' : ''}`}>
                <MaskIcon name="tick.svg" size={11} className="enq-ic-accent" />
                <span>Copied PNG on release</span>
              </div>

              <MiniCursor
                xPct={quickDrawn ? 81 : 18}
                yPct={quickDrawn ? 74 : 36}
                kind="crosshair"
                clicking={quickStep === 1}
                visible={!quickPaused}
              />
            </div>
          ) : quickTab === 'delay' ? (
            <div className="feat-mini-desktop feat-dl-stage">
              <div className="feat-dl-menubar">
                <span className="is-open">File</span>
                <span>Edit</span>
                <span>View</span>
                <span className="feat-dl-hint">menu stays open</span>
              </div>

              <div className={`feat-dl-menu${delayCount === 0 ? ' is-snapped' : ''}`}>
                <div className="feat-dl-item">
                  <span>New capture</span>
                  <kbd>Ctrl+N</kbd>
                </div>
                <div className="feat-dl-item is-hl">
                  <span>Save as WebP...</span>
                  <kbd>Ctrl+S</kbd>
                </div>
                <div className="feat-dl-item">
                  <span>Copy text (OCR)</span>
                  <kbd>Shift+C</kbd>
                </div>
                <div className="feat-dl-item">
                  <span>Settings</span>
                  <kbd>,</kbd>
                </div>
              </div>

              <div className={`enq-panel feat-dl-hud${delayCount === 0 ? ' is-done' : ''}`}>
                {delayCount > 0 ? (
                  <>
                    <span className="feat-dl-num">{delayCount}</span>
                    <span className="feat-dl-sub">sec</span>
                  </>
                ) : (
                  <>
                    <MaskIcon name="tick.svg" size={12} className="enq-ic-accent" />
                    <span className="feat-dl-sub is-ok">Captured</span>
                  </>
                )}
              </div>
            </div>
          ) : (
            <div className="feat-nudge-stage">
              <div className="feat-nudge-viewport">
                {/* 2x magnified pixel-grid corner loupe */}
                <div className="feat-nudge-loupe" aria-hidden="true">
                  <div
                    className="feat-nudge-grid"
                    style={{
                      transform: `translate3d(${-nudgeDx * 4}px, ${-nudgeDy * 4}px, 0)`,
                    }}
                  />
                  <span className="feat-nudge-corner" />
                  <span className="feat-nudge-tag">loupe</span>
                </div>

                {/* Live selection box & exact coordinates */}
                <div className="feat-nudge-readout">
                  <div className="feat-nudge-coords">
                    <span>x {nudgePos.x}</span>
                    <span>y {nudgePos.y}</span>
                  </div>
                  <div className="feat-nudge-dims">
                    {nudgePos.w} × {nudgePos.h} px
                  </div>
                  <div className="feat-nudge-mini-box-wrap" aria-hidden="true">
                    <div
                      className="feat-nudge-mini-box"
                      style={{
                        transform: `translate3d(${Math.max(-10, Math.min(10, nudgeDx * 2))}px, ${Math.max(-6, Math.min(6, nudgeDy * 2))}px, 0) scale(${1 + nudgeDw * 0.01}, ${1 + nudgeDh * 0.01})`,
                      }}
                    />
                  </div>
                </div>
              </div>

              <div className="feat-nudge-controls">
                <div className="feat-keycap-row" role="group" aria-label="Nudge selection by 1 pixel">
                  {(
                    [
                      ['left', '←'],
                      ['up', '↑'],
                      ['down', '↓'],
                      ['right', '→'],
                    ] as const
                  ).map(([dir, glyph]) => (
                    <button
                      key={dir}
                      type="button"
                      className={`feat-keycap${activeKey === dir ? ' is-pressed' : ''}`}
                      onClick={() => applyNudge(dir)}
                      aria-label={`Nudge ${dir} 1 px`}
                    >
                      {glyph}
                    </button>
                  ))}
                </div>
                <button
                  type="button"
                  className={`feat-chip${nudgeResize ? ' is-on' : ''}`}
                  onClick={() => {
                    setQuickPaused(true);
                    setNudgeResize((v) => !v);
                  }}
                >
                  Shift: {nudgeResize ? 'Resize' : 'Move'}
                </button>
              </div>
            </div>
          )}
        </div>
        <div className="feat-meta">
          <h3>Quick actions, delay, and pixel nudging</h3>
          <p>Copy or save on mouse release, delay 1 to 10 seconds for open menus, or step 1 px with arrow keys.</p>
        </div>
      </div>
    </div>
  );
}

export function EditorVisualGrid() {
  const gridRef = useRef<HTMLDivElement | null>(null);
  const visible = useShowcaseActive(gridRef);

  const [vectorStep, setVectorStep] = useState<'draw' | 'select' | 'moved'>('select');
  const [vectorPaused, setVectorPaused] = useState(false);

  const [redactMode, setRedactMode] = useState<RedactMode>('pixelate');
  const [redactPaused, setRedactPaused] = useState(false);

  const [presetIdx, setPresetIdx] = useState<number>(4);
  const [presetPaused, setPresetPaused] = useState(false);
  const [exportFmt, setExportFmt] = useState<'PNG' | 'JPEG' | 'WebP'>('PNG');

  const [cropMode, setCropMode] = useState<CropMode>('16:9');
  const [cropPaused, setCropPaused] = useState(false);

  // Card 3: Animate vector object selection and move so editability is immediately obvious.
  useEffect(() => {
    if (!visible || vectorPaused) return;
    const seq: Array<'draw' | 'select' | 'moved'> = ['draw', 'select', 'moved'];
    const id = setInterval(() => {
      setVectorStep((cur) => seq[(seq.indexOf(cur) + 1) % seq.length]);
    }, 1700);
    return () => clearInterval(id);
  }, [visible, vectorPaused]);

  // Card 4: Auto-cycle redaction & spotlight modes.
  useEffect(() => {
    if (!visible || redactPaused) return;
    const id = setInterval(() => {
      setRedactMode((cur) => REDACT_MODES[(REDACT_MODES.indexOf(cur) + 1) % REDACT_MODES.length]);
    }, 2100);
    return () => clearInterval(id);
  }, [visible, redactPaused]);

  // Card 5: Gentle cycle across signature mesh presets.
  useEffect(() => {
    if (!visible || presetPaused) return;
    const cycle = [4, 2, 3, 0];
    const id = setInterval(() => {
      setPresetIdx((cur) => {
        const idx = cycle.indexOf(cur);
        return cycle[(idx + 1) % cycle.length];
      });
    }, 2600);
    return () => clearInterval(id);
  }, [visible, presetPaused]);

  // Card 6: Auto-cycle crop ratio, rotate, and flip on a real mini screenshot card.
  useEffect(() => {
    if (!visible || cropPaused) return;
    const id = setInterval(() => {
      setCropMode((cur) => CROP_MODES[(CROP_MODES.indexOf(cur) + 1) % CROP_MODES.length]);
    }, 2100);
    return () => clearInterval(id);
  }, [visible, cropPaused]);

  const activePreset = FRAME_PRESETS[presetIdx] ?? FRAME_PRESETS[4];
  const arrowMoved = vectorStep === 'moved';
  const arrowSelected = vectorStep !== 'draw';

  return (
    <div ref={gridRef} className="feat-grid">
      {/* Card 3: Editable vector annotations */}
      <div
        className="feat-card"
        onMouseEnter={() => setVectorPaused(true)}
        onMouseLeave={() => setVectorPaused(false)}
      >
        <div className="feat-stage feat-stage-dots">
          <div className="enq-panel feat-mini-dock">
            {(
              [
                ['select.svg', 'select'],
                ['pen.svg', 'draw'],
                ['highlight.svg', 'draw'],
                ['arrow.svg', 'draw'],
                ['rectangle.svg', 'draw'],
                ['text.svg', 'draw'],
                ['step.svg', 'moved'],
              ] as const
            ).map(([ic, state], i) => {
              const isOn = (i === 0 && arrowSelected) || (i === 3 && !arrowSelected);
              return (
                <button
                  key={ic}
                  type="button"
                  className={`feat-dock-ic${isOn ? ' is-on' : ''}`}
                  aria-label={ic.replace('.svg', '')}
                  onClick={() => {
                    setVectorPaused(true);
                    setVectorStep(state);
                  }}
                >
                  <MaskIcon name={ic} size={13} />
                </button>
              );
            })}
          </div>

          <div className="feat-vector-canvas">
            <svg viewBox="0 0 280 120" className="feat-vector-svg" aria-hidden="true">
              <rect
                x="14"
                y="12"
                width="252"
                height="96"
                rx="7"
                fill="#1e1e23"
                stroke="rgba(255,255,255,0.08)"
              />
              <rect x="28" y="26" width="96" height="8" rx="3" fill="rgba(255,255,255,0.16)" />
              <rect x="28" y="45" width="154" height="16" rx="3" fill="rgba(255,204,0,0.22)" />
              <rect x="32" y="50" width="124" height="6" rx="2" fill="#e4e4ec" />
              <rect
                x="28"
                y="72"
                width="108"
                height="22"
                rx="4"
                fill="none"
                stroke="#0a84ff"
                strokeWidth="2"
              />
              <rect x="36" y="80" width="76" height="6" rx="2" fill="rgba(255,255,255,0.22)" />

              {/* Selectable, movable vector arrow group (GPU transform) */}
              <g
                className="feat-vec-movable"
                style={{
                  transform: arrowMoved ? 'translate(-12px, -10px)' : 'translate(0px, 0px)',
                }}
              >
                {arrowSelected ? (
                  <g>
                    <rect
                      x="178"
                      y="48"
                      width="56"
                      height="46"
                      rx="3"
                      fill="rgba(224,122,149,0.06)"
                      stroke="#e07a95"
                      strokeWidth="1.2"
                      strokeDasharray="4 3"
                    />
                    <rect x="175" y="45" width="6" height="6" fill="#fafafa" stroke="#e07a95" strokeWidth="1.2" />
                    <rect x="231" y="45" width="6" height="6" fill="#fafafa" stroke="#e07a95" strokeWidth="1.2" />
                    <rect x="175" y="91" width="6" height="6" fill="#fafafa" stroke="#e07a95" strokeWidth="1.2" />
                    <rect x="231" y="91" width="6" height="6" fill="#fafafa" stroke="#e07a95" strokeWidth="1.2" />
                  </g>
                ) : null}
                <line
                  x1="226"
                  y1="88"
                  x2="188"
                  y2="57"
                  stroke="#ff3b30"
                  strokeWidth="2.6"
                  strokeLinecap="round"
                />
                <polygon points="183,53 196,55 189,64" fill="#ff3b30" />
              </g>

              <circle cx="242" cy="34" r="10.5" fill="#ff3b30" />
              <text x="242" y="38" textAnchor="middle" fill="#ffffff" fontSize="10.5" fontWeight="700">
                1
              </text>
              <circle cx="152" cy="83" r="10.5" fill="#ff3b30" />
              <text x="152" y="87" textAnchor="middle" fill="#ffffff" fontSize="10.5" fontWeight="700">
                2
              </text>
            </svg>
          </div>
        </div>
        <div className="feat-meta">
          <h3>Editable vector tools</h3>
          <p>Arrows, pen, highlight, rectangles, text, and numbered steps stay selectable until export.</p>
        </div>
      </div>

      {/* Card 4: Redact & spotlight */}
      <div
        className="feat-card"
        onMouseEnter={() => setRedactPaused(true)}
        onMouseLeave={() => setRedactPaused(false)}
      >
        <div className="feat-stage feat-stage-dots">
          <div className="feat-mini-controls">
            {(
              [
                ['pixelate', 'Pixels'],
                ['blur', 'Blur'],
                ['black', 'Black'],
                ['spotlight', 'Spotlight'],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                className={`feat-chip${redactMode === id ? ' is-on' : ''}`}
                onClick={() => {
                  setRedactPaused(true);
                  setRedactMode(id);
                }}
              >
                {label}
              </button>
            ))}
          </div>

          <div className={`feat-redact-card${redactMode === 'spotlight' ? ' is-spot' : ''}`}>
            <div className="feat-code-row">
              <span className="feat-code-k">ENDPOINT</span>
              <span className="feat-code-v">https://api.internal.local/v2</span>
            </div>
            <div className={`feat-code-row${redactMode === 'spotlight' ? ' is-bright' : ''}`}>
              <span className="feat-code-k">API_KEY</span>
              <span className={`feat-secret feat-secret-${redactMode}`}>
                sk_live_98a4f2c1e07b
              </span>
            </div>
            <div className="feat-code-row">
              <span className="feat-code-k">REGION</span>
              <span className="feat-code-v">eu-west-1 · 1.2 MiB idle</span>
            </div>
          </div>
        </div>
        <div className="feat-meta">
          <h3>Redaction and spotlight</h3>
          <p>Hide secrets with pixels, blur, or solid black (inside or outside a selection), run Auto PII from the Redact bar, or spotlight one focus area.</p>
        </div>
      </div>

      {/* Card 5: Mesh frames & export formats */}
      <div
        className="feat-card"
        onMouseEnter={() => setPresetPaused(true)}
        onMouseLeave={() => setPresetPaused(false)}
      >
        <div className="feat-stage feat-stage-dots">
          <div className="feat-frame-controls">
            <div className="enq-frame-swatches">
              {FEATURED_PRESET_INDICES.map((idx) => {
                const p = FRAME_PRESETS[idx];
                return (
                  <button
                    key={p.name}
                    type="button"
                    className={`enq-frame-dot${presetIdx === idx ? ' is-active' : ''}`}
                    title={p.name}
                    aria-label={`Preview ${p.name} frame`}
                    onClick={() => {
                      setPresetPaused(true);
                      setPresetIdx(idx);
                    }}
                  >
                    <span
                      style={{
                        background: `linear-gradient(135deg, ${p.swatch[0]}, ${p.swatch[1]})`,
                      }}
                    />
                  </button>
                );
              })}
            </div>
            <div className="feat-fmt-pills">
              {(['PNG', 'JPEG', 'WebP'] as const).map((fmt) => (
                <button
                  key={fmt}
                  type="button"
                  className={`feat-chip${exportFmt === fmt ? ' is-on' : ''}`}
                  onClick={() => setExportFmt(fmt)}
                >
                  {fmt}
                </button>
              ))}
            </div>
          </div>

          <div
            className="feat-frame-preview"
            style={{
              background: `radial-gradient(circle at 12% 14%, ${activePreset.swatch[0]}, transparent 64%), radial-gradient(circle at 88% 84%, ${activePreset.swatch[1]}, ${activePreset.base})`,
            }}
          >
            <div className="feat-frame-shot">
              <div className="feat-frame-shot-bar">
                <span>enquadre 0.1.11 · Windows</span>
                <span className="feat-frame-fmt">{exportFmt}</span>
              </div>
              <div className="feat-frame-shot-row">
                <span>Capture</span>
                <strong>59.3 ms</strong>
              </div>
              <div className="feat-frame-shot-row">
                <span>Idle RAM</span>
                <strong>1.2 MiB</strong>
              </div>
            </div>
          </div>
        </div>
        <div className="feat-meta">
          <h3>Background frames and export</h3>
          <p>Wrap captures in ten built-in mesh presets with rounded corners and export PNG, JPEG, or lossless WebP with transparent RGB scrubbed.</p>
        </div>
      </div>

      {/* Card 6: Crop, rotate & pasted layers */}
      <div
        className="feat-card"
        onMouseEnter={() => setCropPaused(true)}
        onMouseLeave={() => setCropPaused(false)}
      >
        <div className="feat-stage feat-stage-dots">
          <div className="feat-mini-controls">
            {(
              [
                ['16:9', '16:9'],
                ['1:1', '1:1'],
                ['rotate', '90°'],
                ['flip', 'Flip'],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                className={`feat-chip${cropMode === id ? ' is-on' : ''}`}
                onClick={() => {
                  setCropPaused(true);
                  setCropMode(id);
                }}
              >
                {id === 'rotate' ? <MaskIcon name="rotate.svg" size={11} /> : null}
                {id === 'flip' ? <MaskIcon name="flip.svg" size={11} /> : null}
                <span>{label}</span>
              </button>
            ))}
          </div>

          <div className="feat-crop-visual">
            <div
              className={`feat-transform-shot${
                cropMode === 'rotate' ? ' is-rotated' : cropMode === 'flip' ? ' is-flipped' : ''
              }`}
            >
              <div className="feat-transform-bar">
                <span className="feat-mock-dot" />
                <span className="feat-mock-dot" />
                <span className="feat-transform-title">enquadre</span>
              </div>
              <div className="feat-transform-rows">
                <span className="feat-tr-line is-accent" style={{ width: '58%' }} />
                <span className="feat-tr-line" style={{ width: '82%' }} />
                <span className="feat-tr-line" style={{ width: '44%' }} />
              </div>
              <span className="feat-transform-badge">1</span>
            </div>

            {cropMode === '16:9' || cropMode === '1:1' ? (
              <div className={`feat-crop-frame${cropMode === '1:1' ? ' is-square' : ''}`}>
                <span className="feat-crop-corner tl" />
                <span className="feat-crop-corner tr" />
                <span className="feat-crop-corner bl" />
                <span className="feat-crop-corner br" />
                <span className="feat-crop-tag">{cropMode}</span>
              </div>
            ) : null}
          </div>
        </div>
        <div className="feat-meta">
          <h3>Crop, rotate, and pasted layers</h3>
          <p>Crop to preset ratios, rotate or flip with annotations locked in place, or paste another image on top.</p>
        </div>
      </div>
    </div>
  );
}

type OcrEngineMode = 'system' | 'paddle';
type PiiDemoMode = 'basic' | 'model';
type HookPresetMode = 'upload' | 'optimize';

export function WorkflowVisualGrid() {
  const gridRef = useRef<HTMLDivElement | null>(null);
  const visible = useShowcaseActive(gridRef);

  // Card 7: Miniature GPUI Editor OCR flow matching CaptureDemo's header and scan-text button.
  const [ocrEngine, setOcrEngine] = useState<OcrEngineMode>('system');
  const [ocrStep, setOcrStep] = useState<'idle' | 'hover' | 'scan' | 'copied'>('copied');
  const [ocrPaused, setOcrPaused] = useState(false);
  const ocrManualTimersRef = useRef<ReturnType<typeof setTimeout>[]>([]);

  // Card 8: Miniature GPUI Editor Redact bar + local Auto PII scan flow.
  const [piiMode, setPiiMode] = useState<PiiDemoMode>('model');
  const [piiStep, setPiiStep] = useState<'idle' | 'hover' | 'scan' | 'redacted'>('redacted');
  const [piiPaused, setPiiPaused] = useState(false);
  const [piiAnnouncement, setPiiAnnouncement] = useState('');
  const piiManualTimersRef = useRef<ReturnType<typeof setTimeout>[]>([]);

  // Card 9: Miniature Alloy settings.txt + live after-capture hook output feed.
  const [hookMode, setHookMode] = useState<HookPresetMode>('upload');
  const [hookStep, setHookStep] = useState(2);
  const [hookPaused, setHookPaused] = useState(false);
  const [hookCopyState, setHookCopyState] = useState<'idle' | 'copied' | 'failed'>('idle');
  const hookCopyTimerRef = useRef<ReturnType<typeof setTimeout> | null>(null);
  const hookCfgRef = useRef<HTMLDivElement | null>(null);

  useEffect(() => {
    return () => {
      ocrManualTimersRef.current.forEach(clearTimeout);
      piiManualTimersRef.current.forEach(clearTimeout);
      if (hookCopyTimerRef.current) clearTimeout(hookCopyTimerRef.current);
    };
  }, []);

  // Card 7 autoplay: cursor clicks scan-text icon -> wine scan sweep + word boxes -> plain text copied.
  useEffect(() => {
    if (!visible || ocrPaused) return;
    let timers: ReturnType<typeof setTimeout>[] = [];

    const runCycle = () => {
      timers.forEach(clearTimeout);
      timers = [];
      setOcrStep('hover');
      timers.push(setTimeout(() => setOcrStep('scan'), 560));
      timers.push(setTimeout(() => setOcrStep('copied'), 1480));
      timers.push(setTimeout(() => setOcrStep('idle'), 3200));
    };

    runCycle();
    const id = setInterval(runCycle, 3800);
    return () => {
      clearInterval(id);
      timers.forEach(clearTimeout);
    };
  }, [visible, ocrPaused]);

  // Card 8 autoplay: cursor clicks Auto PII -> local scan sweep -> solid black redaction boxes applied.
  useEffect(() => {
    if (!visible || piiPaused) return;
    piiManualTimersRef.current.forEach(clearTimeout);
    piiManualTimersRef.current = [];
    let timers: ReturnType<typeof setTimeout>[] = [];

    const runCycle = () => {
      timers.forEach(clearTimeout);
      timers = [];
      setPiiStep('hover');
      timers.push(setTimeout(() => setPiiStep('scan'), 560));
      timers.push(setTimeout(() => setPiiStep('redacted'), 1480));
      timers.push(setTimeout(() => setPiiStep('idle'), 3400));
    };

    runCycle();
    const id = setInterval(runCycle, 4000);
    return () => {
      clearInterval(id);
      timers.forEach(clearTimeout);
    };
  }, [visible, piiPaused]);

  // Card 9 autoplay: capture saved -> shell resolves {file} -> URL copied / compressed toast.
  useEffect(() => {
    if (!visible || hookPaused) return;
    const id = setInterval(() => {
      setHookStep((s) => (s + 1) % 3);
    }, 1250);
    return () => clearInterval(id);
  }, [visible, hookPaused, hookMode]);

  const triggerManualOcr = () => {
    setOcrPaused(true);
    ocrManualTimersRef.current.forEach(clearTimeout);
    setOcrStep('scan');
    const t = setTimeout(() => setOcrStep('copied'), 860);
    ocrManualTimersRef.current = [t];
  };

  const triggerManualPii = (targetMode: PiiDemoMode = piiMode) => {
    setPiiPaused(true);
    piiManualTimersRef.current.forEach(clearTimeout);
    setPiiAnnouncement('');
    setPiiStep('scan');
    const t = setTimeout(() => {
      setPiiStep('redacted');
      setPiiAnnouncement(
        targetMode === 'basic'
          ? 'Basic scan complete: redacted 2 items in solid black.'
          : 'PII model scan complete: redacted 4 items including name and QR code in solid black.',
      );
    }, 860);
    piiManualTimersRef.current = [t];
  };

  const hookCommand =
    hookMode === 'upload'
      ? 'after curl -s -F file=@{file} https://img.example/up'
      : 'after oxipng -o 4 {file}';

  const scheduleHookCopyReset = (ms: number) => {
    if (hookCopyTimerRef.current) clearTimeout(hookCopyTimerRef.current);
    hookCopyTimerRef.current = setTimeout(() => setHookCopyState('idle'), ms);
  };

  const selectHookConfig = () => {
    if (!hookCfgRef.current || typeof window === 'undefined') return;
    const selection = window.getSelection();
    if (!selection) return;
    const range = document.createRange();
    range.selectNodeContents(hookCfgRef.current);
    selection.removeAllRanges();
    selection.addRange(range);
  };

  const copyHookConfig = async () => {
    if (typeof navigator === 'undefined' || !navigator.clipboard?.writeText) {
      setHookCopyState('failed');
      selectHookConfig();
      scheduleHookCopyReset(3200);
      return;
    }

    try {
      await navigator.clipboard.writeText(hookCommand);
      setHookCopyState('copied');
      scheduleHookCopyReset(1600);
    } catch {
      setHookCopyState('failed');
      selectHookConfig();
      scheduleHookCopyReset(3200);
    }
  };

  const hookCopyLabel =
    hookCopyState === 'copied'
      ? 'Copied'
      : hookCopyState === 'failed'
        ? 'Copy failed, select the config line to copy manually'
        : 'Copy settings.txt hook line';

  const hookCopyAnnouncement =
    hookCopyState === 'copied'
      ? 'Copied hook line to clipboard'
      : hookCopyState === 'failed'
        ? 'Copy failed. Select the config line to copy manually.'
        : '';

  const ocrBoxed = ocrStep === 'scan' || ocrStep === 'copied';
  const piiMasked = piiStep === 'redacted';

  return (
    <div ref={gridRef} className="feat-grid">
      {/* Card 7: Offline OCR inside miniature GPUI Editor chrome */}
      <div
        className="feat-card"
        onMouseEnter={() => setOcrPaused(true)}
        onMouseLeave={() => setOcrPaused(false)}
      >
        <div className="feat-stage feat-stage-capture feat-stage-dots">
          <div className="feat-mini-controls feat-mini-controls-spread">
            <div className="feat-mini-controls">
              {(
                [
                  ['system', 'System OCR'],
                  ['paddle', 'PaddleOCR'],
                ] as const
              ).map(([id, label]) => (
                <button
                  key={id}
                  type="button"
                  className={`feat-chip${ocrEngine === id ? ' is-on' : ''}`}
                  onClick={() => {
                    setOcrEngine(id);
                    triggerManualOcr();
                  }}
                >
                  {label}
                </button>
              ))}
            </div>
            <span className="feat-quiet-tag">100% local</span>
          </div>

          <div className="feat-ocr-win">
            {/* Miniature GPUI editor header matching CaptureDemo */}
            <div className="feat-ocr-header">
              <div className="feat-ocr-brand">
                <svg
                  xmlns="http://www.w3.org/2000/svg"
                  viewBox="0 0 48 48"
                  width="12"
                  height="12"
                  fill="none"
                  stroke="#e07a95"
                  strokeWidth="4.2"
                  aria-hidden="true"
                >
                  <circle cx="21" cy="27" r="18" />
                  <path d="M17 4H44V31H17Z" />
                  <path d="M17 9.45A18 18 0 0 1 38.55 31H17Z" fill="#e07a95" stroke="none" />
                </svg>
                <span>Capture</span>
                <span className="feat-ocr-dims">Windows (0.1.9)</span>
              </div>
              <button
                type="button"
                className={`feat-ocr-btn${ocrStep === 'hover' ? ' is-hover' : ''}${ocrStep === 'scan' ? ' is-active' : ''}${ocrStep === 'copied' ? ' is-done' : ''}`}
                title="Copy text (Ctrl+Shift+C)"
                aria-label="Run local OCR"
                onClick={triggerManualOcr}
              >
                <MaskIcon name={ocrStep === 'copied' ? 'tick.svg' : 'scan-text.svg'} size={12} />
                <span>{ocrStep === 'copied' ? 'Copied' : 'OCR'}</span>
              </button>
            </div>

            {/* Captured snippet with wine OCR scan sweep and recognized token boxes */}
            <div className={`feat-ocr-canvas${ocrStep === 'scan' ? ' is-sweeping' : ''}`}>
              <span className="feat-ocr-beam" aria-hidden="true" />
              <div className="feat-ocr-shot-row">
                <span className={`feat-ocr-tok${ocrBoxed ? ' is-box' : ''}`}>enquadre 0.1.11</span>
                <span className={`feat-ocr-tok${ocrBoxed ? ' is-box' : ''}`}>59.3 ms</span>
                <span className={`feat-ocr-tok${ocrBoxed ? ' is-box' : ''}`}>1.2 MiB</span>
              </div>
              <div className="feat-ocr-shot-row">
                <span className={`feat-ocr-tok${ocrBoxed ? ' is-box' : ''}`}>ksnip 1.10</span>
                <span className={`feat-ocr-tok${ocrBoxed ? ' is-box' : ''}`}>120.6 ms</span>
                <span className={`feat-ocr-tok${ocrBoxed ? ' is-box' : ''}`}>10.0 MiB</span>
              </div>
            </div>

            {/* Extracted plain-text clipboard preview */}
            <div className={`feat-ocr-clip${ocrStep === 'copied' ? ' is-ready' : ''}`}>
              <span className="feat-ocr-clip-k">
                {ocrEngine === 'system' ? 'WinRT / Vision' : 'PaddleOCR'}
              </span>
              <span className="feat-ocr-clip-v">
                {ocrStep === 'scan'
                  ? 'Recognizing text locally...'
                  : 'enquadre 0.1.11  59.3 ms  1.2 MiB'}
              </span>
            </div>

            <MiniCursor
              xPct={ocrStep === 'idle' ? 56 : 86}
              yPct={ocrStep === 'idle' ? 54 : 13}
              kind="arrow"
              clicking={ocrStep === 'scan'}
              visible={!ocrPaused}
            />
          </div>
        </div>
        <div className="feat-meta">
          <h3>Offline text recognition</h3>
          <p>Extract text from any capture locally with system OCR or optional PaddleOCR.</p>
        </div>
      </div>

      {/* Card 8: Local PII auto-redaction inside miniature GPUI Editor chrome */}
      <div
        className="feat-card"
        onMouseEnter={() => {
          setPiiPaused(true);
          setPiiStep((s) => (s === 'scan' ? 'redacted' : s));
        }}
        onMouseLeave={() => setPiiPaused(false)}
      >
        <div className="feat-stage feat-stage-capture feat-stage-dots">
          <div className="feat-mini-controls feat-mini-controls-spread">
            <div className="feat-mini-controls">
              {(
                [
                  ['basic', 'Basic scan'],
                  ['model', 'PII model'],
                ] as const
              ).map(([id, label]) => (
                <button
                  key={id}
                  type="button"
                  className={`feat-chip${piiMode === id ? ' is-on' : ''}`}
                  onClick={() => {
                    setPiiMode(id);
                    triggerManualPii(id);
                  }}
                >
                  {label}
                </button>
              ))}
            </div>
            <span className="feat-quiet-tag">0 idle RAM</span>
          </div>

          <div className="feat-ocr-win">
            <div className="feat-ocr-header">
              <div className="feat-ocr-brand">
                <svg
                  xmlns="http://www.w3.org/2000/svg"
                  viewBox="0 0 48 48"
                  width="12"
                  height="12"
                  fill="none"
                  stroke="#e07a95"
                  strokeWidth="4.2"
                  aria-hidden="true"
                >
                  <circle cx="21" cy="27" r="18" />
                  <path d="M17 4H44V31H17Z" />
                  <path d="M17 9.45A18 18 0 0 1 38.55 31H17Z" fill="#e07a95" stroke="none" />
                </svg>
                <span>Redact</span>
                <span className="feat-ocr-dims">Ctrl+Shift+R</span>
              </div>
              <button
                type="button"
                className={`feat-ocr-btn${piiStep === 'hover' ? ' is-hover' : ''}${piiStep === 'scan' ? ' is-active' : ''}${piiStep === 'redacted' ? ' is-done' : ''}`}
                title="Auto-redact PII (Ctrl+Shift+R)"
                aria-label={
                  piiStep === 'redacted'
                    ? 'Redacted: run local Auto PII again'
                    : piiStep === 'scan'
                      ? 'Scanning capture locally'
                      : 'Run local Auto PII redaction'
                }
                onClick={() => triggerManualPii(piiMode)}
              >
                <MaskIcon name={piiStep === 'redacted' ? 'tick.svg' : 'scan-text.svg'} size={12} />
                <span>{piiStep === 'redacted' ? 'Redacted' : 'Auto PII'}</span>
              </button>
            </div>

            <div className={`feat-pii-canvas${piiStep === 'scan' ? ' is-sweeping' : ''}`}>
              <span className="feat-ocr-beam" aria-hidden="true" />
              <div className="feat-pii-shot">
                <div className="feat-pii-rows">
                  <div className="feat-pii-row">
                    <span className="feat-pii-k">API_KEY</span>
                    <span className={`feat-pii-v${piiMasked ? ' is-black' : ''}`}>
                      sk_live_98a4f2
                    </span>
                  </div>
                  <div className="feat-pii-row">
                    <span className="feat-pii-k">EMAIL</span>
                    <span className={`feat-pii-v${piiMasked ? ' is-black' : ''}`}>
                      maya@acme.dev
                    </span>
                  </div>
                  <div className="feat-pii-row">
                    <span className="feat-pii-k">OWNER</span>
                    <span
                      className={`feat-pii-v${piiMasked && piiMode === 'model' ? ' is-black' : ''}`}
                    >
                      Maya Lin
                    </span>
                  </div>
                </div>
                <div
                  className={`feat-pii-qr${piiMasked && piiMode === 'model' ? ' is-black' : ''}`}
                  aria-hidden="true"
                >
                  <svg viewBox="0 0 21 21" width="36" height="36" fill="currentColor">
                    <rect x="1" y="1" width="6" height="6" rx="0.5" fill="none" stroke="currentColor" strokeWidth="1.6" />
                    <rect x="3" y="3" width="2" height="2" />
                    <rect x="14" y="1" width="6" height="6" rx="0.5" fill="none" stroke="currentColor" strokeWidth="1.6" />
                    <rect x="16" y="3" width="2" height="2" />
                    <rect x="1" y="14" width="6" height="6" rx="0.5" fill="none" stroke="currentColor" strokeWidth="1.6" />
                    <rect x="3" y="16" width="2" height="2" />
                    <rect x="9" y="2" width="2" height="2" />
                    <rect x="9" y="6" width="2" height="4" />
                    <rect x="2" y="9" width="4" height="2" />
                    <rect x="8" y="11" width="3" height="2" />
                    <rect x="13" y="9" width="2" height="3" />
                    <rect x="17" y="10" width="3" height="2" />
                    <rect x="10" y="15" width="2" height="4" />
                    <rect x="14" y="14" width="3" height="2" />
                    <rect x="18" y="15" width="2" height="5" />
                    <rect x="14" y="18" width="2" height="2" />
                  </svg>
                </div>
              </div>
            </div>

            <div className={`feat-ocr-clip${piiStep === 'redacted' ? ' is-ready' : ''}`}>
              <span className="feat-ocr-clip-k">
                {piiMode === 'basic' ? 'Basic · 0 MB' : 'Model · 12.7 MB'}
              </span>
              <span className="feat-ocr-clip-v">
                {piiStep === 'scan'
                  ? 'Scanning capture locally...'
                  : piiStep === 'redacted'
                    ? piiMode === 'basic'
                      ? 'Redacted 2 items (solid Black)'
                      : 'Redacted 4 items (NER + QR)'
                    : 'Ready to scan with Ctrl+Shift+R'}
              </span>
            </div>

            <MiniCursor
              xPct={piiStep === 'idle' ? 54 : 84}
              yPct={piiStep === 'idle' ? 54 : 13}
              kind="arrow"
              clicking={piiStep === 'scan'}
              visible={!piiPaused}
            />
            <span className="docs-sr-only" role="status" aria-live="polite">
              {piiAnnouncement}
            </span>
          </div>
        </div>
        <div className="feat-meta">
          <h3>Local PII auto-redaction</h3>
          <p>Cover secrets, emails, cards, and IBANs with local OCR and no PII download (tesseract-ocr on Linux), or add the 12.7 MB model for names, addresses, QR codes, and 1D barcodes in solid black.</p>
        </div>
      </div>

      {/* Card 9: After-capture shell hook inside miniature Alloy settings.txt + live output */}
      <div
        className="feat-card feat-card-wide"
        onMouseEnter={() => setHookPaused(true)}
        onMouseLeave={() => setHookPaused(false)}
      >
        <div className="feat-stage feat-stage-capture">
          <div className="feat-mini-controls feat-mini-controls-spread">
            <div className="feat-mini-controls">
              {(
                [
                  ['upload', 'Upload URL'],
                  ['optimize', 'oxipng'],
                ] as const
              ).map(([id, label]) => (
                <button
                  key={id}
                  type="button"
                  className={`feat-chip${hookMode === id ? ' is-on' : ''}`}
                  onClick={() => {
                    setHookMode(id);
                    setHookStep(0);
                    if (hookCopyTimerRef.current) clearTimeout(hookCopyTimerRef.current);
                    setHookCopyState('idle');
                  }}
                >
                  {label}
                </button>
              ))}
            </div>
            <span className="feat-quiet-tag">settings.txt</span>
          </div>

          <div className="feat-hook-win">
            {/* Miniature settings.txt editor bar matching CaptureDemo */}
            <div className="feat-hook-head">
              <span className="feat-md-dots" aria-hidden="true">
                <i />
                <i />
                <i />
              </span>
              <span className="feat-hook-title">settings.txt</span>
              <button
                type="button"
                className={`feat-hook-copy${hookCopyState === 'failed' ? ' is-failed' : ''}`}
                onClick={copyHookConfig}
                aria-label={hookCopyLabel}
                title={hookCopyLabel}
              >
                <MaskIcon
                  name={
                    hookCopyState === 'copied'
                      ? 'tick.svg'
                      : hookCopyState === 'failed'
                        ? 'close.svg'
                        : 'copy.svg'
                  }
                  size={11}
                />
                <span>
                  {hookCopyState === 'copied'
                    ? 'Copied'
                    : hookCopyState === 'failed'
                      ? 'Copy failed'
                      : 'Copy'}
                </span>
                <span className="docs-sr-only" role="status" aria-live="polite">
                  {hookCopyAnnouncement}
                </span>
              </button>
            </div>

            {/* Highlighted settings.txt rule */}
            <div ref={hookCfgRef} className="feat-hook-cfg">
              <span className="feat-ck">after</span>{' '}
              {hookMode === 'upload' ? (
                <>
                  <span className="feat-cv">curl -s -F file=@</span>
                  <span className="feat-cw">&#123;file&#125;</span>
                  <span className="feat-cv"> https://img.example/up</span>
                </>
              ) : (
                <>
                  <span className="feat-cv">oxipng -o 4 </span>
                  <span className="feat-cw">&#123;file&#125;</span>
                </>
              )}
            </div>

            {/* Synchronized live hook run feed */}
            <div className="feat-hook-run">
              <div className={`feat-hook-line${hookStep >= 0 ? ' is-on' : ''}${hookStep === 0 ? ' is-cur' : ''}`}>
                <span className="feat-hook-badge">PNG</span>
                <span>enquadre-1420.png saved</span>
              </div>
              <div className={`feat-hook-line${hookStep >= 1 ? ' is-on' : ''}${hookStep === 1 ? ' is-cur' : ''}`}>
                <span className="feat-hook-sym">$</span>
                <span className="feat-hook-mono">
                  {hookMode === 'upload'
                    ? 'https://img.example/k9x2p.png'
                    : '312 KB -> 148 KB (-52%)'}
                </span>
              </div>
              <div className={`enq-panel feat-hook-toast${hookStep >= 2 ? ' is-vis' : ''}`}>
                <MaskIcon name="tick.svg" size={11} className="enq-ic-accent" />
                <span>
                  {hookMode === 'upload' ? 'URL copied to clipboard' : 'Compressed PNG saved'}
                </span>
              </div>
            </div>
          </div>
        </div>
        <div className="feat-meta">
          <h3>After-capture shell hook</h3>
          <p>Wire any command in settings.txt; printed links copy straight to your clipboard.</p>
        </div>
      </div>
    </div>
  );
}
