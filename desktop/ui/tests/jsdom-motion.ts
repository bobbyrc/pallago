// polish: jsdom has no Web Animations and no matchMedia. These stand-ins finish every animation at once and
// report "reduce motion" as `setReducedMotion` says (on by default, as the screenshots run).
let reduce = true;
export const setReducedMotion = (on: boolean) => { reduce = on; };

window.matchMedia = ((query: string) => ({
  matches: query.includes("prefers-reduced-motion") ? reduce : false, media: query,
  addEventListener() {}, removeEventListener() {},
})) as unknown as typeof window.matchMedia;

Element.prototype.animate = function () {
  const animation = {
    onfinish: null as null | (() => void), currentTime: 0, finished: Promise.resolve(),
    cancel() {}, play() {}, pause() {}, finish() { animation.onfinish?.(); },
  };
  queueMicrotask(() => animation.onfinish?.());
  return animation as unknown as Animation;
};
