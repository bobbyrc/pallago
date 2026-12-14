// The widget pages' entry: /overlay/<widget>?theme=… from Pallago's server, or
// /overlay.html?widget=…&feed=fake in a browser and the tests.
import { flushSync, mount } from "svelte";
import { connectFakeFeed } from "./fakeFeed";
import { connectFeed, Feed } from "./feed.svelte";
import { isWidget, WIDGET_NAMES } from "./options";
import OverlayPage from "./OverlayPage.svelte";

const params = new URLSearchParams(location.search);
const named = location.pathname.match(/\/overlay\/([a-z]+)$/)?.[1] ?? params.get("widget");
const widget = isWidget(named) ? named : "cards";
const feed = new Feed();
const root = document.getElementById("overlay")!;
// Named, so the four previews on the Overlay screen are four distinct landmarks.
root.setAttribute("aria-label", WIDGET_NAMES[widget]);

mount(OverlayPage, { target: root, props: { widget, params, feed } });
// The page listens for item events from here on; the stand-in feed sends its first ones at once.
flushSync();
if (params.get("feed") === "fake") connectFakeFeed(feed);
else connectFeed(feed);
