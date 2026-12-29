import { mount } from "svelte";
import "../../../extension/styles/tokens.css";
import "../../../extension/styles/motion.css";
import "../../../extension/styles/base.css";
import "./setup.css";
import Setup from "./Setup.svelte";

mount(Setup, { target: document.getElementById("app")! });
