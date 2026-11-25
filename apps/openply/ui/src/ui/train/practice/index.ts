import { registerTrainSection } from '../registry';
import { practiceIcon } from './icon';
import { mountPractice } from './view';
import './practice.css';

registerTrainSection({ id: 'practice', label: 'Practice', icon: practiceIcon, mount: mountPractice });
