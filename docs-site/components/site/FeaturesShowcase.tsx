'use client';

import { useState } from 'react';
import { FRAME_PRESETS } from '@/lib/site/enquadreEngine';
import { CopyCommand } from './SitePrimitives';

function MaskIcon({ name, size = 14, className = '' }: { name: string; size?: number; className?: string }) {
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

const FEATURED_PRESET_INDICES = [4, 0, 2, 3, 6, 8] as const;

export function CaptureVisualGrid() {
  const [snapMode, setSnapMode] = useState<'pane' | 'window' | 'custom'>('pane');
  const [quickMode, setQuickMode] = useState<'copy' | 'save' | 'delay'>('copy');

  const snapRect =
    snapMode === 'pane'
      ? { left: '34%', top: '24%', width: '58%', height: '62%', label: '728 × 440' }
      : snapMode === 'window'
        ? { left: '7%', top: '12%', width: '86%', height: '78%', label: '1120 × 680' }
        : { left: '22%', top: '34%', width: '50%', height: '42%', label: '480 × 240' };

  return (
    <div className="feat-grid">
      {/* Card 1: Window & region snapping */}
      <div className="feat-card">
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
                onClick={() => setSnapMode(id)}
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
                onClick={() => setQuickMode(id)}
              >
                {label}
              </button>
            ))}
          </div>

          <div className="feat-flow-stage">
            {quickMode === 'delay' ? (
              <div className="feat-delay-visual">
                <div className="feat-dropdown-mock">
                  <span className="feat-dd-item">File</span>
                  <span className="feat-dd-item is-hl">Export as PNG...</span>
                  <span className="feat-dd-item">Preferences</span>
                </div>
                <div className="enq-panel feat-countdown-pill">3</div>
              </div>
            ) : (
              <div className="feat-pipeline">
                <span className="feat-node">Release drag</span>
                <span className="feat-arrow" aria-hidden="true">-&gt;</span>
                <span className="enq-panel feat-node is-accent">
                  <MaskIcon name={quickMode === 'copy' ? 'tick.svg' : 'download.svg'} size={13} className="enq-ic-accent" />
                  <span>{quickMode === 'copy' ? 'Copied to clipboard' : '2026-12-01_14-20.png'}</span>
                </span>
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
  const [redactMode, setRedactMode] = useState<'pixelate' | 'blur' | 'black' | 'spotlight'>('pixelate');
  const [presetIdx, setPresetIdx] = useState<number>(4);
  const [exportFmt, setExportFmt] = useState<'PNG' | 'JPEG' | 'WebP'>('PNG');

  const activePreset = FRAME_PRESETS[presetIdx] ?? FRAME_PRESETS[4];

  return (
    <div className="feat-grid">
      {/* Card 3: Editable vector annotations */}
      <div className="feat-card">
        <div className="feat-stage feat-stage-dots">
          <div className="enq-panel feat-mini-dock">
            {['select.svg', 'pen.svg', 'highlight.svg', 'arrow.svg', 'rectangle.svg', 'text.svg', 'step.svg'].map(
              (ic, i) => (
                <span key={ic} className={`feat-dock-ic${i === 3 ? ' is-on' : ''}`}>
                  <MaskIcon name={ic} size={13} />
                </span>
              )
            )}
          </div>

          <div className="feat-vector-canvas">
            <svg viewBox="0 0 280 120" className="feat-vector-svg" aria-hidden="true">
              <rect x="14" y="12" width="252" height="96" rx="7" fill="#1e1e23" stroke="rgba(255,255,255,0.08)" />
              <rect x="28" y="26" width="96" height="8" rx="3" fill="rgba(255,255,255,0.16)" />
              <rect x="28" y="45" width="160" height="16" rx="3" fill="rgba(255,204,0,0.22)" />
              <rect x="32" y="50" width="128" height="6" rx="2" fill="#e4e4ec" />
              <rect x="28" y="72" width="110" height="22" rx="4" fill="none" stroke="#0a84ff" strokeWidth="2" />
              <rect x="36" y="80" width="76" height="6" rx="2" fill="rgba(255,255,255,0.22)" />
              {/* Crisp red arrow pointing to highlighted row */}
              <line x1="226" y1="88" x2="188" y2="57" stroke="#ff3b30" strokeWidth="2.6" strokeLinecap="round" />
              <polygon points="183,53 196,55 189,64" fill="#ff3b30" />
              {/* Numbered step badge */}
              <circle cx="236" cy="36" r="11" fill="#ff3b30" />
              <text x="236" y="40" textAnchor="middle" fill="#ffffff" fontSize="11" fontWeight="700">1</text>
              <circle cx="152" cy="83" r="11" fill="#ff3b30" />
              <text x="152" y="87" textAnchor="middle" fill="#ffffff" fontSize="11" fontWeight="700">2</text>
            </svg>
          </div>
        </div>
        <div className="feat-meta">
          <h3>Editable vector tools</h3>
          <p>Arrows, pen, highlight, rectangles, text, and numbered steps stay selectable until export.</p>
        </div>
      </div>

      {/* Card 4: Redact & spotlight */}
      <div className="feat-card">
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
                onClick={() => setRedactMode(id)}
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
      <div className="feat-card">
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
                    onClick={() => setPresetIdx(idx)}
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
      <div className="feat-card">
        <div className="feat-stage feat-stage-dots">
          <div className="feat-crop-visual">
            <div className="feat-crop-dim-frame">
              <div className="feat-crop-active">
                <span className="feat-crop-corner tl" />
                <span className="feat-crop-corner tr" />
                <span className="feat-crop-corner bl" />
                <span className="feat-crop-corner br" />
                <span className="feat-crop-tag">16:9</span>
              </div>
            </div>
          </div>
          <div className="feat-mini-controls">
            <span className="feat-chip is-on">Free · 1:1 · 16:9</span>
            <span className="feat-chip">
              <MaskIcon name="rotate.svg" size={12} /> 90°
            </span>
            <span className="feat-chip">
              <MaskIcon name="flip.svg" size={12} /> Flip
            </span>
            <span className="feat-chip">Ctrl+V layer</span>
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
  const [ocrCopied, setOcrCopied] = useState(false);

  return (
    <div className="feat-grid">
      {/* Card 7: Offline OCR */}
      <div className="feat-card">
        <div className="feat-stage feat-stage-dots">
          <div className="feat-ocr-visual">
            <div className="feat-ocr-caption">Windows benchmark (0.1.9)</div>
            <div className="feat-ocr-line is-scanned">
              <span>enquadre 0.1.9</span>
              <span>64.8 ms</span>
              <span>1.2 MiB</span>
            </div>
            <div className="feat-ocr-line is-scanned">
              <span>ksnip 1.10</span>
              <span>120.6 ms</span>
              <span>10.0 MiB</span>
            </div>
          </div>
          <div className="feat-ocr-footer">
            <button
              type="button"
              className={`feat-chip${ocrCopied ? ' is-on' : ''}`}
              onClick={() => setOcrCopied((v) => !v)}
            >
              <MaskIcon name={ocrCopied ? 'tick.svg' : 'scan-text.svg'} size={12} />
              <span>{ocrCopied ? 'Copied text' : 'Ctrl+Shift+C'}</span>
            </button>
            <span className="feat-quiet-tag">System OCR · Optional PaddleOCR (32 MB)</span>
          </div>
        </div>
        <div className="feat-meta">
          <h3>Offline text recognition</h3>
          <p>Extract text from any capture locally without sending images off your machine.</p>
        </div>
      </div>

      {/* Card 8: After-capture shell hook */}
      <div className="feat-card">
        <div className="feat-stage feat-stage-center">
          <div className="feat-pipeline">
            <span className="feat-node">Copy / Save</span>
            <span className="feat-arrow" aria-hidden="true">-&gt;</span>
            <span className="feat-node">after &#123;file&#125;</span>
            <span className="feat-arrow" aria-hidden="true">-&gt;</span>
            <span className="enq-panel feat-node is-accent">URL copied</span>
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
