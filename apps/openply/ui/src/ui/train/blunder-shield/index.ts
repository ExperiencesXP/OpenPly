import { t as tr } from '../../../i18n';
import { registerTrainSection } from '../registry';
import { mountBlunderShield } from './view';

registerTrainSection({
  id: 'blunder-shield', get label() { return tr('training.blunderShield.blunderShield'); }, mount: mountBlunderShield,
  icon: (size = 18) => `<svg width="${size}" height="${size}" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" aria-hidden="true"><path d="M12 2 3 6v5q0 7 9 11 9-4 9-11V6Z"/><path d="m8 12 3 3 5-6"/></svg>`,
});
