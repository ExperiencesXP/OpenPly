// Tests format in a fixed locale, whatever the machine running them is set to.
import { DEFAULT_LOCALE, loadAllLanguages, setLocale } from './i18n';

await loadAllLanguages();
setLocale(DEFAULT_LOCALE);
