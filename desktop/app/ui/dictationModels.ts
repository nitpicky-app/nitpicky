// The speech models of the Dictation section: the bake-off's catalog (extension/lib/dictation-models.json, through the app's `dictation_models`), each with its
// size, its word errors and how long it takes on this computer.
import { invoke } from "@tauri-apps/api/core";
import reference from "../../../extension/lib/speed-reference.json";
import { estimate, label, type Info, type Reference } from "../../../extension/lib/speed";

export type Role = "balanced" | "accurate" | "fast" | "small";
export type SpeechModel = {
  id: string; name: string; role: Role; downloadMb: number; memoryGb?: number; werClean: number; licence: string;
  secondsPer10s?: { desktop?: number }; installed?: boolean;
};

export const ROLES: Record<Role, string> = { balanced: "Balanced", accurate: "Most accurate", fast: "Fastest", small: "Small" };

export const loadModels = (): Promise<SpeechModel[]> => invoke<SpeechModel[]>("dictation_models").catch(() => []);

// "1.4 GB" or "180 MB".
export const sizeText = (mb: number) => (mb >= 1000 ? `${(mb / 1000).toFixed(1)} GB` : `${Math.round(mb)} MB`);

// "5.8% word errors": the share of words wrong on clear speech (LibriSpeech test-clean).
export const accuracyText = (m: SpeechModel) => `${m.werClean.toFixed(1)}% word errors`;

// "About 1.4 s for 10 s of speech (estimate for this computer)", from the model's time on our machine scaled to this one (the speed estimate's "compute" kind),
// or, for a model that runs on the graphics card, what its check measured there (`gpu`, per 10 s of speech); null when nothing is known about this computer or the model.
export function speedText(m: SpeechModel, info: Info | null): string | null {
  const ours = m.secondsPer10s?.desktop;
  if (!info?.machine || ours === undefined) return null;
  const ref = reference as unknown as Reference;
  const mine: Reference = { ...ref, seconds: { ...ref.seconds, desktop: { ...ref.seconds.desktop, [m.id]: ours } } };
  const here = estimate(m.id, "compute", "desktop", mine, info.bench, info.machine, info.timings?.[m.id], info.gpu?.[m.id]);
  return here ? label({ ...here, source: here.source === "estimate" ? "estimate" : here.source }).replace("a sentence", "for 10 s of speech") : null;
}
