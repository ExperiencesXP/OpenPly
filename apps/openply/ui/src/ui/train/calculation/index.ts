import { registerTrainSection } from '../registry';
import { calculationIcon } from './icon';
import { mountCalculation } from './view';
import './calculation.css';

registerTrainSection({
  id: 'calculation',
  label: 'Calculation',
  icon: calculationIcon,
  mount: mountCalculation,
});
