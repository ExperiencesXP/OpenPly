import { t as tr } from '../../../i18n';
import { registerTrainSection } from '../registry';
import { mountWoodpecker } from './view';

registerTrainSection({
  id: 'woodpecker', get label() { return tr('training.woodpecker.woodpeckerMethod'); }, mount: mountWoodpecker,
  icon: (size = 18) => `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linejoin="round" aria-hidden="true"><path d="M3 11a9 9 0 0 1 16-5l2 3m0-6v6h-6M21 13a9 9 0 0 1-16 5l-2-3m0 6v-6h6"/></svg>`,
});
