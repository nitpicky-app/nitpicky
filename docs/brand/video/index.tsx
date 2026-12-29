// The video: recorded scenes from record.mjs, cut together, with the titles and the pointer drawn on top.
import { Video } from "@remotion/media";
import React, { type CSSProperties, type ReactNode } from "react";
import { AbsoluteFill, Composition, Easing, Freeze, Img, Sequence, continueRender, delayRender, interpolate, registerRoot, staticFile, useCurrentFrame } from "remotion";
import desktop from "./public/footage/desktop.json";
import dictation from "./public/footage/dictation.json";
import fixes from "./public/footage/fixes.json";
import headline from "./public/footage/headline.json";
import rewrite from "./public/footage/rewrite.json";
import word from "./public/footage/word.json";

const FOOTAGE = { headline, fixes, word, rewrite, dictation, desktop };
const INK = "#1b1a17", BLUE = "#b9d9e0", CREAM = "#f4efe5", MUTED = "#4a4539", NIGHT_MUTED = "#c9c2b2";
const LEFT = 88, FADE = 16;

type Part = [from: number, to: number, speed: number];
type Title = { at: number; title: string; line: string; night?: boolean };
type Scene = { name: keyof typeof FOOTAGE; parts: Part[]; titles: Title[]; spedUp?: [number, number]; note?: string };

// `parts` are frames of the recording and how fast they play. `at` and `spedUp` are frames of the recording too.
const { marks: H } = headline, { marks: F } = fixes, { marks: W } = word, { marks: R } = rewrite, { marks: D } = dictation, { marks: P } = desktop;
const SCENES: Scene[] = [
  { name: "headline", parts: [[24, H.fixed, 1.2], [H.fixed, H.fixed + 100, 1]], titles: [] },
  { name: "fixes", parts: [[22, F.typed, 1.6], [F.typed, F.card, 1.3], [F.card, F.fixed, 1.2], [F.fixed, F.fixed + 60, 1]],
    titles: [{ at: 0, title: "Underlines mistakes while you type", line: "Each fix comes with a reason, and nothing changes until you accept it." }] },
  { name: "word", parts: [[12, W.replaced, 1.15], [W.replaced, W.replaced + 50, 1]],
    titles: [{ at: 0, title: "Looks up a word", line: "Double-click it for the meaning and synonyms." }] },
  { name: "rewrite", parts: [[14, R.working, 1.35], [R.working, R.ready, 1.3], [R.ready, R.replaced, 1], [R.replaced, R.replaced + 58, 1]], spedUp: [R.working, R.ready], note: "Needs the Windows app open",
    titles: [{ at: 0, title: "Rewrites a passage in your voice", line: "Select it, press Rewrite, and read the result before you keep it." }] },
  { name: "dictation", parts: [[20, D.listening, 1.2], [D.listening, D.typed, 1.85], [D.typed, D.read, 1.2], [D.read, D.speaking, 1.4], [D.speaking, D.speaking + 75, 1]], spedUp: [D.listening, D.typed],
    titles: [{ at: 0, title: "Types what you say", line: "Dictation leaves out the ums and repeated words." }, { at: D.read, title: "Reads it back to you", line: "Choose one of nine voices." }] },
  { name: "desktop", parts: [[12, P.offline, 1.35], [P.offline, P.off, 1.2], [P.off, P.typing, 1.7], [P.typing, P.written, 1.5], [P.written, P.fixed, 1.25], [P.fixed, P.fixed + 60, 1]],
    titles: [{ at: 0, title: "Works in other Windows apps", line: "Word, Notepad, email and your other programs." },
      { at: P.off, title: "Runs on your own computer", line: "Your writing stays there for checking, rewriting, dictation and reading aloud.", night: true }] },
];
const END = 165;

const length = ([from, to, speed]: Part) => Math.round((to - from) / speed);
const total = (s: Scene) => s.parts.reduce((n, p) => n + length(p), 0);
/** The frame of the recording shown `t` frames into the scene. */
function source(s: Scene, t: number) {
  for (const p of s.parts) { if (t < length(p)) return p[0] + Math.max(0, t) * p[2]; t -= length(p); }
  return s.parts.at(-1)![1];
}
/** The scene's own frame at which a frame of the recording shows. */
function shown(s: Scene, at: number) { let n = 0; while (n < total(s) && source(s, n) < at) n++; return n; }

let at = 0;
const PLACED = SCENES.map((s) => { const from = at; at += total(s) - FADE; return { ...s, from, frames: total(s) }; });
const END_FROM = at, LENGTH = at + END;

const clamp = { extrapolateLeft: "clamp", extrapolateRight: "clamp" } as const;
const fade = (f: number, from: number, frames = FADE) => interpolate(f, [from, from + frames], [0, 1], { ...clamp, easing: Easing.inOut(Easing.quad) });

const TitleText = ({ title, line, night, frames, first }: Title & { frames: number; first: boolean }) => {
  const f = useCurrentFrame(), wait = first ? 7 : 1;
  const opacity = Math.min(fade(f, wait, 12), 1 - fade(f, frames - 8, 8));
  return <div style={{ position: "absolute", left: LEFT, top: 26, opacity, color: night ? CREAM : INK }}>
    <div style={{ font: "600 74px/84px Besley", letterSpacing: "-.01em", whiteSpace: "nowrap" }}>{title}</div>
    <div style={{ font: "500 38px/50px Atkinson", marginTop: 28, color: night ? NIGHT_MUTED : MUTED, whiteSpace: "nowrap" }}>{line}</div>
  </div>;
};

const SceneView = ({ scene, first }: { scene: (typeof PLACED)[number]; first: boolean }) => {
  const f = useCurrentFrame();
  let n = 0;
  return <>
    <AbsoluteFill style={{ opacity: first ? 1 : fade(f, 6, 10) }}>
      {scene.parts.map((p, i) => {
        const from = n, frames = length(p);
        n += frames;
        return <Sequence key={i} from={from} durationInFrames={frames}><Video src={staticFile(`footage/${scene.name}.mp4`)} trimBefore={p[0]} playbackRate={p[2]} muted style={{ width: 1920, height: 1080 }} /></Sequence>;
      })}
    </AbsoluteFill>
    {scene.name !== "desktop" && <AbsoluteFill style={{ background: BLUE, opacity: fade(f, scene.frames - FADE - 4, 10) }}>
      {!first && <Freeze frame={0}><Video src={staticFile("footage/fixes.mp4")} trimBefore={4} muted style={{ width: 1920, height: 1080 }} /></Freeze>}
      {/* dictation is recorded closer, with a larger pill, so around it the empty window has none */}
      {(scene.name === "rewrite" || scene.name === "dictation") && <div style={{ position: "absolute", left: 1380, top: 910, width: 450, height: 126, borderRadius: "0 0 25px 0", background: "#fff" }} />}
    </AbsoluteFill>}
    {scene.titles.map((t, i) => {
      const from = shown(scene, t.at), next = scene.titles[i + 1], to = next ? shown(scene, next.at) + 4 : scene.frames - FADE + 8;
      return <Sequence key={t.title} from={from} durationInFrames={to - from}><TitleText {...t} frames={to - from} first={i === 0} /></Sequence>;
    })}
    {scene.spedUp && (() => {
      const [a, b] = scene.spedUp.map((x) => shown(scene, x));
      const style = { position: "absolute", right: LEFT, top: 138, font: "500 38px/50px Atkinson", color: MUTED } as const, sped = Math.min(fade(f, a, 10), 1 - fade(f, b, 10));
      return <>
        <div style={{ ...style, opacity: sped }}>Sped up</div>
        {/* gives its place to "Sped up" while that shows */}
        {scene.note && <div style={{ ...style, opacity: Math.min(fade(f, 7, 12), Math.max(1 - fade(f, a - 10, 10), fade(f, b + 10, 10)), 1 - fade(f, scene.frames - FADE, 8)) }}>{scene.note}</div>}
      </>;
    })()}
    {scene.name === "headline" && <div style={{ position: "absolute", left: 108, top: 904, font: "500 42px/1.3 Atkinson", color: INK, opacity: Math.min(fade(f, shown(scene, H.fixed) + 6, 14), 1 - fade(f, scene.frames - FADE - 4, 10)) }}>Free, open source, and it runs on your own computer.</div>}
  </>;
};

// Each shape with the point that does the clicking, in a 24x24 box.
const TEXT = "M8.5 4.5c2 0 3.5.6 3.5 2 0-1.4 1.5-2 3.5-2M12 6.5v11M8.5 19.5c2 0 3.5-.6 3.5-2 0 1.4 1.5 2 3.5 2";
const SHAPES: [number, number, ReactNode][] = [
  [5, 2.5, <path d="M5 2.5v17l4.6-4.4 3 6.6 3-1.3-3-6.5h6.3z" fill={INK} stroke="#fff" strokeWidth={1.6} />],
  [9.5, 3, <path d="M8 4.6a1.6 1.6 0 0 1 3.2 0V11a1.4 1.4 0 0 1 2.8 0v.6a1.4 1.4 0 0 1 2.8 0v.7a1.3 1.3 0 0 1 2.6 0V17c0 3-2.2 5-5.2 5h-1.4c-2 0-3.3-.9-4.4-2.6l-3-4.7c-.8-1.4.9-2.6 2-1.4L8 14z" fill={INK} stroke="#fff" strokeWidth={1.4} />],
  [12, 12, <g fill="none" strokeLinecap="round"><path d={TEXT} stroke="#fff" strokeWidth={3.6} /><path d={TEXT} stroke={INK} strokeWidth={1.6} /></g>],
];
const SIZE = 54;

/** Where the pointer is. Between two scenes it travels from where one ends to where the next begins. */
function pointer(frame: number) {
  const in_ = (s: (typeof PLACED)[number]) => {
    const track = FOOTAGE[s.name].pointer, p = source(s, frame - s.from), i = Math.min(track.length - 1, Math.floor(p)), a = track[i]!, b = track[Math.min(track.length - 1, i + 1)]!, r = p - i;
    return [a[0]! + (b[0]! - a[0]!) * r, a[1]! + (b[1]! - a[1]!) * r, a[2]!, a[3]!];
  };
  const i = PLACED.findLastIndex((s) => frame >= s.from), now = in_(PLACED[i]!), before = PLACED[i - 1], since = frame - PLACED[i]!.from;
  if (!before || since >= FADE) return now;
  const was = in_(before), t = since / FADE, k = t * t * t * (10 - 15 * t + 6 * t * t);
  return [was[0]! + (now[0]! - was[0]!) * k, was[1]! + (now[1]! - was[1]!) * k, k < 0.5 ? was[2]! : now[2]!, 0];
}

const Pointer = () => {
  const frame = useCurrentFrame(), [x, y, shape] = pointer(frame);
  const down = [0, 1, 2, 3].reduce((n, i) => n + pointer(Math.max(0, frame - i))[3]!, 0) / 4;  // eased over 4 frames
  const [hx, hy, path] = SHAPES[shape!]!, px = (hx * SIZE) / 24, py = (hy * SIZE) / 24;
  return <svg viewBox="0 0 24 24" width={SIZE} height={SIZE} style={{ position: "absolute", left: x! * 1920 - px, top: y! * 1080 - py, transformOrigin: `${px}px ${py}px`, scale: String(1 - 0.12 * down),
    opacity: 1 - fade(frame, END_FROM, 10), overflow: "visible", filter: "drop-shadow(0 2px 2px rgba(27,26,23,.25))" }}>{path}</svg>;
};

const End = () => {
  const f = useCurrentFrame(), part = (wait: number): CSSProperties => ({ opacity: fade(f, wait, 14) });
  return <AbsoluteFill style={{ background: BLUE, color: INK, opacity: fade(f, 0) }}>
    <Img src={staticFile("wordmark.svg")} style={{ position: "absolute", left: 104, top: 140, width: 1716, ...part(8) }} />
    <div style={{ position: "absolute", left: 108, right: 108, bottom: 108, display: "flex", justifyContent: "space-between", alignItems: "flex-end" }}>
      <div style={part(14)}>
        <div style={{ font: "600 84px/1.15 Besley", letterSpacing: "-.01em" }}>Free and open source</div>
        <div style={{ font: "600 52px/1.2 Atkinson", marginTop: 28 }}>github.com/nitpicky-app/nitpicky</div>
      </div>
      <div style={{ display: "grid", gap: 20, font: "500 46px/1.2 Atkinson", ...part(20) }}>
        {([["windows", "Windows"], ["google-chrome", "Chrome"], ["microsoft-edge", "Edge"]] as const).map(([icon, name]) =>
          <span key={icon} style={{ display: "flex", alignItems: "center", gap: 20 }}><Img src={staticFile(`${icon}.svg`)} style={{ width: 52, height: 52 }} />{name}</span>)}
      </div>
    </div>
  </AbsoluteFill>;
};

const Film = () => <AbsoluteFill style={{ background: BLUE }}>
  {PLACED.map((s, i) => <Sequence key={s.name} from={s.from} durationInFrames={s.frames} name={s.name}><SceneView scene={s} first={i === 0} /></Sequence>)}
  <Sequence from={END_FROM} durationInFrames={END} name="end"><End /></Sequence>
  <Sequence durationInFrames={END_FROM + 12} name="pointer"><Pointer /></Sequence>
</AbsoluteFill>;

const Poster = () => <AbsoluteFill style={{ background: BLUE }}>
  <Video src={staticFile("footage/headline.mp4")} trimBefore={24} muted style={{ width: 1920, height: 1080 }} />
  <div style={{ position: "absolute", left: 108, top: 876, display: "flex", alignItems: "center", gap: 28, color: INK, font: "600 46px/1.3 Atkinson" }}>
    <svg width={104} height={104} viewBox="0 0 104 104"><circle cx={52} cy={52} r={52} fill={INK} /><path d="M42 32v40l33-20z" fill={BLUE} stroke={BLUE} strokeWidth={5} strokeLinejoin="round" /></svg>Watch the video
  </div>
</AbsoluteFill>;

const fonts = delayRender("fonts");
Promise.all([["Besley", "besley-latin"], ["Atkinson", "atkinson-hyperlegible-next-latin"]].map(async ([name, file]) => {
  document.fonts.add(await new FontFace(name!, `url(${staticFile(`${file}.woff2`)}) format("woff2")`, { weight: "200 900" }).load());
})).then(() => continueRender(fonts));

registerRoot(() => <>
  <Composition id="Nitpicky" component={Film} durationInFrames={LENGTH} fps={60} width={1920} height={1080} />
  <Composition id="Poster" component={Poster} durationInFrames={1} fps={60} width={1920} height={1080} />
</>);
