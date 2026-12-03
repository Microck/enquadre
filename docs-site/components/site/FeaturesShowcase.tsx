'use client';

import { useEffect, useRef, useState } from 'react';
import { FRAME_PRESETS } from '@/lib/site/enquadreEngine';
import { CopyCommand } from './SitePrimitives';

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

const SNAP_MODES = ['pane', 'window', 'custom'] as const;
type SnapMode = (typeof SNAP_MODES)[number];

type QuickMode = 'copy' | 'save' | 'delay';

const REDACT_MODES = ['pixelate', 'blur', 'black', 'spotlight'] as const;
type RedactMode = (typeof REDACT_MODES)[number];

const CROP_MODES = ['16:9', '1:1', 'rotate', 'flip'] as const;
type CropMode = (typeof CROP_MODES)[number];

const FEATURED_PRESET_INDICES = [4, 0, 2, 3, 6, 8] as const;

export function CaptureVisualGrid() {
  const gridRef = useRef<HTMLDivElement | null>(null);
  const visible = useShowcaseActive(gridRef);

  const [snapMode, setSnapMode] = useState<SnapMode>('pane');
  const [snapPaused, setSnapPaused] = useState(false);

  const [quickMode, setQuickMode] = useState<QuickMode>('copy');
  const [quickTick, setQuickTick] = useState(2);

  // Auto-cycle snapping regions while visible so visitors immediately see inner pane, window, and custom drag.
  useEffect(() => {
    if (!visible || snapPaused) return;
    const id = setInterval(() => {
      setSnapMode((cur) => SNAP_MODES[(SNAP_MODES.indexOf(cur) + 1) % SNAP_MODES.length]);
    }, 2200);
    return () => clearInterval(id);
  }, [visible, snapPaused]);

  // Step through micro-sequence for the active quick-action or delay mode.
  useEffect(() => {
    if (!visible) return;
    const id = setInterval(() => {
      setQuickTick((t) => (t + 1) % 4);
    }, 950);
    return () => clearInterval(id);
  }, [visible, quickMode]);

  const snapRect =
    snapMode === 'pane'
      ? { left: '34%', top: '24%', width: '58%', height: '62%', label: '728 × 440', cx: '62%', cy: '54%' }
      : snapMode === 'window'
        ? { left: '7%', top: '12%', width: '86%', height: '78%', label: '1120 × 680', cx: '20%', cy: '22%' }
        : { left: '22%', top: '34%', width: '50%', height: '42%', label: '480 × 240', cx: '72%', cy: '76%' };

  const delayCount = quickTick < 3 ? 3 - quickTick : 0;
  const quickReleased = quickTick >= 2;

  return (
    <div ref={gridRef} className="feat-grid">
      {/* Card 1: Window & region snapping */}
      <div
        className="feat-card"
        onMouseEnter={() => setSnapPaused(true)}
        onMouseLeave={() => setSnapPaused(false)}
      >
        <div className="feat-stage feat-stage-desktop">
          <div className="feat-mini-controls">
            {(
              [
                ['pane', 'Inner pane'],
                ['window', 'Full window'],
                ['custom', 'Custom'],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                className={`feat-chip${snapMode === id ? ' is-on' : ''}`}
                onClick={() => {
                  setSnapPaused(true);
                  setSnapMode(id);
                }}
              >
                {label}
              </button>
            ))}
          </div>

          <div className="feat-desktop-scene">
            <div className="feat-mock-win">
              <div className="feat-mock-titlebar">
                <span className="feat-mock-dot" />
                <span className="feat-mock-dot" />
                <span className="feat-mock-dot" />
              </div>
              <div className="feat-mock-body">
                <div className="feat-mock-rail">
                  <span style={{ width: '70%' }} />
                  <span style={{ width: '54%' }} />
                  <span style={{ width: '82%' }} />
                  <span style={{ width: '48%' }} />
                </div>
                <div className="feat-mock-pane">
                  <span className="feat-line-strong" style={{ width: '58%' }} />
                  <span style={{ width: '86%' }} />
                  <span style={{ width: '74%' }} />
                  <span style={{ width: '62%' }} />
                </div>
              </div>
            </div>

            <div
              className="feat-snap-outline"
              style={{
                left: snapRect.left,
                top: snapRect.top,
                width: snapRect.width,
                height: snapRect.height,
              }}
            >
              <span className="enq-panel feat-snap-badge">{snapRect.label}</span>
              <span className="enq-panel feat-snap-bar">
                <MaskIcon name="copy.svg" size={11} />
                <MaskIcon name="download.svg" size={11} />
                <MaskIcon name="pen.svg" size={11} />
              </span>
            </div>

            <span
              className="feat-crosshair-dot"
              aria-hidden="true"
              style={{ left: snapRect.cx, top: snapRect.cy }}
            />
          </div>
        </div>
        <div className="feat-meta">
          <h3>Window and region snapping</h3>
          <p>Click any window or inner pane to snap cleanly, or drag a custom region.</p>
        </div>
      </div>

      {/* Card 2: Quick actions & capture delay */}
      <div className="feat-card">
        <div className="feat-stage feat-stage-center">
          <div className="feat-mini-controls">
            {(
              [
                ['copy', 'Quick copy'],
                ['save', 'Quick save'],
                ['delay', 'Delay (3s)'],
              ] as const
            ).map(([id, label]) => (
              <button
                key={id}
                type="button"
                className={`feat-chip${quickMode === id ? ' is-on' : ''}`}
                onClick={() => {
                  setQuickMode(id);
                  setQuickTick(0);
                }}
              >
                {label}
              </button>
            ))}
          </div>

          <div className="feat-flow-stage">
            {quickMode === 'delay' ? (
              <div className="feat-delay-visual">
                <div className={`feat-dropdown-mock${delayCount === 0 ? ' is-captured' : ''}`}>
                  <span className="feat-dd-item">File</span>
                  <span className="feat-dd-item is-hl">Export as PNG...</span>
                  <span className="feat-dd-item">Preferences</span>
                </div>
                <div className={`enq-panel feat-countdown-pill${delayCount === 0 ? ' is-done' : ''}`}>
                  {delayCount > 0 ? (
                    delayCount
                  ) : (
                    <MaskIcon name="tick.svg" size={16} className="enq-ic-accent" />
                  )}
                </div>
              </div>
            ) : (
              <div className="feat-quick-scene">
                <div className="feat-quick-bg-lines" aria-hidden="true">
                  <span style={{ width: '52%' }} />
                  <span style={{ width: '78%' }} />
                  <span style={{ width: '64%' }} />
                </div>
                <div
                  className={`feat-quick-marquee${quickTick >= 1 ? ' is-drawn' : ''}${quickReleased ? ' is-done' : ''}`}
                >
                  <span className="feat-quick-label">480 × 220</span>
                </div>
                <div className={`enq-panel feat-quick-toast${quickReleased ? ' is-visible' : ''}`}>
                  <MaskIcon
                    name={quickMode === 'copy' ? 'tick.svg' : 'download.svg'}
                    size={12}
                    className="enq-ic-accent"
                  />
                  <span>{quickMode === 'copy' ? 'Copied on release' : 'Saved 14-20.png'}</span>
                </div>
              </div>
            )}
            <div className="feat-nudge-keys">
              <span><kbd>Arrows</kbd> 1 px</span>
              <span><kbd>Shift+Arrows</kbd> resize</span>
              <span><kbd>R</kbd> last region</span>
            </div>
          </div>
        </div>
        <div className="feat-meta">
          <h3>Quick actions, delay, and pixel nudging</h3>
          <p>Copy or save on mouse release, delay 1 to 10 seconds for open menus, or nudge by 1 px.</p>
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
          <p>Hide secrets with pixelation, blur, or solid black, or spotlight one focus area.</p>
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
                <span>enquadre 0.1.9 · Windows</span>
                <span className="feat-frame-fmt">{exportFmt}</span>
              </div>
              <div className="feat-frame-shot-row">
                <span>Capture</span>
                <strong>64.8 ms</strong>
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
          <p>Wrap captures in ten built-in mesh presets with rounded corners and export PNG, JPEG, or WebP.</p>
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

export function WorkflowVisualGrid() {
  const gridRef = useRef<HTMLDivElement | null>(null);
  const visible = useShowcaseActive(gridRef);

  const [ocrPhase, setOcrPhase] = useState<'idle' | 'scanning' | 'copied'>('copied');
  const [hookStep, setHookStep] = useState(0);
  const [hookPaused, setHookPaused] = useState(false);

  // Card 7: Periodic OCR scan sweep -> copied confirmation while visible.
  useEffect(() => {
    if (!visible) return;
    let t1: ReturnType<typeof setTimeout> | null = null;
    let t2: ReturnType<typeof setTimeout> | null = null;

    const runCycle = () => {
      setOcrPhase('scanning');
      t1 = setTimeout(() => setOcrPhase('copied'), 950);
      t2 = setTimeout(() => setOcrPhase('idle'), 2600);
    };

    runCycle();
    const id = setInterval(runCycle, 3200);
    return () => {
      clearInterval(id);
      if (t1) clearTimeout(t1);
      if (t2) clearTimeout(t2);
    };
  }, [visible]);

  // Card 8: Step light sequentially across Capture -> after {file} -> URL copied.
  useEffect(() => {
    if (!visible || hookPaused) return;
    const id = setInterval(() => {
      setHookStep((s) => (s + 1) % 3);
    }, 1050);
    return () => clearInterval(id);
  }, [visible, hookPaused]);

  const ocrScanned = ocrPhase === 'scanning' || ocrPhase === 'copied';

  return (
    <div ref={gridRef} className="feat-grid">
      {/* Card 7: Offline OCR */}
      <div className="feat-card">
        <div className="feat-stage feat-stage-dots">
          <div className={`feat-ocr-visual${ocrPhase === 'scanning' ? ' is-sweeping' : ''}`}>
            <span className="feat-ocr-beam" aria-hidden="true" />
            <div className="feat-ocr-caption">Captured image · Windows (0.1.9)</div>
            <div className={`feat-ocr-line${ocrScanned ? ' is-scanned' : ''}`}>
              <span>enquadre 0.1.9</span>
              <span>64.8 ms</span>
              <span>1.2 MiB</span>
            </div>
            <div className={`feat-ocr-line${ocrScanned ? ' is-scanned' : ''}`}>
              <span>ksnip 1.10</span>
              <span>120.6 ms</span>
              <span>10.0 MiB</span>
            </div>
          </div>
          <div className="feat-ocr-footer">
            <button
              type="button"
              className={`feat-chip${ocrPhase === 'copied' ? ' is-on' : ''}`}
              onClick={() => {
                setOcrPhase('scanning');
                setTimeout(() => setOcrPhase('copied'), 750);
              }}
            >
              <MaskIcon name={ocrPhase === 'copied' ? 'tick.svg' : 'scan-text.svg'} size={12} />
              <span>
                {ocrPhase === 'copied'
                  ? 'Text copied'
                  : ocrPhase === 'scanning'
                    ? 'Scanning...'
                    : 'Ctrl+Shift+C'}
              </span>
            </button>
            <span className="feat-quiet-tag">System OCR · Optional PaddleOCR</span>
          </div>
        </div>
        <div className="feat-meta">
          <h3>Offline text recognition</h3>
          <p>Extract text from any capture locally without sending images off your machine.</p>
        </div>
      </div>

      {/* Card 8: After-capture shell hook */}
      <div
        className="feat-card"
        onMouseEnter={() => setHookPaused(true)}
        onMouseLeave={() => setHookPaused(false)}
      >
        <div className="feat-stage feat-stage-center">
          <div className="feat-pipeline">
            <span className={`feat-node${hookStep === 0 ? ' is-step-active' : ''}`}>Capture</span>
            <span className="feat-arrow" aria-hidden="true">-&gt;</span>
            <span className={`feat-node${hookStep === 1 ? ' is-step-active' : ''}`}>after &#123;file&#125;</span>
            <span className="feat-arrow" aria-hidden="true">-&gt;</span>
            <span className={`enq-panel feat-node is-accent${hookStep === 2 ? ' is-step-active' : ''}`}>
              URL copied
            </span>
          </div>
          <div className="feat-hook-cmd">
            <CopyCommand
              command="after curl -s -F file=@{file} https://example.com/upload"
              label="Copy after-capture hook"
            />
          </div>
        </div>
        <div className="feat-meta">
          <h3>After-capture shell hook</h3>
          <p>Wire your own upload script in settings.txt; printed links copy straight to your clipboard.</p>
        </div>
      </div>
    </div>
  );
}
