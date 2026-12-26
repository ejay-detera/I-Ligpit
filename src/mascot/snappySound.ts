type SoundCue = "drop" | "sorted" | "review" | "undo";

let sharedCtx: AudioContext | null = null;

function getAudioContext(): AudioContext | null {
  if (typeof window === "undefined") return null;
  const Ctor = window.AudioContext;
  if (!Ctor) return null;
  if (!sharedCtx) {
    sharedCtx = new Ctor();
  }
  return sharedCtx;
}

function playTone(
  ctx: AudioContext,
  startHz: number,
  endHz: number,
  durationSec: number,
  volume: number,
  delaySec = 0,
  type: OscillatorType = "sine",
) {
  const start = ctx.currentTime + delaySec;
  const osc = ctx.createOscillator();
  const gain = ctx.createGain();
  osc.type = type;
  osc.frequency.setValueAtTime(startHz, start);
  osc.frequency.exponentialRampToValueAtTime(Math.max(endHz, 40), start + durationSec);

  gain.gain.setValueAtTime(0.0001, start);
  gain.gain.exponentialRampToValueAtTime(volume, start + 0.012);
  gain.gain.exponentialRampToValueAtTime(0.0001, start + durationSec);

  osc.connect(gain);
  gain.connect(ctx.destination);
  osc.start(start);
  osc.stop(start + durationSec + 0.02);
}

function scheduleCue(ctx: AudioContext, cue: SoundCue) {
  switch (cue) {
    case "drop":
      playTone(ctx, 500, 760, 0.1, 0.28, 0, "triangle");
      break;
    case "sorted":
      playTone(ctx, 523.25, 523.25, 0.11, 0.24, 0, "sine");
      playTone(ctx, 659.25, 783.99, 0.16, 0.24, 0.08, "sine");
      break;
    case "review":
      playTone(ctx, 440, 392, 0.14, 0.22, 0, "triangle");
      break;
    case "undo":
      playTone(ctx, 360, 250, 0.1, 0.22, 0, "sine");
      break;
  }
}

export function unlockSnappySound(): void {
  const ctx = getAudioContext();
  if (ctx && ctx.state === "suspended") {
    void ctx.resume().catch((err) => console.warn("Failed to unlock audio:", err));
  }
}

export function playSnappySound(cue: SoundCue, enabled: boolean): void {
  if (!enabled) return;
  const ctx = getAudioContext();
  if (!ctx) return;

  if (ctx.state === "suspended") {
    void ctx
      .resume()
      .then(() => {
        scheduleCue(ctx, cue);
      })
      .catch((err) => console.warn("Failed to resume audio for cue:", err));
    return;
  }
  scheduleCue(ctx, cue);
}
