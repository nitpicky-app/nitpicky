// The one place that knows whether the models are on Hugging Face yet. Flip PUBLISHED to true at the release (the setup pages,
// the desktop app's model step and the dictation step all take their "where do I get the files" sentence from here).
const PUBLISHED = true;
// A test build shows the after-release pages at ?...published, so they are tested before the day.
export const MODELS_PUBLISHED: boolean = PUBLISHED || ((import.meta as any).env?.MODE === "test" && location.search.includes("published"));
export const DESKTOP_HOME = "https://github.com/nitpicky-app/nitpicky/releases";
export const MODELS_HOME = "huggingface.co/nitpicky-app";

export function folderNote(published: boolean = MODELS_PUBLISHED): string {
  return published
    ? `Already have the files from ${MODELS_HOME}? Choose the folder they are in.`
    : "The model isn't published yet, so choose the folder you downloaded.";
}
