type SoundCue = "drop" | "sorted" | "review" | "undo";

let sharedCtx: AudioContext | null = null;

function getAudioContext(): AudioContext | null {
  if (typeof window === "undefined") return null;
  const Ctor = window.AudioContext;
  if (!Ctor) return null;
  if (!sharedCtx) {
    sharedCtx = new Ctor();
  }
  if (sharedCtx.state === "suspended") {
    void sharedCtx.resume().catch(() => {});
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

export function playSnappySound(cue: SoundCue, enabled: boolean): void {
  if (!enabled) return;
  const ctx = getAudioContext();
  if (!ctx) return;

  switch (cue) {
    case "drop":
      playTone(ctx, 500, 740, 0.08, 0.06, 0, "triangle");
      break;
    case "sorted":
      playTone(ctx, 523.25, 523.25, 0.09, 0.045, 0, "sine");
      playTone(ctx, 659.25, 698.46, 0.12, 0.045, 0.065, "sine");
      break;
    case "review":
      playTone(ctx, 440, 392, 0.11, 0.04, 0, "triangle");
      break;
    case "undo":
      playTone(ctx, 360, 260, 0.075, 0.04, 0, "sine");
      break;
  }
}
