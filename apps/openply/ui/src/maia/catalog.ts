import rawCatalog from './catalog.json';

export interface MaiaModelFile {
  path: string;
  url: string;
  size: number;
  sha256: string;
}

export interface MaiaModel {
  id: string;
  family: string;
  label: string;
  blurb: string;
  minElo: number;
  maxElo: number;
  license: string;
  source: string;
  files: MaiaModelFile[];
}

export interface MaiaCatalog {
  version: number;
  models: MaiaModel[];
}

export const MAIA_CATALOG = rawCatalog as MaiaCatalog;

export const DEFAULT_MAIA_MODEL_ID = 'maia2-rapid-fp16';

export function findMaiaModel(id: string): MaiaModel | undefined {
  return MAIA_CATALOG.models.find((m) => m.id === id);
}

export function maiaModelBytes(model: MaiaModel): number {
  return model.files.reduce((sum, file) => sum + file.size, 0);
}
