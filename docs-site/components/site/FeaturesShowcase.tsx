'use client';

import { useState } from 'react';
import { Check, Copy, Terminal } from 'lucide-react';

type TabKey = 'snap' | 'annotate' | 'ocr' | 'hook' | 'quick';

const TABS: { key: TabKey; label: string; caption: string }[] = [
  {
    key: 'snap',
    label: 'Snap and region',
    caption:
      'Hover over any window or inner pane to highlight it, click to snap, or drag a custom region with a pixel magnifier.',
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
            background: active === 'annotate' ? '#131315' : '#f6f5f4',
            color: active === 'annotate' ? '#fafafa' : '#333333',
            display: 'flex',
            flexDirection: 'column',
            justifyContent: 'flex-start',
            gap: '14px',
          }}
        >
          {active === 'snap' ? (
            <>
              <div style={{ display: 'flex', gap: '6px', flexWrap: 'wrap' }}>
                {(['pane', 'window', 'region'] as const).map((target) => (
                  <button
                    key={target}
                    type="button"
                    onClick={() => setSnappedTarget(target)}
                    style={{
                      padding: '4px 10px',
                      borderRadius: '6px',
                      fontSize: '12px',
                      fontWeight: 500,
                      background: snappedTarget === target ? '#111111' : '#ffffff',
                      color: snappedTarget === target ? '#ffffff' : '#555555',
                      border: '1px solid rgba(0,0,0,0.08)',
                    }}
                  >
                    {target === 'pane'
                      ? 'Inner pane'
                      : target === 'window'
                        ? 'Full window'
                        : 'Custom region'}
                  </button>
                ))}
              </div>
              <div
                style={{
                  background: '#ffffff',
                  borderRadius: '8px',
                  border:
                    snappedTarget === 'window'
                      ? '2px solid #a43459'
                      : '1px solid rgba(0,0,0,0.08)',
                  padding: '12px',
                  display: 'grid',
                  gridTemplateColumns: '90px 1fr',
                  gap: '10px',
                }}
              >
                <div
                  style={{
                    background: '#f5f5f3',
                    borderRadius: '5px',
                    padding: '8px',
                    fontSize: '11px',
                    color: '#737373',
                  }}
                >
                  Sidebar
                </div>
                <div
                  style={{
                    background:
                      snappedTarget === 'pane' ? 'rgba(164, 52, 89, 0.06)' : '#fafaf9',
                    border:
                      snappedTarget === 'pane'
                        ? '1.5px solid #a43459'
                        : '1px solid rgba(0,0,0,0.06)',
                    borderRadius: '5px',
                    padding: '10px',
                    position: 'relative',
                    fontSize: '12px',
                  }}
                >
                  <div style={{ fontWeight: 550, color: '#222', marginBottom: '4px' }}>
                    Main content pane
                  </div>
                  <div style={{ color: '#737373', fontSize: '11px' }}>
                    {snappedTarget === 'pane'
                      ? 'Snapped to inner pane (720 x 440)'
                      : snappedTarget === 'window'
                        ? 'Snapped to full window (960 x 580)'
                        : 'Dragged custom region with 1 px arrow nudging (416 x 172)'}
                  </div>
                  {snappedTarget === 'region' ? (
                    <div
                      aria-hidden="true"
                      style={{
                        position: 'absolute',
                        inset: '6px 14px 6px 6px',
                        border: '1.5px dashed #a43459',
                        background: 'rgba(164, 52, 89, 0.07)',
                        borderRadius: '3px',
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
                  ['Frame', '10 backgrounds + shadow'],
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
                  background: '#ffffff',
                  border: '1px solid rgba(0,0,0,0.08)',
                  borderRadius: '8px',
                  padding: '12px',
                  fontFamily: 'var(--docs-mono)',
                  fontSize: '12px',
                  color: '#222222',
                }}
              >
                <div>enquadre 0.1.8 (Windows x64)</div>
                <div style={{ color: '#737373' }}>Capture median: 94 ms · Idle RAM: 1.2 MB</div>
                <div>Shortcut: Ctrl+Shift+C to copy recognized text</div>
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
                <span style={{ fontSize: '12px', color: '#737373' }}>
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
                  {ocrCopied ? <Check size={12} aria-hidden="true" /> : <Copy size={12} aria-hidden="true" />}
                  <span>{ocrCopied ? 'Copied text' : 'Simulate Ctrl+Shift+C'}</span>
                </button>
              </div>
            </div>
          ) : null}

          {active === 'hook' ? (
            <div style={{ display: 'flex', flexDirection: 'column', gap: '10px' }}>
              <div
                style={{
                  background: '#ffffff',
                  border: '1px solid rgba(0,0,0,0.08)',
                  borderRadius: '8px',
                  padding: '12px',
                  fontFamily: 'var(--docs-mono)',
                  fontSize: '12px',
                  display: 'flex',
                  flexDirection: 'column',
                  gap: '8px',
                }}
              >
                <div style={{ display: 'flex', alignItems: 'center', gap: '6px', color: '#737373' }}>
                  <Terminal size={13} aria-hidden="true" />
                  <span>settings.txt</span>
                </div>
                <div style={{ color: '#111111' }}>
                  after curl -s -F file=@{'{file}'} https://files.example.com/upload
                </div>
                <div style={{ borderTop: '1px solid rgba(0,0,0,0.06)', paddingTop: '8px', color: '#a43459' }}>
                  stdout -&gt; https://files.example.com/i/20261201-capture.png (copied to clipboard)
                </div>
              </div>
              <div style={{ fontSize: '12px', color: '#737373' }}>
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
                    style={{
                      padding: '4px 10px',
                      borderRadius: '6px',
                      fontSize: '12px',
                      fontWeight: 500,
                      background: quickMode === key ? '#111111' : '#ffffff',
                      color: quickMode === key ? '#ffffff' : '#555555',
                      border: '1px solid rgba(0,0,0,0.08)',
                    }}
                  >
                    {label}
                  </button>
                ))}
              </div>
              <div
                style={{
                  background: '#ffffff',
                  border: '1px solid rgba(0,0,0,0.08)',
                  borderRadius: '8px',
                  padding: '12px',
                  fontSize: '13px',
                  color: '#333333',
                }}
              >
                {quickMode === 'bar'
                  ? 'Release the mouse button to reveal Copy, Save, and Edit beneath the selection. Press Enter to activate Copy or Tab to move across actions.'
                  : quickMode === 'copy'
                    ? 'Release the mouse button and the selection copies immediately to your clipboard with no action bar. Assign it to your main shortcut or a second chord.'
                    : quickMode === 'save'
                      ? 'Release the mouse button to write a timestamped PNG straight to your save folder without a file dialog. Duplicate seconds automatically get a (2) suffix.'
                      : 'Starts a 1 to 10 second countdown beside the cursor before freezing the screen, giving you time to open dropdown menus or hover tooltips.'}
              </div>
            </div>
          ) : null}
        </div>
      </div>

      <p className="docs-caption">{current.caption}</p>
    </div>
  );
}
