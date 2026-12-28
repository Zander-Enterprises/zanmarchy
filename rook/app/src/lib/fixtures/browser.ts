// Before every page test: where the test window (happy-dom) differs from a browser.
// CodeMirror asks its shadow root for the focus 10 ms after a focus, also when
// the editor is gone by then. If the focus was taken away or is in another shadow
// root, a browser answers null and happy-dom throws. Rook nests no shadow roots.
const usual = Object.getOwnPropertyDescriptor(ShadowRoot.prototype, "activeElement")!;
Object.defineProperty(ShadowRoot.prototype, "activeElement", {
  configurable: true,
  get(this: ShadowRoot) {
    // Asking the document also makes it forget an element that was taken away.
    if (this.ownerDocument.activeElement !== this.host) return null;
    return usual.get!.call(this) as Element | null;
  },
});
