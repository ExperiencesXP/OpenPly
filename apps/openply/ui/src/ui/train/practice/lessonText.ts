import type { PracticeLesson } from '../../../data/appTypes';
import { tKnown } from '../../../i18n';

/** An endgame lesson in the interface language. The archive's own words stand in for a lesson without a translation. */
export function lessonText(lesson: PracticeLesson): { title: string; lesson: string; success: string } {
  const part = (name: 'title' | 'lesson' | 'success', stored: string) => tKnown(`training.lesson.${lesson.id}.${name}`) ?? stored;
  return {
    title: part('title', lesson.title),
    lesson: part('lesson', lesson.lesson),
    success: part('success', lesson.success_check),
  };
}

export function lessonCategory(category: string): string {
  return tKnown(`training.lessonCategory.${category}`) ?? category.replaceAll('_', ' ').replace(/^./, (letter) => letter.toUpperCase());
}
