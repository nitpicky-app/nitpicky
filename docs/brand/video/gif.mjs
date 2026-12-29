// Cuts the README's GIF from the rendered video: fixing, rewriting, and another Windows app.
//   npm run gif      needs ffmpeg and out/nitpicky.mp4 (`npm run render`)
import { execFileSync } from "node:child_process";
import path from "node:path";

const here = import.meta.dirname;
const speed = 1.35;
// Start and end in the video, and how long the last frame stays, in seconds.
const parts = [[4.3, 12.0, 0], [17.0, 23.4, 0.8], [32.85, 36.0, 0.8]];
const cuts = parts.map(([from, to, hold], i) =>
  `[v${i}]trim=${from}:${to},setpts=(PTS-STARTPTS)/${speed},tpad=stop_mode=clone:stop_duration=${hold}[c${i}]`);
const each = (name) => parts.map((_, i) => `[${name}${i}]`).join("");
execFileSync("ffmpeg", ["-v", "error", "-y", "-i", path.join(here, "out/nitpicky.mp4"), "-filter_complex",
  `[0:v]split=${parts.length}${each("v")};${cuts.join(";")};${each("c")}concat=n=${parts.length},fps=15,scale=1600:-1:flags=lanczos,` +
  "split[x][y];[x]palettegen=stats_mode=diff[p];[y][p]paletteuse=dither=none:diff_mode=rectangle",
  "-loop", "0", path.join(here, "../demo.gif")], { stdio: "inherit" });
