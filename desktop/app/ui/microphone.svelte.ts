import { invoke } from "@tauri-apps/api/core";

// The mic and Try it receive the same stream. A successful command just means
// the request was accepted. Only an audio event means the microphone is live.
export class Microphone {
  phase = $state<"idle" | "starting" | "listening" | "writing">("idle");
  error = $state("");
  private request = 0;
  private timeout?: ReturnType<typeof setTimeout>;

  update(state: string, message?: string) {
    // An in-flight level sample cannot undo a Stop click.
    if (this.phase === "writing" && state === "listening") return;
    this.dispose();
    this.phase = state === "listening" || state === "writing" ? state : "idle";
    this.error = state === "error" ? message || "Dictation failed." : "";
  }

  toggle() {
    if (this.phase === "starting" || this.phase === "writing") return;
    const before = this.phase;
    const mine = ++this.request;
    this.error = "";
    this.phase = before === "idle" ? "starting" : "writing";
    const fail = (reason: unknown) => {
      if (mine !== this.request) return;
      this.dispose();
      this.phase = before;
      this.error = String(reason);
    };
    this.timeout = setTimeout(() => fail("Dictation didn't respond."), 30000);
    invoke("dictate_toggle").catch(fail);
  }

  dispose() {
    ++this.request;
    clearTimeout(this.timeout);
  }
}
