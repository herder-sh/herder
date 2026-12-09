// Runs before a scripted preview's own code. See docs/artifact-previews.md.
(() => {
  // CSP cannot block WebRTC, so remove its entry points. Defense in depth only: a `srcdoc`
  // child frame runs its own scripts with a fresh RTCPeerConnection.
  for (const name of ['RTCPeerConnection', 'webkitRTCPeerConnection', 'RTCSessionDescription', 'RTCIceCandidate']) {
    delete window[name];
  }
  // The frame has an opaque origin, where the browser's storage throws on any use. Artifacts
  // and their libraries get storage that lasts as long as the page.
  const storage = () => {
    const items = new Map();
    return {
      get length() { return items.size; },
      key: index => [...items.keys()][index] ?? null,
      getItem: key => items.get(String(key)) ?? null,
      setItem: (key, value) => { items.set(String(key), String(value)); },
      removeItem: key => { items.delete(String(key)); },
      clear: () => { items.clear(); },
    };
  };
  for (const name of ['localStorage', 'sessionStorage']) {
    Object.defineProperty(window, name, { value: storage(), configurable: true });
  }
})();
