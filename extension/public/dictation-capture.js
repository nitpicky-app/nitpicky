// The microphone's audio worklet. Runs in the offscreen page's audio thread (the AudioContext there is 16 kHz) and hands the samples to
// dictation.js in blocks of 50 ms. Nothing is kept here.
class NitpickyCapture extends AudioWorkletProcessor {
  constructor() { super(); this.block = new Float32Array(800); this.at = 0; }
  process(inputs) {
    const channel = inputs[0]?.[0];
    if (!channel) return true;
    for (let i = 0; i < channel.length; i++) {
      this.block[this.at++] = channel[i];
      if (this.at === this.block.length) { this.port.postMessage(this.block.slice()); this.at = 0; }
    }
    return true;
  }
}
registerProcessor("nitpicky-capture", NitpickyCapture);
