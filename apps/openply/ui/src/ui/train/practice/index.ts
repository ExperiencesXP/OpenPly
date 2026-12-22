import { t as tr } from '../../../i18n';
import { registerTrainSection } from '../registry';
import { practiceIcon } from './icon';
import { mountPractice } from './view';
import './practice.css';

registerTrainSection({ id: 'practice', get label() { return tr('training.practice.practice'); }, icon: practiceIcon, mount: mountPractice });
