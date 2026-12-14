import { mount } from "svelte";
import "./app.css";
import App from "./App.svelte";
import { connect, params } from "./lib/backend";

const { appearance, screen } = params();
if (appearance === "light" || appearance === "dark") document.documentElement.dataset.appearance = appearance;

const connection = connect();
if (connection.fake && screen === "tracker") connection.fake.connect();

// polish: `?moment=keyItem|keyItems|goal` plays a celebration once the screen shows; `pallagoFake` is for
// the browser tests and the console (`pallagoFake.playMoment("goal")`).
if (connection.fake) {
  (globalThis as { pallagoFake?: unknown }).pallagoFake = connection.fake;
  const moment = new URLSearchParams(location.search).get("moment");
  if (moment) setTimeout(() => connection.fake?.playMoment(moment), 600);
}

export default mount(App, { target: document.getElementById("app")!, props: { connection, screen } });
