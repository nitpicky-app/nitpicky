import { mount } from "svelte";
import "../../styles/tokens.css";
import "../../styles/motion.css";
import "../../styles/base.css";
import { followTheme } from "../../lib/theme";
import App from "./App.svelte";

followTheme();
mount(App, { target: document.getElementById("app")! });
