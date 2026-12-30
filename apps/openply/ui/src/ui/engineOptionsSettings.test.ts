import { afterEach, describe, expect, it } from 'vitest';
import type { EngineStatus, UciOptionSpec } from '../data/appTypes';
import { DEFAULT_SETTINGS } from '../data/types';
import { setLanguage } from '../i18n';
import {
  engineAdvancedSection,
  validateEngineUciForm,
  validateSyzygyFolderInput,
} from './engineOptionsSettings';

afterEach(() => {
  setLanguage('en');
});

const SPECS: UciOptionSpec[] = [
  { kind: 'spin', name: 'SyzygyProbeDepth', default: 1, min: 1, max: 100, affects_eval: true },
  { kind: 'check', name: 'Syzygy50MoveRule', default: true, affects_eval: true },
  { kind: 'combo', name: 'Analysis Contempt', default: 'Both', vars: ['Off', 'White', 'Black', 'Both'], affects_eval: true },
];

const ENGINE: EngineStatus = {
  path: 'C:\\Chess\\stockfish\\stockfish.exe',
  name: 'Stockfish 19',
  running: false,
  candidates: [],
  threads: 2,
  max_threads: 8,
  hash_mb: 512,
  syzygy_supported: true,
  syzygy_status: { state: 'unset' },
  uci_options: SPECS,
  queued: 0,
  active: null,
};

describe('engineAdvancedSection', () => {
  it('stays collapsed by default, shows only engine-offered options, and disables Reset when at defaults', () => {
    const html = engineAdvancedSection(DEFAULT_SETTINGS, ENGINE, false, true);
    expect(html).toContain('data-engine-advanced-details');
    expect(html).not.toContain('data-engine-advanced-details open');
    expect(html).not.toContain('class="set-badge"');
    expect(html).toContain('SyzygyProbeDepth');
    expect(html).toContain('Syzygy50MoveRule');
    expect(html).toContain('Analysis Contempt');
    expect(html).toContain('data-action="pickSyzygyFolder"');
    expect(html).toMatch(/data-action="resetEngineUciOptions"[^>]*disabled/);
  });

  it('clearly reports missing, empty, ready, and unsupported Syzygy states', () => {
    const missing = engineAdvancedSection(
      { engine_syzygy_path: 'C:\\missing\\tb', engine_uci_options: {} },
      { ...ENGINE, syzygy_status: { state: 'missing' } },
      true,
      false,
    );
    expect(missing).toContain('Folder not found.');
    expect(missing).toContain('Custom');

    const empty = engineAdvancedSection(
      { engine_syzygy_path: 'C:\\empty\\tb', engine_uci_options: {} },
      { ...ENGINE, syzygy_status: { state: 'empty' } },
      true,
      false,
    );
    expect(empty).toContain('No Syzygy files (.rtbw or .rtbz)');

    const ready = engineAdvancedSection(
      { engine_syzygy_path: 'C:\\tb', engine_uci_options: {} },
      { ...ENGINE, syzygy_status: { state: 'ready', wdl_files: 145, dtz_files: 145 } },
      true,
      false,
    );
    expect(ready).toContain('145 WDL, 145 DTZ');

    const unsupported = engineAdvancedSection(
      { engine_syzygy_path: null, engine_uci_options: {} },
      { ...ENGINE, syzygy_supported: false, uci_options: [] },
      true,
      false,
    );
    expect(unsupported).toContain('does not support SyzygyPath');
    expect(unsupported).toContain('does not offer extra UCI options');
  });

  it('renders plain translations in German and Spanish', () => {
    setLanguage('de');
    const de = engineAdvancedSection(DEFAULT_SETTINGS, ENGINE, true, false);
    expect(de).toContain('Endspieldatenbanken und weitere UCI-Optionen');
    expect(de).toContain('Auf Standard zurücksetzen');

    setLanguage('es');
    const es = engineAdvancedSection(DEFAULT_SETTINGS, ENGINE, true, false);
    expect(es).toContain('Tablas de finales y opciones UCI adicionales');
    expect(es).toContain('Restablecer valores predeterminados');
  });
});

describe('validateEngineUciForm and validateSyzygyFolderInput', () => {
  it('validates against engine limits and omits values equal to defaults', () => {
    const ok = validateEngineUciForm(SPECS, (name) => ({
      SyzygyProbeDepth: '12',
      Syzygy50MoveRule: 'true', // matches default -> omitted
      'Analysis Contempt': 'white',
    }[name] ?? null));
    expect(ok).toEqual({
      ok: true,
      options: {
        SyzygyProbeDepth: '12',
        'Analysis Contempt': 'White',
      },
    });

    const badSpin = validateEngineUciForm(SPECS, (name) => ({
      SyzygyProbeDepth: '999',
      Syzygy50MoveRule: 'true',
      'Analysis Contempt': 'Both',
    }[name] ?? null));
    expect(badSpin.ok).toBe(false);

    const badCombo = validateEngineUciForm(SPECS, (name) => ({
      SyzygyProbeDepth: '1',
      Syzygy50MoveRule: 'true',
      'Analysis Contempt': 'Invalid',
    }[name] ?? null));
    expect(badCombo.ok).toBe(false);
  });

  it('accepts absolute paths or empty clear and rejects relative paths', () => {
    expect(validateSyzygyFolderInput('   ')).toEqual({ ok: true, path: null });
    expect(validateSyzygyFolderInput('"C:\\Chess\\syzygy"')).toEqual({ ok: true, path: 'C:\\Chess\\syzygy' });
    expect(validateSyzygyFolderInput('/opt/syzygy')).toEqual({ ok: true, path: '/opt/syzygy' });
    expect(validateSyzygyFolderInput('relative/tb').ok).toBe(false);
  });
});
