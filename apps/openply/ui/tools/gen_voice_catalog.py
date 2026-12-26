"""Regenerate src/tts/catalog.json.

    python3 tools/gen_voice_catalog.py <work dir> src/tts/catalog.json

<work dir> must hold `kokoro-pretty.js` (kokoro-js 1.2.1's dist/kokoro.js run through prettier, for its
voice table) and `piper-voices.json` (rhasspy/piper-voices' voices.json). Every file's size and
sha256 come from the Hugging Face API (LFS metadata) or from hashing the file itself.

Piper voices were chosen by synthesising a coach sentence with each English voice and keeping those
Whisper transcribed correctly; fp16 Kokoro was left out because it overflows to NaN on the CPU.
"""
import json, re, hashlib, urllib.request, sys
SP = sys.argv[1]; OUT = sys.argv[2]
HF = 'https://huggingface.co'

# Repositories replace files in place (Piper retrains voices under the same name), which would no longer
# match the pinned checksum. So every file is read and downloaded from one fixed commit.
REVISIONS = {
    'onnx-community/Kokoro-82M-v1.0-ONNX': '1939ad2a8e416c0acfeecc08a694d14ef25f2231',
    'KittenML/kitten-tts-nano-0.8-fp32': 'e73cfb095bd949c786ccdcf3b8ab04eb36c47442',
    'KittenML/kitten-tts-mini-0.8': 'c02725660cea441db4c383af69f1f26f5cd00947',
    'KittenML/kitten-tts-nano-0.8-int8': '84781d74e29ee25217551556398b42f80593a813',
    'KittenML/kitten-tts-micro-0.8': '1ccf72b2c2048fd17efac7de2fab32d10e225084',
    'rhasspy/piper-voices': 'e9c8a39444359388adaa94255becb37a5a2b8e51',
}
# The voices of other languages were chosen later, when the English ones had been retrained.
PIPER_OTHER_LANGUAGES = '6992629d6fdfcf57cbf19cae34e747a532a390f6'

def api_tree(repo, path=''):
    url = f'{HF}/api/models/{repo}/tree/{REVISIONS[repo]}/{path}'.rstrip('/')
    return json.load(urllib.request.urlopen(url, timeout=60))

def fetch(url):
    return urllib.request.urlopen(url, timeout=120).read()

def file_entry(repo, path, store, tree_index):
    f = tree_index[path]
    url = f'{HF}/{repo}/resolve/{REVISIONS[repo]}/{path}'
    if f.get('lfs'):
        sha = f['lfs']['oid']; size = f['lfs']['size']
    else:
        data = fetch(url); sha = hashlib.sha256(data).hexdigest(); size = len(data)
    return {'path': store, 'url': url, 'size': size, 'sha256': sha}

def index(repo, *dirs):
    out = {}
    for d in ('',) + dirs:
        for f in api_tree(repo, d):
            if f['type'] == 'file': out[f['path']] = f
    return out

models = []

# ---------------- Kokoro ----------------
KREPO = 'onnx-community/Kokoro-82M-v1.0-ONNX'
kidx = index(KREPO, 'onnx', 'voices')
src = open(f'{SP}/kokoro-pretty.js').read()
table = src[src.index('const $ = Object.freeze({'):src.index('});', src.index('const $ = Object.freeze({'))]
kvoices = []
for m in re.finditer(r'(\w+): \{\s*name: "([^"]+)",\s*language: "([^"]+)",\s*gender: "(\w+)",(?:\s*traits: "[^"]*",)?\s*targetQuality: "([^"]+)",\s*overallGrade: "([^"]+)"', table):
    vid, name, lang, gender, _tq, grade = m.groups()
    kvoices.append({'id': vid, 'name': name, 'accent': 'US' if lang == 'en-us' else 'UK', 'gender': gender.lower(), 'grade': grade})
assert len(kvoices) >= 28, len(kvoices)
shared = [file_entry(KREPO, 'tokenizer.json', 'kokoro-82m-v1.0/tokenizer.json', kidx)]
shared += [file_entry(KREPO, f'voices/{v["id"]}.bin', f'kokoro-82m-v1.0/voices/{v["id"]}.bin', kidx) for v in kvoices]
for vid, fname, label, blurb in [
    ('kokoro-fp32', 'model.onnx', 'Full precision (fp32)', 'The reference weights. Best quality; fastest with a GPU.'),
    ('kokoro-q8', 'model_quantized.onnx', 'Quantised (8-bit)', 'Smallest Kokoro. A little rougher, quickest on a CPU.'),
]:
    files = [file_entry(KREPO, f'onnx/{fname}', f'kokoro-82m-v1.0/{fname}', kidx)] + shared
    models.append({'id': vid, 'engine': 'kokoro', 'language': 'en', 'family': 'Kokoro 82M', 'label': label, 'blurb': blurb,
        'sampleRate': 24000, 'license': 'Apache-2.0', 'source': f'{HF}/{KREPO}', 'files': files, 'voices': kvoices,
        'defaultVoice': 'af_heart'})

# ---------------- Kitten ----------------
KITTEN_VOICES = [('Bella','f'),('Jasper','m'),('Luna','f'),('Bruno','m'),('Rosie','f'),('Hugo','m'),('Kiki','f'),('Leo','m')]
for vid, repo, label, blurb in [
    ('kitten-nano-int8', 'KittenML/kitten-tts-nano-0.8-int8', 'Nano, 8-bit', 'Tiny and quick on any CPU. Clear, a bit flat.'),
    ('kitten-nano', 'KittenML/kitten-tts-nano-0.8-fp32', 'Nano', 'The 15M-parameter model at full precision.'),
    ('kitten-micro', 'KittenML/kitten-tts-micro-0.8', 'Micro', '40M parameters: noticeably more natural than nano.'),
    ('kitten-mini', 'KittenML/kitten-tts-mini-0.8', 'Mini', '80M parameters: the most expressive Kitten voice.'),
]:
    idx = index(repo)
    cfg = json.loads(fetch(f'{HF}/{repo}/resolve/{REVISIONS[repo]}/config.json'))
    base = repo.split('/')[1]
    files = [file_entry(repo, 'config.json', f'{base}/config.json', idx),
             file_entry(repo, cfg['model_file'], f'{base}/{cfg["model_file"]}', idx),
             file_entry(repo, cfg.get('voices', 'voices.npz'), f'{base}/voices.npz', idx)]
    models.append({'id': vid, 'engine': 'kitten', 'language': 'en', 'family': 'Kitten TTS 0.8', 'label': label, 'blurb': blurb,
        'sampleRate': 24000, 'license': 'Apache-2.0', 'source': f'{HF}/{repo}', 'files': files,
        'voices': [{'id': n, 'name': n, 'accent': 'US', 'gender': 'female' if g == 'f' else 'male'} for n, g in KITTEN_VOICES],
        'defaultVoice': 'Bella'})

# ---------------- Piper ----------------
PREPO = 'rhasspy/piper-voices'
pv = json.load(open(f'{SP}/piper-voices.json'))
# Other languages: only voices whose data may be used freely (public domain, CC0, CC BY, Apache-2.0),
# which Whisper could follow and which speak faster than real time on one thread. Languages without one (Turkish, Hindi, Chinese, Arabic)
# have only non-commercial or unlicensed voices there.
PIPER = [
    ('en_US-lessac-high', 'Lessac', 'female', 'US', 'Blizzard 2013 (non-commercial)'),
    ('en_US-ryan-high', 'Ryan', 'male', 'US', 'CC BY-NC-SA 4.0'),
    ('en_US-ljspeech-high', 'LJ', 'female', 'US', 'Public domain'),
    ('en_GB-cori-high', 'Cori', 'female', 'UK', 'Public domain'),
    ('en_US-hfc_male-medium', 'HFC male', 'male', 'US', 'CC BY 4.0'),
    ('en_US-kristin-medium', 'Kristin', 'female', 'US', 'Public domain'),
    ('en_US-john-medium', 'John', 'male', 'US', 'Public domain'),
    ('en_US-norman-medium', 'Norman', 'male', 'US', 'Public domain'),
    ('en_GB-alba-medium', 'Alba', 'female', 'Scottish', 'CC BY 4.0'),
    ('en_GB-alan-medium', 'Alan', 'male', 'UK', 'See model card'),
    ('es_ES-davefx-medium', 'Dave', 'male', 'Spain', 'CC0'),
    ('es_MX-claude-high', 'Claude', 'female', 'Mexico', 'Apache-2.0'),
    ('de_DE-thorsten-medium', 'Thorsten', 'male', 'Germany', 'CC0'),
    ('de_DE-kerstin-medium', 'Kerstin', 'female', 'Germany', 'CC0'),
    ('fr_FR-siwis-medium', 'Siwis', 'female', 'France', 'CC BY 4.0'),
    ('fr_FR-gilles-medium', 'Gilles', 'male', 'France', 'CC0'),
    ('it_IT-paola-medium', 'Paola', 'female', 'Italy', 'CC0'),
    ('it_IT-serena-medium', 'Serena', 'female', 'Italy', 'CC BY 4.0'),
    ('pt_BR-faber-medium', 'Faber', 'male', 'Brazil', 'CC0'),
    ('pt_BR-cadu-medium', 'Cadu', 'male', 'Brazil', 'CC0'),
    ('nl_NL-pim-medium', 'Pim', 'male', 'Netherlands', 'CC0'),
    ('nl_NL-ronnie-medium', 'Ronnie', 'male', 'Netherlands', 'CC0'),
    ('pl_PL-gosia-medium', 'Gosia', 'female', 'Poland', 'CC0'),
    ('pl_PL-darkman-medium', 'Darkman', 'male', 'Poland', 'CC0'),
    ('ru_RU-dmitri-medium', 'Dmitri', 'male', 'Russia', 'CC0'),
    ('ru_RU-denis-medium', 'Denis', 'male', 'Russia', 'CC0'),
    ('uk_UA-lada-medium', 'Lada', 'female', 'Ukraine', 'Apache-2.0'),
]
for key, name, gender, accent, lic in PIPER:
    if not key.startswith('en_'): REVISIONS['rhasspy/piper-voices'] = PIPER_OTHER_LANGUAGES
    meta = pv[key]
    onnx = [p for p in meta['files'] if p.endswith('.onnx')][0]
    js = [p for p in meta['files'] if p.endswith('.onnx.json')][0]
    card = [p for p in meta['files'] if p.endswith('MODEL_CARD')][0]
    d = onnx.rsplit('/', 1)[0]
    idx = index(PREPO, d)
    files = [file_entry(PREPO, onnx, f'piper/{key}.onnx', idx), file_entry(PREPO, js, f'piper/{key}.onnx.json', idx)]
    cfg = json.loads(fetch(f'{HF}/{PREPO}/resolve/{REVISIONS[PREPO]}/{js}'))
    card_text = fetch(f'{HF}/{PREPO}/resolve/{REVISIONS[PREPO]}/{card}').decode('utf-8', 'replace')
    m = re.search(r'License:\s*(.+)', card_text)
    lic = m.group(1).strip() if m else 'see model card'
    if lic.startswith('http') or lic.lower().startswith('see'): lic = 'see model card'
    blurb = f'{accent} {gender} voice, {meta["quality"]} quality.'
    if not key.startswith('en_'):
        country = accent.replace('Netherlands', 'the Netherlands')
        blurb = f'{gender.capitalize()} voice from {country}, {meta["quality"]} quality.'
    models.append({'id': f'piper-{key}', 'engine': 'piper', 'language': key.split('_')[0], 'family': 'Piper', 'label': f'{name} ({accent}, {meta["quality"]})',
        'blurb': blurb, 'quality': meta['quality'],
        'sampleRate': cfg['audio']['sample_rate'], 'license': f'Voice data: {lic}',
        'source': f'{HF}/{PREPO}/tree/main/{d}', 'modelCard': f'{HF}/{PREPO}/blob/main/{card}', 'files': files,
        'voices': [{'id': key, 'name': name, 'accent': accent, 'gender': gender}], 'defaultVoice': key})

json.dump({'version': 1, 'models': models}, open(OUT, 'w'), indent=1, ensure_ascii=False)
print(len(models), 'models;', sum(len(m['files']) for m in models), 'file entries')
for m in models: print(m['id'], round(sum(f['size'] for f in m['files'])/1e6, 1), 'MB')
