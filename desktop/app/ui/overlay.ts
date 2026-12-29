import { mount } from "svelte";
import "../../../extension/styles/tokens.css";
import "./theme.css";
import { followTheme } from "./theme";
import "./scrollbars.css";
import "../../../extension/styles/motion.css";
import Overlay from "./Overlay.svelte";
import { invoke } from "@tauri-apps/api/core";
import { listen } from "@tauri-apps/api/event";
import { deliver, type FeedbackEvent } from "./feedback";

mount(Overlay, { target: document.getElementById("app")! });
followTheme("floating");
// Opt-in sharing: Rust sends this event only while the setting is on (feedback.rs). This window is always loaded, so it is the one that sends.
listen<FeedbackEvent>("feedback", ({ payload }) =>
  deliver(payload, { add: (report) => invoke("feedback_sent_add", { report }) }));
