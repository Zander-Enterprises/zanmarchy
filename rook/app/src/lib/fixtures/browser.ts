// Before every page test: where the test window (happy-dom) differs from a browser.

// CodeMirror asks its shadow root for the focus 10 ms after a focus. If what had
// it was taken away by then, a browser answers null and happy-dom throws.
const usual = Object.getOwnPropertyDescriptor(ShadowRoot.prototype, "activeElement")!;
Object.defineProperty(ShadowRoot.prototype, "activeElement", {
  configurable: true,
  get(this: ShadowRoot) {
    // The document forgets an element that was taken away once it is asked.
    void this.ownerDocument.activeElement;
    return usual.get!.call(this) as Element | null;
  },
});
