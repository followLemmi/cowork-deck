// Hands on what the microphone gives, a twelfth of a second or so at a time. See `ear.ts`.
registerProcessor("ear", class extends AudioWorkletProcessor {
  constructor() {
    super();
    this.kept = new Float32Array(4096);
    this.have = 0;
  }
  process([[channel]]) {
    if (channel) {
      this.kept.set(channel, this.have);
      this.have += channel.length;
      if (this.have === this.kept.length) {
        this.port.postMessage(this.kept, [this.kept.buffer]);
        this.kept = new Float32Array(4096);
        this.have = 0;
      }
    }
    return true;
  }
});
