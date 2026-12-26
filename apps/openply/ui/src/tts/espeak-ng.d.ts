/** The part of eSpeak NG's Emscripten module that `espeak.ts` uses; the package has no types. */
declare module '@echogarden/espeak-ng-emscripten' {
  interface EspeakWorker {
    /** 0 when the voice exists. */
    set_voice(voice: string): number;
    synthesize_ipa(text: string): { code: number; ipa: string };
  }
  export default function createEspeak(options: { getPreloadedPackage: () => ArrayBuffer }): Promise<{ eSpeakNGWorker: new () => EspeakWorker }>;
}
