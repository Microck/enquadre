'use client';

import { useState } from 'react';

type TabKey = 'snap' | 'annotate' | 'ocr' | 'hook' | 'quick';

const TABS: { key: TabKey; label: string; caption: string }[] = [
  {
    key: 'snap',
    label: 'Snap and region',
    caption:
      'Hover over any window or inner pane to highlight it with the 1 px #e07a95 outline, click to snap, or drag a custom region with the pixel magnifier.',
  },
  {
    key: 'annotate',
    label: 'Annotate',
    caption:
      'Every drawing stays editable until you copy or save. Select any shape to move, resize, restyle, reorder, duplicate, or delete it.',
  },
  {
    key: 'ocr',
    label: 'OCR',
    caption:
      'Press Ctrl+Shift+C (Cmd+Shift+C on macOS) to copy text from any capture using system OCR or the optional offline PaddleOCR download.',
  },
  {
    key: 'hook',
    label: 'After capture',
    caption:
      'Run your own command after every copy or save with {file} as the image path. When the command prints a URL, enquadre copies the link.',
  },
  {
    key: 'quick',
    label: 'Quick actions',
    caption:
      'Quick copy and quick save skip the floating bar and finish the moment you release the mouse button. Add a 1 to 10 second delay to capture open menus.',
  },
];

function MaskIcon({ name, size = 15, color }: { name: string; size?: number; color?: string }) {
  return (
    <span
      className="app-ic"
      aria-hidden="true"
      style={{
        width: size,
        height: size,
        color,
        WebkitMaskImage: `url(/app-icons/${name})`,
        maskImage: `url(/app-icons/${name})`,
      }}
    />
  );
}

export function FeaturesShowcase() {
  const [active, setActive] = useState<TabKey>('snap');
  const [snappedTarget, setSnappedTarget] = useState<'window' | 'pane' | 'region'>('pane');
  const [quickMode, setQuickMode] = useState<'bar' | 'copy' | 'save' | 'delay'>('copy');
  const [ocrCopied, setOcrCopied] = useState(false);

  const current = TABS.find((t) => t.key === active) ?? TABS[0];

  return (
    <div>
      <div className="docs-tabs" role="tablist" aria-label="Feature previews">
        {TABS.map((tab) => (
          <button
            key={tab.key}
            type="button"
            role="tab"
            aria-selected={active === tab.key}
            onClick={() => setActive(tab.key)}
          >
            {tab.label}
          </button>
        ))}
      </div>

      <div className="demo-frame" role="tabpanel" aria-label={current.label}>
        <div
          style={{
            padding: '18px',
            background: '#171719',
            color: '#fafafa',
            display: 'flex',
            flexDirection: 'column',
            gap: '14px',
          }}
        >
          {active === 'snap' ? (
            <>
              <div style={{ display: 'flex', gap: '6px', flexWrap: 'wrap', alignItems: 'center', justifyContent: 'space-between' }}>
                <div style={{ display: 'flex', gap: '6px', flexWrap: 'wrap' }}>
                  {(['pane', 'window', 'region'] as const).map((target) => (
                    <button
                      key={target}
                      type="button"
                      onClick={() => setSnappedTarget(target)}
                      className={`enq-opt-chip${snappedTarget === target ? ' is-on' : ''}`}
                    >
                      {target === 'pane'
                        ? 'Inner pane'
                        : target === 'window'
                          ? 'Full window'
                          : 'Custom region'}
                    </button>
                  ))}
                </div>
                <span
                  className="enq-panel"
                  style={{
                    height: 24,
                    padding: '0 8px',
                    borderRadius: 7,
                    display: 'inline-flex',
                    alignItems: 'center',
                    fontFamily: 'var(--docs-mono)',
                    fontSize: 12,
                    color: '#ababb4',
                  }}
                >
                  {snappedTarget === 'pane'
                    ? '720 × 440'
                    : snappedTarget === 'window'
                      ? '960 × 580'
                      : '416 × 172'}
                </span>
              </div>

              <div
                style={{
                  background: '#1c1c1f',
                  borderRadius: 8,
                  outline: snappedTarget === 'window' ? '1px solid #e07a95' : '1px solid rgba(128,128,138,0.22)',
                  padding: '12px',
                  display: 'grid',
                  gridTemplateColumns: '96px 1fr',
                  gap: '10px',
                }}
              >
                <div
                  style={{
                    background: '#141417',
                    borderRadius: 6,
                    padding: '8px',
                    fontSize: '11px',
                    color: '#82828d',
                  }}
                >
                  Sidebar
                </div>
                <div
                  style={{
                    background: '#141417',
                    outline: snappedTarget === 'pane' ? '1px solid #e07a95' : '1px solid rgba(255,255,255,0.05)',
                    borderRadius: 6,
                    padding: '10px',
                    position: 'relative',
                    fontSize: '12px',
                  }}
                >
                  <div style={{ fontWeight: 550, color: '#fafafa', marginBottom: 4 }}>
                    Main content pane
                  </div>
                  <div style={{ color: '#ababb4', fontSize: '11.5px' }}>
                    {snappedTarget === 'pane'
                      ? 'Snapped to innermost child pane via Win32 UIA / macOS AX.'
                      : snappedTarget === 'window'
                        ? 'Snapped to full window bounds.'
                        : 'Custom drag with 1 px arrow nudging and 11 x 11 pixel loupe.'}
                  </div>
                  {snappedTarget === 'region' ? (
                    <div
                      aria-hidden="true"
                      style={{
                        position: 'absolute',
                        inset: '6px 14px 6px 6px',
                        outline: '1px solid #e07a95',
                        background: 'rgba(224, 122, 149, 0.08)',
                      }}
                    />
                  ) : null}
                </div>
              </div>
            </>
          ) : null}

          {active === 'annotate' ? (
            <div style={{ display: 'flex', flexDirection: 'column', gap: '12px' }}>
              <div
                style={{
                  display: 'flex',
                  justifyContent: 'space-between',
                  alignItems: 'center',
                  fontSize: '12px',
                  color: '#ababb4',
                }}
              >
                <span>Separate GPUI process (exits on close)</span>
                <span style={{ fontFamily: 'var(--docs-mono)', color: '#e07a95' }}>
                  PNG / JPEG / WebP
                </span>
              </div>
              <div
                className="enq-panel"
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  gap: 2,
                  padding: 4,
                  borderRadius: 10,
                  overflowX: 'auto',
                }}
              >
                {[
                  ['select.svg', '1'],
                  ['pen.svg', '2'],
                  ['highlight.svg', '3'],
                  ['arrow.svg', '4'],
                  ['rectangle.svg', '5'],
                  ['text.svg', '6'],
                  ['redact.svg', '7'],
                  ['crop.svg', '8'],
                  ['frame.svg', '9'],
                  ['spotlight.svg', ''],
                  ['step.svg', ''],
                ].map(([ic, num]) => (
                  <span
                    key={ic}
                    className={`enq-tool-btn${ic === 'arrow.svg' ? ' is-active' : ''}`}
                    style={{ pointerEvents: 'none' }}
                  >
                    <MaskIcon name={ic} size={15} />
                    {num ? <span className="enq-tool-num">{num}</span> : null}
                  </span>
                ))}
              </div>
              <div
                style={{
                  display: 'grid',
                  gridTemplateColumns: 'repeat(auto-fit, minmax(115px, 1fr))',
                  gap: '8px',
                }}
              >
                {[
                  ['Arrow & pen', 'Shared color and stroke'],
                  ['Redact', 'Pixels, blur, or solid black'],
                  ['Crop', 'Free, 1:1, 4:3, 16:9, 9:16'],
                  ['Spotlight', 'Dims outside a focus box'],
                  ['Numbered step', 'Auto-incrementing badges'],
                  ['Frame', '10 mesh presets + shadow'],
                ].map(([title, desc]) => (
                  <div
                    key={title}
                    style={{
                      background: '#19191c',
                      border: '1px solid #2a2a2e',
                      borderRadius: '7px',
                      padding: '8px 10px',
                    }}
                  >
                    <div style={{ fontSize: '12px', fontWeight: 550, color: '#fafafa' }}>
                      {title}
                    </div>
                    <div style={{ fontSize: '11px', color: '#ababb4', marginTop: '2px' }}>
                      {desc}
                    </div>
                  </div>
                ))}
              </div>
            </div>
          ) : null}

          {active === 'ocr' ? (
            <div style={{ display: 'flex', flexDirection: 'column', gap: '10px' }}>
              <div
                style={{
                  background: '#131315',
                  border: '1px solid rgba(128,128,138,0.22)',
                  borderRadius: '8px',
                  padding: '12px',
                  fontFamily: 'var(--docs-mono)',
                  fontSize: '12px',
                  color: '#fafafa',
                }}
              >
                <div>enquadre 0.1.9 (Windows x64)</div>
                <div style={{ color: '#ababb4' }}>Capture median: 64.8 ms · Idle RAM: 1.2 MiB</div>
                <div style={{ color: '#e07a95' }}>Shortcut: Ctrl+Shift+C to copy recognized text</div>
              </div>
              <div
                style={{
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  flexWrap: 'wrap',
                  gap: '8px',
                }}
              >
                <span style={{ fontSize: '12px', color: '#ababb4' }}>
                  System OCR (Windows, macOS Vision, Tesseract) or offline PaddleOCR (~32 MB)
                </span>
                <button
                  type="button"
                  className="race-btn"
                  onClick={() => {
                    setOcrCopied(true);
                    setTimeout(() => setOcrCopied(false), 1600);
                  }}
                >
                  <MaskIcon name={ocrCopied ? 'tick.svg' : 'scan-text.svg'} size={14} />
                  <span>{ocrCopied ? 'Copied text' : 'Simulate Ctrl+Shift+C'}</span>
                </button>
              </div>
            </div>
          ) : null}

          {active === 'hook' ? (
            <div style={{ display: 'flex', flexDirection: 'column', gap: '10px' }}>
              <div
                style={{
                  background: '#131315',
                  border: '1px solid rgba(128,128,138,0.22)',
                  borderRadius: '8px',
                  padding: '12px',
                  fontFamily: 'var(--docs-mono)',
                  fontSize: '12px',
                  display: 'flex',
                  flexDirection: 'column',
                  gap: '8px',
                }}
              >
                <div style={{ color: '#82828d' }}>settings.txt</div>
                <div style={{ color: '#fafafa' }}>
                  after curl -s -F file=@{'{file}'} https://files.example.com/upload
                </div>
                <div
                  style={{
                    borderTop: '1px solid rgba(255,255,255,0.06)',
                    paddingTop: '8px',
                    color: '#e07a95',
                  }}
                >
                  stdout -&gt; https://files.example.com/i/20261201-capture.png (copied to clipboard)
                </div>
              </div>
              <div style={{ fontSize: '12px', color: '#ababb4' }}>
                Each run receives its own temporary PNG path so concurrent captures never overwrite one another.
              </div>
            </div>
          ) : null}

          {active === 'quick' ? (
            <div style={{ display: 'flex', flexDirection: 'column', gap: '12px' }}>
              <div style={{ display: 'flex', gap: '6px', flexWrap: 'wrap' }}>
                {[
                  ['bar', 'Standard bar'],
                  ['copy', 'Quick copy'],
                  ['save', 'Quick save'],
                  ['delay', 'Delay (3s)'],
                ].map(([key, label]) => (
                  <button
                    key={key}
                    type="button"
                    onClick={() => setQuickMode(key as typeof quickMode)}
                    className={`enq-opt-chip${quickMode === key ? ' is-on' : ''}`}
                  >
                    {label}
                  </button>
                ))}
              </div>
              <div
                style={{
                  background: '#131315',
                  border: '1px solid rgba(128,128,138,0.22)',
                  borderRadius: '8px',
                  padding: '12px',
                  fontSize: '13px',
                  color: '#d4d4dc',
                  display: 'flex',
                  alignItems: 'center',
                  justifyContent: 'space-between',
                  gap: '12px',
                  flexWrap: 'wrap',
                }}
              >
                <span style={{ flex: 1, minWidth: 220 }}>
                  {quickMode === 'bar'
                    ? 'Release the mouse button to reveal Copy, Save, and Edit beneath the selection. Press Enter for Copy or Tab across buttons.'
                    : quickMode === 'copy'
                      ? 'Release the mouse button and the selection copies immediately to your clipboard with no action bar. Assign it to your main shortcut or a second chord.'
                      : quickMode === 'save'
                        ? 'Release the mouse button to write a timestamped PNG straight to your save folder without a file dialog. Duplicate seconds get a (2) suffix.'
                        : 'Shows a 40 x 40 countdown panel beside your pointer before freezing the screen, giving you time to open dropdown menus or tooltips.'}
                </span>
                {quickMode === 'delay' ? (
                  <span
                    className="enq-panel"
                    style={{
                      width: 40,
                      height: 40,
                      borderRadius: 12,
                      display: 'inline-flex',
                      alignItems: 'center',
                      justifyContent: 'center',
                      fontFamily: 'var(--docs-mono)',
                      fontSize: 18,
                      color: '#fafafa',
                      flexShrink: 0,
                    }}
                  >
                    3
                  </span>
                ) : null}
              </div>
            </div>
          ) : null}
        </div>
      </div>

      <p className="docs-caption">{current.caption}</p>
    </div>
  );
}
