import { mount } from "svelte";
import "../../../extension/styles/tokens.css";
import "./theme.css";
import { followTheme } from "./theme";
import "./scrollbars.css";
import "../../../extension/styles/motion.css";
import WordCard from "./WordCard.svelte";

mount(WordCard, { target: document.getElementById("app")! });
followTheme("floating");
