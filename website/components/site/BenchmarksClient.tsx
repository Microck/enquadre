'use client';

import { useEffect, useLayoutEffect, useRef, useState } from 'react';
import { ArrowDown, ArrowUp, Play, RotateCcw } from 'lucide-react';
import {
  LINUX_BENCH,
  MAC_BENCH,
  WINDOWS_BENCH,
  detectVisitorPlatform,
  type LinuxBenchRow,
  type MacBenchRow,
  type PlatformKey,
  type WindowsBenchRow,
} from '@/lib/site/data';
type SortDir = 'asc' | 'desc';

interface RaceEntry {
  key: string;
  tool: string;
  version: string;
  logo: string;
  isEnquadre?: boolean;
  ms: number;
  msLabel: string;
  idleLabel: string;
}

function getRaceEntries(platform: PlatformKey, compact: boolean): RaceEntry[] {
  const entries: RaceEntry[] =
    platform === 'windows'
      ? (compact ? WINDOWS_BENCH.filter((r) => r.featured) : WINDOWS_BENCH).map((r) => ({
          key: `win-${r.tool}-${r.version}`,
          tool: r.tool,
          version: r.version,
          logo: r.logo,
          isEnquadre: r.isEnquadre,
          ms: r.captureMs,
          msLabel: r.captureLabel,
          idleLabel: r.idleLabel,
        }))
      : platform === 'macos'
        ? MAC_BENCH.map((r) => ({
            key: `mac-${r.tool}-${r.version}`,
            tool: r.tool,
            version: r.version,
            logo: r.logo,
            isEnquadre: r.isEnquadre,
            ms: r.captureMs,
            msLabel: r.captureLabel,
            idleLabel: r.idleLabel,
          }))
        : LINUX_BENCH.map((r) => ({
            key: `lin-${r.tool}-${r.version}`,
            tool: r.tool,
            version: r.version,
            logo: r.logo,
            isEnquadre: r.isEnquadre,
            ms: r.captureMs,
            msLabel: r.captureLabel,
            idleLabel: r.idleLabel,
          }));
  return entries.sort((a, b) => a.ms - b.ms);
}

/**
 * Glides a container's height when `key` changes, so the content below it slides to its new
 * place instead of jumping when a platform tab swaps in a longer or shorter list. Call
 * `captureHeight()` in the event handler right before the state change: the old height can
 * only be read before React commits. Changes without a capture (the initial platform
 * detection) stay instant. Height is a layout property, but this is one small box per
 * switch, the same trade an accordion makes.
 */
function useHeightTween<T extends HTMLElement>(key: unknown) {
  const ref = useRef<T>(null);
  const fromHeight = useRef<number | null>(null);

  useLayoutEffect(() => {
    const el = ref.current;
    const from = fromHeight.current;
    fromHeight.current = null;
    if (!el || from === null) return;

    const to = el.offsetHeight;
    if (from === to || matchMedia('(prefers-reduced-motion: reduce)').matches) return;

    // Clip only vertically while the box is shorter than its content so rows don't spill over
    // the caption or next section; `.table-scroll` intentionally bleeds 0.5rem past this box
    // horizontally for the highlighted row's rounded padding.
    el.style.overflowY = 'clip';
    const animation = el.animate([{ height: `${from}px` }, { height: `${to}px` }], {
      duration: 250,
      easing: 'cubic-bezier(0.23, 1, 0.32, 1)',
    });
    let active = true;
    const clear = () => {
      if (!active) return;
      active = false;
      el.style.overflowY = '';
    };
    animation.onfinish = clear;
    animation.oncancel = clear;
    return () => {
      clear();
      animation.cancel();
    };
  }, [key]);

  const captureHeight = () => {
    if (ref.current) fromHeight.current = ref.current.offsetHeight;
  };

  return { ref, captureHeight };
}

export function SpeedRace({ compact = false }: { compact?: boolean }) {
  const [platform, setPlatform] = useState<PlatformKey>('windows');
  const [slowdown, setSlowdown] = useState<1 | 4 | 8>(4);
  const [elapsedMs, setElapsedMs] = useState<number | null>(null);
  const [racing, setRacing] = useState(false);
  const rafRef = useRef<number | null>(null);
  const raceHeight = useHeightTween<HTMLDivElement>(platform);

  const entries = getRaceEntries(platform, compact);
  const maxMs = Math.max(...entries.map((e) => e.ms));

  useEffect(() => {
    setPlatform(detectVisitorPlatform());
    return () => {
      if (rafRef.current !== null) cancelAnimationFrame(rafRef.current);
    };
  }, []);

  const stopRace = () => {
    if (rafRef.current !== null) {
      cancelAnimationFrame(rafRef.current);
      rafRef.current = null;
    }
    setRacing(false);
    setElapsedMs(null);
  };

  const handlePlatformChange = (next: PlatformKey) => {
    stopRace();
    if (next === platform) return;
    raceHeight.captureHeight();
    setPlatform(next);
  };

  const startRace = () => {
    if (rafRef.current !== null) cancelAnimationFrame(rafRef.current);
    if (
      typeof window !== 'undefined' &&
      window.matchMedia('(prefers-reduced-motion: reduce)').matches
    ) {
      setRacing(false);
      setElapsedMs(null);
      return;
    }
    setRacing(true);
    setElapsedMs(0);
    const start = performance.now();

    const tick = (now: number) => {
      const virtualMs = (now - start) / slowdown;
      if (virtualMs >= maxMs) {
        setElapsedMs(maxMs);
        setRacing(false);
        rafRef.current = null;
        return;
      }
      setElapsedMs(virtualMs);
      rafRef.current = requestAnimationFrame(tick);
    };

    rafRef.current = requestAnimationFrame(tick);
  };

  return (
    <div>
      <div className="race-controls">
        <div className="docs-tabs" role="tablist" aria-label="Benchmark platform" style={{ marginBottom: 0 }}>
          {(
            [
              ['windows', 'Windows'],
              ['macos', 'macOS'],
              ['linux', 'Linux'],
            ] as const
          ).map(([key, label]) => (
            <button
              key={key}
              type="button"
              role="tab"
              aria-selected={platform === key}
              onClick={() => handlePlatformChange(key)}
            >
              {label}
            </button>
          ))}
        </div>

        <div className="race-actions">
          <div className="race-speed-group" role="group" aria-label="Race speed">
            {([1, 4, 8] as const).map((factor) => (
              <button
                key={factor}
                type="button"
                className="race-speed-btn"
                aria-pressed={slowdown === factor}
                onClick={() => setSlowdown(factor)}
                title={factor === 1 ? 'Real time' : `${factor}x slower`}
              >
                {factor === 1 ? '1x' : `1/${factor}x`}
              </button>
            ))}
          </div>

          <button type="button" className="race-btn" onClick={startRace}>
            {elapsedMs !== null && !racing ? (
              <RotateCcw size={12} aria-hidden="true" />
            ) : (
              <Play size={12} aria-hidden="true" />
            )}
            <span data-width-label="Race them">{racing ? 'Restart' : 'Race them'}</span>
          </button>
        </div>
      </div>

      <div ref={raceHeight.ref} className="race-list" role="region" aria-label="Capture screen latency comparison">
        {entries.map((entry) => {
          const shownMs = elapsedMs === null ? entry.ms : Math.min(elapsedMs, entry.ms);
          const pct = Math.max(2, (shownMs / maxMs) * 100);
          const displayLabel =
            elapsedMs === null || elapsedMs >= entry.ms
              ? entry.msLabel
              : `${Math.round(shownMs)} ms`;
          return (
            <div
              key={entry.key}
              className={`race-row${entry.isEnquadre ? ' is-enquadre' : ''}`}
            >
              <span className="tool-cell">
                <img src={entry.logo} alt="" width={16} height={16} />
                <span>{entry.tool === 'ShareX' ? `ShareX ${entry.version}` : entry.tool}</span>
              </span>
              <div className="race-track" aria-hidden="true">
                <div className="race-fill" style={{ transform: `scaleX(${(pct / 100).toFixed(4)})` }} />
              </div>
              <span className="race-ms">{displayLabel}</span>
              <span className="race-idle">{entry.idleLabel}</span>
            </div>
          );
        })}
      </div>

      <p className="docs-caption">
        {platform === 'windows'
          ? 'Windows 11 Pro · Snapdragon X Elite'
          : platform === 'macos'
            ? 'macOS Arm64 · Apple Silicon VM'
            : 'Debian 13 VM · X11'}
      </p>
    </div>
  );
}

function compareNullable(a: number | null, b: number | null, dir: SortDir): number {
  if (a === null && b === null) return 0;
  if (a === null) return 1;
  if (b === null) return -1;
  return dir === 'asc' ? a - b : b - a;
}

function SortButton({
  label,
  active,
  dir,
  onClick,
}: {
  label: string;
  active: boolean;
  dir: SortDir;
  onClick: () => void;
}) {
  return (
    <button type="button" className="sort-btn" data-active={active} onClick={onClick}>
      <span>{label}</span>
      {active ? (
        dir === 'asc' ? (
          <ArrowUp size={11} aria-hidden="true" />
        ) : (
          <ArrowDown size={11} aria-hidden="true" />
        )
      ) : null}
    </button>
  );
}

const EDITOR_COLUMNS = [
  { key: 'firstEditorMs', label: 'First open', unit: 'ms' },
  { key: 'editorOpenMs', label: 'Warm open', unit: 'ms' },
  { key: 'editingMb', label: 'Editing RAM', unit: 'MiB' },
  { key: 'afterCloseMb', label: 'After closing', unit: 'MiB' },
] as const;

type EditorColumn = 'tool' | (typeof EDITOR_COLUMNS)[number]['key'];

function UnixEditorTable({ rows, column, direction, sortBy }: {
  rows: (MacBenchRow | LinuxBenchRow)[];
  column: EditorColumn;
  direction: SortDir;
  sortBy: (column: EditorColumn) => void;
}) {
  const best = Object.fromEntries(
    EDITOR_COLUMNS.map(({ key }) => [key, Math.min(...rows.map(row => row[key] ?? Infinity))]),
  );
  const sorted = [...rows].sort((a, b) => {
    if (column === 'tool') {
      const order = a.tool.localeCompare(b.tool);
      return direction === 'asc' ? order : -order;
    }
    return compareNullable(a[column], b[column], direction);
  });

  return (
    <>
      <h3 style={{ marginTop: '1.75rem' }}>Editor speed and memory</h3>
      <div className="table-scroll">
        <table className="docs-reference-table">
          <thead>
            <tr>
              <th scope="col">
                <SortButton label="Tool" active={column === 'tool'} dir={direction} onClick={() => sortBy('tool')} />
              </th>
              {EDITOR_COLUMNS.map(({ key, label }) => (
                <th scope="col" className="num" key={key}>
                  <SortButton label={label} active={column === key} dir={direction} onClick={() => sortBy(key)} />
                </th>
              ))}
            </tr>
          </thead>
          <tbody>
            {sorted.map((row) => (
              <tr key={row.tool} className={row.isEnquadre ? 'row-enquadre' : undefined}>
                <td>
                  <span className="tool-cell">
                    <img src={row.logo} alt="" width={16} height={16} />
                    <span>{row.tool}</span>
                    <span className="tool-version">{row.version}</span>
                  </span>
                </td>
                {EDITOR_COLUMNS.map(({ key, unit }) => (
                  <td key={key} className={`num${row[key] === null ? ' cell-na' : row[key] === best[key] ? ' cell-best' : ''}`}>
                    {row[key] === null ? '-' : `${(Math.round(row[key] * 10) / 10).toFixed(1)} ${unit}`}
                  </td>
                ))}
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </>
  );
}

export function BenchmarkTables() {
  const [platform, setPlatform] = useState<PlatformKey>('windows');
  const tablesHeight = useHeightTween<HTMLDivElement>(platform);
  const selectPlatform = (next: PlatformKey) => {
    if (next === platform) return;
    tablesHeight.captureHeight();
    setPlatform(next);
  };

  useEffect(() => {
    setPlatform(detectVisitorPlatform());
  }, []);

  // Windows table 1: Capture latency and footprint
  const [winCapCol, setWinCapCol] = useState<
    'tool' | 'captureMs' | 'firstPressMs' | 'idleMb' | 'downloadMb'
  >('captureMs');
  const [winCapDir, setWinCapDir] = useState<SortDir>('asc');

  // Windows table 2: Editor speed, memory, and disk
  const [winEdCol, setWinEdCol] = useState<
    'tool' | 'editorOpenMs' | 'editingMb' | 'afterCloseMb' | 'diskMb'
  >('editorOpenMs');
  const [winEdDir, setWinEdDir] = useState<SortDir>('asc');

  // macOS table
  const [macCol, setMacCol] = useState<
    'tool' | 'captureMs' | 'firstPressMs' | 'idleMb' | 'downloadMb' | 'diskMb' | 'priceUsd'
  >('captureMs');
  const [macDir, setMacDir] = useState<SortDir>('asc');

  // Linux table
  const [linCol, setLinCol] = useState<
    'tool' | 'captureMs' | 'firstPressMs' | 'idleMb' | 'downloadMb' | 'diskMb'
  >('captureMs');
  const [linDir, setLinDir] = useState<SortDir>('asc');
  const [macEditorCol, setMacEditorCol] = useState<EditorColumn>('editorOpenMs');
  const [macEditorDir, setMacEditorDir] = useState<SortDir>('asc');
  const [linEditorCol, setLinEditorCol] = useState<EditorColumn>('editorOpenMs');
  const [linEditorDir, setLinEditorDir] = useState<SortDir>('asc');

  const toggleSort = <T extends string>(
    col: T,
    currentCol: T,
    currentDir: SortDir,
    setCol: (c: T) => void,
    setDir: (d: SortDir) => void,
  ) => {
    if (col === currentCol) {
      setDir(currentDir === 'asc' ? 'desc' : 'asc');
    } else {
      setCol(col);
      setDir('asc');
    }
  };

  const sortedWinCapture: WindowsBenchRow[] = [...WINDOWS_BENCH].sort((a, b) => {
    if (winCapCol === 'tool') {
      const cmp = a.tool.localeCompare(b.tool);
      return winCapDir === 'asc' ? cmp : -cmp;
    }
    return compareNullable(a[winCapCol], b[winCapCol], winCapDir);
  });

  const sortedWinEditor: WindowsBenchRow[] = [...WINDOWS_BENCH].sort((a, b) => {
    if (winEdCol === 'tool') {
      const cmp = a.tool.localeCompare(b.tool);
      return winEdDir === 'asc' ? cmp : -cmp;
    }
    return compareNullable(a[winEdCol], b[winEdCol], winEdDir);
  });

  const sortedMac: MacBenchRow[] = [...MAC_BENCH].sort((a, b) => {
    if (macCol === 'tool') {
      const cmp = a.tool.localeCompare(b.tool);
      return macDir === 'asc' ? cmp : -cmp;
    }
    return compareNullable(a[macCol], b[macCol], macDir);
  });

  const sortedLinux: LinuxBenchRow[] = [...LINUX_BENCH].sort((a, b) => {
    if (linCol === 'tool') {
      const cmp = a.tool.localeCompare(b.tool);
      return linDir === 'asc' ? cmp : -cmp;
    }
    return compareNullable(a[linCol], b[linCol], linDir);
  });

  return (
    <div>
      <div className="docs-tabs" role="tablist" aria-label="Select platform table">
        <button
          type="button"
          role="tab"
          aria-selected={platform === 'windows'}
          onClick={() => selectPlatform('windows')}
        >
          Windows (13 tools)
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={platform === 'macos'}
          onClick={() => selectPlatform('macos')}
        >
          macOS (3 tools)
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={platform === 'linux'}
          onClick={() => selectPlatform('linux')}
        >
          Linux (5 tools)
        </button>
      </div>

      <div ref={tablesHeight.ref}>
      {platform === 'windows' ? (
        <div role="tabpanel" aria-label="Windows benchmark results">
          <h3>Capture screen and idle footprint</h3>
          <div className="table-scroll">
            <table className="docs-reference-table">
              <thead>
                <tr>
                  <th scope="col">
                    <SortButton
                      label="Tool"
                      active={winCapCol === 'tool'}
                      dir={winCapDir}
                      onClick={() =>
                        toggleSort('tool', winCapCol, winCapDir, setWinCapCol, setWinCapDir)
                      }
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="Capture"
                      active={winCapCol === 'captureMs'}
                      dir={winCapDir}
                      onClick={() =>
                        toggleSort('captureMs', winCapCol, winCapDir, setWinCapCol, setWinCapDir)
                      }
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="First press"
                      active={winCapCol === 'firstPressMs'}
                      dir={winCapDir}
                      onClick={() =>
                        toggleSort(
                          'firstPressMs',
                          winCapCol,
                          winCapDir,
                          setWinCapCol,
                          setWinCapDir,
                        )
                      }
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="Idle RAM"
                      active={winCapCol === 'idleMb'}
                      dir={winCapDir}
                      onClick={() =>
                        toggleSort('idleMb', winCapCol, winCapDir, setWinCapCol, setWinCapDir)
                      }
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="Download"
                      active={winCapCol === 'downloadMb'}
                      dir={winCapDir}
                      onClick={() =>
                        toggleSort('downloadMb', winCapCol, winCapDir, setWinCapCol, setWinCapDir)
                      }
                    />
                  </th>
                </tr>
              </thead>
              <tbody>
                {sortedWinCapture.map((row) => (
                  <tr
                    key={`${row.tool}-${row.version}`}
                    className={row.isEnquadre ? 'row-enquadre' : undefined}
                  >
                    <td>
                      <span className="tool-cell">
                        <img src={row.logo} alt="" width={16} height={16} />
                        <span>{row.tool}</span>
                        <span className="tool-version">{row.version}</span>
                      </span>
                    </td>
                    <td className={`num${row.isEnquadre ? ' cell-best' : ''}`}>
                      {row.captureLabel}
                    </td>
                    <td className={`num${row.isEnquadre ? ' cell-best' : ''}`}>
                      {row.firstPressLabel}
                    </td>
                    <td className={`num${row.isEnquadre ? ' cell-best' : ''}`}>
                      {row.idleLabel}
                    </td>
                    <td
                      className={`num${
                        row.isEnquadre
                          ? ' cell-best'
                          : row.downloadMb === null
                            ? ' cell-na'
                            : ''
                      }`}
                    >
                      {row.downloadLabel}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>



          <h3 style={{ marginTop: '1.75rem' }}>Editor speed, editing memory, and disk</h3>
          <div className="table-scroll">
            <table className="docs-reference-table">
              <thead>
                <tr>
                  <th scope="col">
                    <SortButton
                      label="Tool"
                      active={winEdCol === 'tool'}
                      dir={winEdDir}
                      onClick={() =>
                        toggleSort('tool', winEdCol, winEdDir, setWinEdCol, setWinEdDir)
                      }
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="Editor opens"
                      active={winEdCol === 'editorOpenMs'}
                      dir={winEdDir}
                      onClick={() =>
                        toggleSort('editorOpenMs', winEdCol, winEdDir, setWinEdCol, setWinEdDir)
                      }
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="Editing RAM"
                      active={winEdCol === 'editingMb'}
                      dir={winEdDir}
                      onClick={() =>
                        toggleSort('editingMb', winEdCol, winEdDir, setWinEdCol, setWinEdDir)
                      }
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="After closing"
                      active={winEdCol === 'afterCloseMb'}
                      dir={winEdDir}
                      onClick={() =>
                        toggleSort('afterCloseMb', winEdCol, winEdDir, setWinEdCol, setWinEdDir)
                      }
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="Disk"
                      active={winEdCol === 'diskMb'}
                      dir={winEdDir}
                      onClick={() =>
                        toggleSort('diskMb', winEdCol, winEdDir, setWinEdCol, setWinEdDir)
                      }
                    />
                  </th>
                </tr>
              </thead>
              <tbody>
                {sortedWinEditor.map((row) => (
                  <tr
                    key={`ed-${row.tool}-${row.version}`}
                    className={row.isEnquadre ? 'row-enquadre' : undefined}
                  >
                    <td>
                      <span className="tool-cell">
                        <img src={row.logo} alt="" width={16} height={16} />
                        <span>{row.tool}</span>
                        <span className="tool-version">{row.version}</span>
                      </span>
                    </td>
                    <td
                      className={`num${
                        row.isEnquadre
                          ? ' cell-best'
                          : row.editorOpenMs === null
                            ? ' cell-na'
                            : ''
                      }`}
                    >
                      {row.editorOpenLabel}
                    </td>
                    <td className={`num${row.isEnquadre ? ' cell-best' : ''}`}>
                      {row.editingLabel}
                    </td>
                    <td
                      className={`num${
                        row.isEnquadre
                          ? ' cell-best'
                          : row.afterCloseMb === null
                            ? ' cell-na'
                            : ''
                      }`}
                    >
                      {row.afterCloseLabel}
                    </td>
                    <td className={`num${row.isEnquadre ? ' cell-best' : ''}`}>
                      {row.diskLabel}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <p className="docs-caption">
            Tools with a dash edit directly on the capture overlay.
          </p>
        </div>
      ) : null}

      {platform === 'macos' ? (
        <div role="tabpanel" aria-label="macOS benchmark results">
          <h3>Capture screen and idle footprint</h3>
          <div className="table-scroll">
            <table className="docs-reference-table">
              <thead>
                <tr>
                  <th scope="col">
                    <SortButton
                      label="Tool"
                      active={macCol === 'tool'}
                      dir={macDir}
                      onClick={() => toggleSort('tool', macCol, macDir, setMacCol, setMacDir)}
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="Capture"
                      active={macCol === 'captureMs'}
                      dir={macDir}
                      onClick={() => toggleSort('captureMs', macCol, macDir, setMacCol, setMacDir)}
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="First press"
                      active={macCol === 'firstPressMs'}
                      dir={macDir}
                      onClick={() =>
                        toggleSort('firstPressMs', macCol, macDir, setMacCol, setMacDir)
                      }
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="Idle RAM"
                      active={macCol === 'idleMb'}
                      dir={macDir}
                      onClick={() => toggleSort('idleMb', macCol, macDir, setMacCol, setMacDir)}
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="Download"
                      active={macCol === 'downloadMb'}
                      dir={macDir}
                      onClick={() =>
                        toggleSort('downloadMb', macCol, macDir, setMacCol, setMacDir)
                      }
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="Disk"
                      active={macCol === 'diskMb'}
                      dir={macDir}
                      onClick={() => toggleSort('diskMb', macCol, macDir, setMacCol, setMacDir)}
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="Price"
                      active={macCol === 'priceUsd'}
                      dir={macDir}
                      onClick={() => toggleSort('priceUsd', macCol, macDir, setMacCol, setMacDir)}
                    />
                  </th>
                </tr>
              </thead>
              <tbody>
                {sortedMac.map((row) => (
                  <tr
                    key={`${row.tool}-${row.version}`}
                    className={row.isEnquadre ? 'row-enquadre' : undefined}
                  >
                    <td>
                      <span className="tool-cell">
                        <img src={row.logo} alt="" width={16} height={16} />
                        <span>{row.tool}</span>
                        <span className="tool-version">{row.version}</span>
                      </span>
                    </td>
                    <td className={`num${row.isEnquadre ? ' cell-best' : ''}`}>
                      {row.captureLabel}
                    </td>
                    <td className={`num${row.isEnquadre ? ' cell-best' : ''}`}>
                      {row.firstPressLabel}
                    </td>
                    <td className={`num${row.isEnquadre ? ' cell-best' : ''}`}>
                      {row.idleLabel}
                    </td>
                    <td className={`num${row.isEnquadre ? ' cell-best' : ''}`}>
                      {row.downloadLabel}
                    </td>
                    <td className={`num${row.isEnquadre ? ' cell-best' : ''}`}>
                      {row.diskLabel}
                    </td>
                    <td className={`num${row.priceUsd === 0 ? ' cell-best' : ''}`}>
                      {row.priceLabel}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <UnixEditorTable rows={MAC_BENCH} column={macEditorCol} direction={macEditorDir}
            sortBy={(column) => toggleSort(column, macEditorCol, macEditorDir, setMacEditorCol, setMacEditorDir)} />
        </div>
      ) : null}

      {platform === 'linux' ? (
        <div role="tabpanel" aria-label="Linux benchmark results">
          <h3>Capture screen and idle footprint</h3>
          <div className="table-scroll">
            <table className="docs-reference-table">
              <thead>
                <tr>
                  <th scope="col">
                    <SortButton
                      label="Tool"
                      active={linCol === 'tool'}
                      dir={linDir}
                      onClick={() => toggleSort('tool', linCol, linDir, setLinCol, setLinDir)}
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="Capture"
                      active={linCol === 'captureMs'}
                      dir={linDir}
                      onClick={() => toggleSort('captureMs', linCol, linDir, setLinCol, setLinDir)}
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="First press"
                      active={linCol === 'firstPressMs'}
                      dir={linDir}
                      onClick={() =>
                        toggleSort('firstPressMs', linCol, linDir, setLinCol, setLinDir)
                      }
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="Idle RAM"
                      active={linCol === 'idleMb'}
                      dir={linDir}
                      onClick={() => toggleSort('idleMb', linCol, linDir, setLinCol, setLinDir)}
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="Download"
                      active={linCol === 'downloadMb'}
                      dir={linDir}
                      onClick={() => toggleSort('downloadMb', linCol, linDir, setLinCol, setLinDir)}
                    />
                  </th>
                  <th scope="col" className="num">
                    <SortButton
                      label="Disk"
                      active={linCol === 'diskMb'}
                      dir={linDir}
                      onClick={() => toggleSort('diskMb', linCol, linDir, setLinCol, setLinDir)}
                    />
                  </th>
                </tr>
              </thead>
              <tbody>
                {sortedLinux.map((row) => (
                  <tr
                    key={`${row.tool}-${row.version}`}
                    className={row.isEnquadre ? 'row-enquadre' : undefined}
                  >
                    <td>
                      <span className="tool-cell">
                        <img src={row.logo} alt="" width={16} height={16} />
                        <span>{row.tool}</span>
                        <span className="tool-version">{row.version}</span>
                      </span>
                    </td>
                    <td className={`num${row.isEnquadre ? ' cell-best' : ''}`}>
                      {row.captureLabel}
                    </td>
                    <td className={`num${row.isEnquadre ? ' cell-best' : ''}`}>
                      {row.firstPressLabel}
                    </td>
                    <td
                      className={`num${
                        row.isEnquadre ? ' cell-best' : row.idleMb === null ? ' cell-na' : ''
                      }`}
                    >
                      {row.idleLabel}
                    </td>
                    <td className={`num${row.isEnquadre ? ' cell-best' : ''}`}>
                      {row.downloadLabel}
                    </td>
                    <td className={`num${row.isEnquadre ? ' cell-best' : ''}`}>
                      {row.diskLabel}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <UnixEditorTable rows={LINUX_BENCH} column={linEditorCol} direction={linEditorDir}
            sortBy={(column) => toggleSort(column, linEditorCol, linEditorDir, setLinEditorCol, setLinEditorDir)} />
        </div>
      ) : null}
      </div>
    </div>
  );
}
