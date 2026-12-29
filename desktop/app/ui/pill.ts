import { mount } from "svelte";
import "../../../extension/styles/tokens.css";
import "./theme.css";
import { followTheme } from "./theme";
import "./scrollbars.css";
import "../../../extension/styles/motion.css";
import Pill from "./Pill.svelte";

mount(Pill, { target: document.getElementById("app")! });
followTheme("floating");
