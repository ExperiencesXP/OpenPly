import type { AnalysisStudy } from '../logic/analysisStudy';
import type { AppSource } from './appTypes';

const KEY = 'openply.analysis-studies.v1';

interface AnalysisStudies {
  list(): Promise<AnalysisStudy[]>;
  save(study: AnalysisStudy): Promise<void>;
  remove(id: string): Promise<void>;
}

export function analysisStudies(source: AppSource): AnalysisStudies {
  if (source.kind === 'tauri') {
    return {
      list: () => source.listAnalysisStudies!(),
      save: (study) => source.saveAnalysisStudy!(study),
      remove: (id) => source.deleteAnalysisStudy!(id),
    };
  }
  const read = (): AnalysisStudy[] => {
    const raw = localStorage.getItem(KEY);
    if (!raw) return [];
    const items: unknown = JSON.parse(raw);
    if (!Array.isArray(items)) throw new Error('Saved studies could not be read');
    return items as AnalysisStudy[];
  };
  return {
    async list() { return read(); },
    async save(study) {
      localStorage.setItem(KEY, JSON.stringify([study, ...read().filter((item) => item.id !== study.id)]));
    },
    async remove(id) {
      localStorage.setItem(KEY, JSON.stringify(read().filter((item) => item.id !== id)));
    },
  };
}
