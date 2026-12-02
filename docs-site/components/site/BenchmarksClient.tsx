'use client';

import { useEffect, useRef, useState } from 'react';
import { ArrowDown, ArrowUp, Play, RotateCcw } from 'lucide-react';
import {
  LINUX_BENCH,
  MAC_BENCH,
  WINDOWS_BENCH,
  type LinuxBenchRow,
  type MacBenchRow,
  type WindowsBenchRow,
} from '@/lib/site/data';

type PlatformKey = 'windows' | 'macos' | 'linux';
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
  if (platform === 'windows') {
    const source = compact ? WINDOWS_BENCH.filter((r) => r.featured) : WINDOWS_BENCH;
    return source.map((r) => ({
      key: `win-${r.tool}-${r.version}`,
      tool: r.tool,
      version: r.version,
      logo: r.logo,
      isEnquadre: r.isEnquadre,
      ms: r.captureMs,
      msLabel: r.captureLabel,
      idleLabel: r.idleLabel,
    }));
  }
  if (platform === 'macos') {
    return MAC_BENCH.map((r) => ({
      key: `mac-${r.tool}-${r.version}`,
      tool: r.tool,
      version: r.version,
      logo: r.logo,
      isEnquadre: r.isEnquadre,
      ms: r.captureMs,
      msLabel: r.captureLabel,
      idleLabel: r.idleLabel,
    }));
  }
  return LINUX_BENCH.map((r) => ({
    key: `lin-${r.tool}-${r.version}`,
    tool: r.tool,
    version: r.version,
    logo: r.logo,
    isEnquadre: r.isEnquadre,
    ms: r.captureMs,
    msLabel: r.captureLabel,
    idleLabel: r.idleLabel,
  }));
}

export function SpeedRace({ compact = false }: { compact?: boolean }) {
  const [platform, setPlatform] = useState<PlatformKey>('windows');
  const [slowdown, setSlowdown] = useState<1 | 4 | 8>(4);
  const [elapsedMs, setElapsedMs] = useState<number | null>(null);
  const [racing, setRacing] = useState(false);
  const rafRef = useRef<number | null>(null);

  const entries = getRaceEntries(platform, compact);
  const maxMs = Math.max(...entries.map((e) => e.ms));

  useEffect(() => {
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
            <span>{racing ? 'Restart' : 'Race them'}</span>
          </button>
        </div>
      </div>

      <div className="race-list" role="region" aria-label="Capture screen latency comparison">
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
                <div className="race-fill" style={{ width: `${pct}%` }} />
              </div>
              <span className="race-ms">{displayLabel}</span>
              <span className="race-idle">{entry.idleLabel}</span>
            </div>
          );
        })}
      </div>

      <p className="docs-caption">
        {platform === 'windows'
          ? 'Windows 10 Pro (Ryzen 5 5600X, 239 Hz). Columns show median shortcut-to-capture latency and idle RAM.'
          : platform === 'macos'
            ? 'MacBook Pro M5 (macOS 26.3). Columns show median shortcut-to-capture latency and idle RAM.'
            : 'Ubuntu 24.04 VM (Cinnamon on X11, M5 MacBook). Columns show median shortcut-to-capture latency and idle RAM.'}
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

export function BenchmarkTables() {
  const [platform, setPlatform] = useState<PlatformKey>('windows');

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
          onClick={() => setPlatform('windows')}
        >
          Windows (13 tools)
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={platform === 'macos'}
          onClick={() => setPlatform('macos')}
        >
          macOS (3 tools)
        </button>
        <button
          type="button"
          role="tab"
          aria-selected={platform === 'linux'}
          onClick={() => setPlatform('linux')}
        >
          Linux (5 tools)
        </button>
      </div>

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
                    <td className={`num${row.captureMs === 64.8 ? ' cell-best' : ''}`}>
                      {row.captureLabel}
                    </td>
                    <td className={`num${row.firstPressMs === 93.4 ? ' cell-best' : ''}`}>
                      {row.firstPressLabel}
                    </td>
                    <td className={`num${row.idleMb === 1.2 ? ' cell-best' : ''}`}>
                      {row.idleLabel}
                    </td>
                    <td
                      className={`num${
                        row.downloadMb === 1.9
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

          <p className="docs-note">
            Measured on Windows 10 Pro 22H2 (AMD Ryzen 5 5600X, GTX 1660 Super, 1920 x 1080 at 239
            Hz). Enquadre 0.1.9 ran on December 1, 2026; competitor capture times and idle memory
            come from the November 30 run on the same PC. Download is the released x64 installer.
          </p>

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
                        row.editorOpenMs === 29.8 || row.editorOpenMs === 30.7
                          ? ' cell-best'
                          : row.editorOpenMs === null
                            ? ' cell-na'
                            : ''
                      }`}
                    >
                      {row.editorOpenLabel}
                    </td>
                    <td className={`num${row.editingMb === 28.3 ? ' cell-best' : ''}`}>
                      {row.editingLabel}
                    </td>
                    <td
                      className={`num${
                        row.afterCloseMb === 2.0
                          ? ' cell-best'
                          : row.afterCloseMb === null
                            ? ' cell-na'
                            : ''
                      }`}
                    >
                      {row.afterCloseLabel}
                    </td>
                    <td className={`num${row.diskMb === 4.0 ? ' cell-best' : ''}`}>
                      {row.diskLabel}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <p className="docs-note">
            Measured on the same Windows 10 Pro PC starting on left mouse-button release and
            reporting the lower middle of 10 warm opens after one first open. Enquadre (29.8 ms)
            and ksnip (30.7 ms) tied on editor open time: averaging the two middle samples gives
            30.80 ms and 30.75 ms, respectively. XerahS completed 9 of 11 opens and is unranked.
            Tools marked with a dash edit directly on the capture overlay.
          </p>
        </div>
      ) : null}

      {platform === 'macos' ? (
        <div role="tabpanel" aria-label="macOS benchmark results">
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
                    <td className={`num${row.captureMs === 45.3 ? ' cell-best' : ''}`}>
                      {row.captureLabel}
                    </td>
                    <td className={`num${row.firstPressMs === 81.8 ? ' cell-best' : ''}`}>
                      {row.firstPressLabel}
                    </td>
                    <td className={`num${row.idleMb === 12.2 ? ' cell-best' : ''}`}>
                      {row.idleLabel}
                    </td>
                    <td className={`num${row.downloadMb === 2.0 ? ' cell-best' : ''}`}>
                      {row.downloadLabel}
                    </td>
                    <td className={`num${row.diskMb === 3.9 ? ' cell-best' : ''}`}>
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
          <p className="docs-note">
            Measured on December 1, 2026 on a MacBook Pro with Apple M5 and macOS 26.3 on its
            built-in 3024 x 1964 display. Prices are list prices for one license; Shottr is free
            to try and asks for a license after 30 days or for commercial use.
          </p>
        </div>
      ) : null}

      {platform === 'linux' ? (
        <div role="tabpanel" aria-label="Linux benchmark results">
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
                    <td className={`num${row.captureMs === 67.6 ? ' cell-best' : ''}`}>
                      {row.captureLabel}
                    </td>
                    <td className={`num${row.firstPressMs === 98.2 ? ' cell-best' : ''}`}>
                      {row.firstPressLabel}
                    </td>
                    <td
                      className={`num${
                        row.idleMb === 6.9 ? ' cell-best' : row.idleMb === null ? ' cell-na' : ''
                      }`}
                    >
                      {row.idleLabel}
                    </td>
                    <td className={`num${row.downloadMb === 4.0 ? ' cell-best' : ''}`}>
                      {row.downloadLabel}
                    </td>
                    <td className={`num${row.diskMb === 12.4 ? ' cell-best' : ''}`}>
                      {row.diskLabel}
                    </td>
                  </tr>
                ))}
              </tbody>
            </table>
          </div>
          <p className="docs-note">
            Measured on December 1, 2026 in an Ubuntu 24.04 virtual machine with Cinnamon on X11 on
            the same M5 MacBook. Download and disk include each tool plus every package it pulls in
            on a stock Ubuntu 24.04 desktop, where Qt is not preinstalled. Spectacle launches a new
            process on every press and has no idle daemon.
          </p>
        </div>
      ) : null}
    </div>
  );
}
