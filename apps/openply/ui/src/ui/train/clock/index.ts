import { registerTrainSection } from '../registry';
import { clockTrainerIcon } from './icon';
import { mountClockTrainer } from './view';
import './clock.css';

registerTrainSection({
  id: 'clock',
  label: 'Clock',
  icon: clockTrainerIcon,
  mount: mountClockTrainer,
});
