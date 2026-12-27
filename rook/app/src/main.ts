import { mount } from "svelte";
import "./lib/tokens/index.css";
import App from "./App.svelte";
import { followSizeKeys } from "./lib/settings/textSize.svelte";
import { readLook } from "./lib/settings/lookSettings.svelte";

followSizeKeys();
void readLook();
mount(App, { target: document.getElementById("app")! });
