import { mount } from "svelte";
import "./app.css";
import App from "./App.svelte";
import { connect, params } from "./lib/backend";

const { appearance, screen } = params();
if (appearance === "light" || appearance === "dark") document.documentElement.dataset.appearance = appearance;

const connection = connect();
if (connection.fake && screen === "tracker") connection.fake.connect();

export default mount(App, { target: document.getElementById("app")!, props: { connection, screen } });
