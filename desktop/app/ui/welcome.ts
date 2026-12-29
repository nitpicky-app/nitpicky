import { mount } from "svelte";
import "../../../extension/styles/tokens.css";
import "./theme.css";
import { followTheme } from "./theme";
import "./scrollbars.css";
import "../../../extension/styles/motion.css";
import "../../../extension/styles/base.css";
import "./welcome.css";
import Welcome from "./Welcome.svelte";

mount(Welcome, { target: document.getElementById("app")! });
followTheme("page");
