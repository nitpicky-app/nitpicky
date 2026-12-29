import { mount } from "svelte";
import "../../../extension/styles/tokens.css";
import "./theme.css";
import { followTheme } from "./theme";
import "./scrollbars.css";
import "../../../extension/styles/motion.css";
import "../../../extension/styles/base.css";
// The extension's icons for the tab bar (it sets globalThis.NitpickyIcons).
import "../../../extension/public/icons.js";
import Popup from "./Popup.svelte";

mount(Popup, { target: document.getElementById("app")! });
followTheme("page");
