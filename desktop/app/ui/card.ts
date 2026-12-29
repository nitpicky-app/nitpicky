import { mount } from "svelte";
import "../../../extension/styles/tokens.css";
import "./theme.css";
import { followTheme } from "./theme";
import "./scrollbars.css";
import "../../../extension/styles/motion.css";
import Card from "./Card.svelte";

mount(Card, { target: document.getElementById("app")! });
followTheme("floating");
