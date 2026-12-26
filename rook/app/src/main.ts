import { mount } from "svelte";
import "./lib/tokens/index.css";
import App from "./App.svelte";
import { followSizeKeys } from "./lib/settings/textSize.svelte";

followSizeKeys();
mount(App, { target: document.getElementById("app")! });
