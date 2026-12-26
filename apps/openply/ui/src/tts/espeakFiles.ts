/** Where the app finds eSpeak NG's data (written by `tools/espeak-data.mjs`). */
import index from '../../node_modules/.espeak-data/index.json?url&no-inline';
import base from '../../node_modules/.espeak-data/base.bin?url&no-inline';
import de from '../../node_modules/.espeak-data/de.bin?url&no-inline';
import es from '../../node_modules/.espeak-data/es.bin?url&no-inline';
import fr from '../../node_modules/.espeak-data/fr.bin?url&no-inline';
import it from '../../node_modules/.espeak-data/it.bin?url&no-inline';
import nl from '../../node_modules/.espeak-data/nl.bin?url&no-inline';
import pl from '../../node_modules/.espeak-data/pl.bin?url&no-inline';
import pt from '../../node_modules/.espeak-data/pt.bin?url&no-inline';
import ru from '../../node_modules/.espeak-data/ru.bin?url&no-inline';
import uk from '../../node_modules/.espeak-data/uk.bin?url&no-inline';

const FILES: Record<string, string> = { index, base, de, es, fr, it, nl, pl, pt, ru, uk };

export async function readEspeakFile(name: string): Promise<ArrayBuffer> {
  const url = FILES[name];
  if (!url) throw new Error(`no pronunciation data for ${name}`);
  const res = await fetch(new URL(url, self.location.href));
  if (!res.ok) throw new Error(`eSpeak data ${name}: ${res.status}`);
  return res.arrayBuffer();
}
