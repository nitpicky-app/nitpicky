import { mount } from "svelte";
import "../../../extension/styles/tokens.css";
import "./theme.css";
import { followTheme } from "./theme";
import "../../../extension/styles/motion.css";
import DictationBar from "./DictationBar.svelte";

mount(DictationBar, { target: document.getElementById("app")! });
followTheme("floating");
