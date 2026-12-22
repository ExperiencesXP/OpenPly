import { t as tr } from '../../../i18n';
import { registerTrainSection } from '../registry';
import { calculationIcon } from './icon';
import { mountCalculation } from './view';
import './calculation.css';

registerTrainSection({
  id: 'calculation',
  get label() { return tr('training.calculation.calculation'); },
  icon: calculationIcon,
  mount: mountCalculation,
});
