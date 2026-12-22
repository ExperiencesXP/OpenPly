import { t as tr } from '../../../i18n';
import { registerTrainSection } from '../registry';
import { clockTrainerIcon } from './icon';
import { mountClockTrainer } from './view';
import './clock.css';

registerTrainSection({
  id: 'clock',
  get label() { return tr('summary.clock'); },
  icon: clockTrainerIcon,
  mount: mountClockTrainer,
});
