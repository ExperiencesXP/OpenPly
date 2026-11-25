import { registerTrainSection } from '../registry';
import { puzzleIcon } from './icon';
import { mountPuzzles } from './view';

registerTrainSection({ id: 'puzzles', label: 'Puzzles', icon: puzzleIcon, mount: mountPuzzles });
