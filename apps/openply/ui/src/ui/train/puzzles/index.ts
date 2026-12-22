import { t as tr } from '../../../i18n';
import { registerTrainSection } from '../registry';
import { puzzleIcon } from './icon';
import { mountPuzzles } from './view';

registerTrainSection({ id: 'puzzles', get label() { return tr('training.puzzles.puzzles'); }, icon: puzzleIcon, mount: mountPuzzles });
