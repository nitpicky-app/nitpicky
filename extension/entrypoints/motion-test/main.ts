import { mount } from "svelte";
import "../../styles/tokens.css";
import "../../styles/motion.css";
import "../../styles/base.css";
import App from "./App.svelte";
import { runMotionTest } from "./test";

mount(App, { target: document.getElementById("app")! });
runMotionTest();
