import { describe, expect, it } from "vitest";
import { Fake, TWITCH_SCENARIOS } from "../src/lib/fake/fake";

const sleep = (ms: number) => new Promise((resolve) => setTimeout(resolve, ms));

const ACCOUNT_KIND: Record<string, string> = {
  twitchNotSetUp: "notSetUp",
  twitchKeychain: "keychainUnavailable",
  twitchDisconnected: "disconnected",
  twitchConnectFailed: "disconnected",
  twitchWaiting: "waiting",
  twitchConnected: "connected",
  twitchNotAffiliate: "connected",
  twitchNeedsReconnect: "connected",
  twitchSignedOut: "signedOut",
  twitchStarting: "connected",
  twitchBetting: "connected",
  twitchCounting: "connected",
  twitchEnding: "connected",
  twitchWhoSends: "connected",
  twitchRecent: "connected",
  twitchBusy: "connected",
  twitchPaused: "connected",
};

describe("twitch fake scenarios", () => {
  it("has an expected account kind for every listed scenario", () => {
    expect(Object.keys(ACCOUNT_KIND).sort()).toEqual([...TWITCH_SCENARIOS].sort());
  });

  it("returns each scenario's account, and never a token", async () => {
    for (const scenario of TWITCH_SCENARIOS) {
      const view = await new Fake({ scenario, delayMs: 0 }).backend.twitch();
      expect(view.account.kind, scenario).toBe(ACCOUNT_KIND[scenario]);
      expect(JSON.stringify(view), scenario).not.toContain("token");
    }
  });

  it("gates every question on a connected, able account", async () => {
    const notConnected = await new Fake({ scenario: "twitchDisconnected", delayMs: 0 }).backend.twitch();
    expect(notConnected.questions.every((q) => !q.canStart && q.whyNot === "Connect Twitch first.")).toBe(true);
    const connected = await new Fake({ scenario: "twitchConnected", delayMs: 0 }).backend.twitch();
    const unstuck = connected.questions.find((q) => q.question === "unstuck");
    expect(unstuck).toMatchObject({ canStart: false, whyNot: "Only while the stuck meter is full." });
    expect(connected.questions.filter((q) => q.canStart)).toHaveLength(4);
  });
});

describe("twitch fake flows", () => {
  it("connects: disconnected, then waiting, then connected", async () => {
    const backend = new Fake({ scenario: "twitchDisconnected", delayMs: 0 }).backend;
    expect((await backend.twitchConnect()).account.kind).toBe("waiting");
    await sleep(5);
    const view = await backend.twitch();
    expect(view.account).toMatchObject({ kind: "connected", login: "bridgeplays", canPredict: true });
    expect(view.accountError).toBeNull();
  });

  it("start then cancel leaves one recent entry", async () => {
    const backend = new Fake({ scenario: "twitchConnected", delayMs: 0 }).backend;
    await backend.twitchStart("keyItemSoon");
    await sleep(5);
    expect((await backend.twitch()).now?.phase).toBe("betting");
    await backend.twitchCancel();
    await sleep(5);
    const view = await backend.twitch();
    expect(view.now).toBeNull();
    expect(view.recent).toEqual([
      { question: "keyItemSoon", title: "Key item in my next 10 checks?", result: "Cancelled: cancelled by the streamer" },
    ]);
  });

  it("clamps the settings to their ranges and retitles the key item question", async () => {
    const backend = new Fake({ scenario: "twitchConnected", delayMs: 0 }).backend;
    const view = await backend.twitchSetSettings({ windowSeconds: 5, gapSeconds: 9999, checkCount: 50 });
    expect(view.settings).toEqual({ windowSeconds: 30, gapSeconds: 1800, checkCount: 30 });
    expect(view.questions[0].title).toBe("Key item in my next 30 checks?");
  });
});
