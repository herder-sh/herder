// Runs before a scripted preview's own code. CSP cannot block WebRTC, so remove its entry
// points. Defense in depth only: a `srcdoc` child frame runs its own scripts with a fresh
// RTCPeerConnection. See docs/artifact-previews.md.
(() => {
  for (const name of ['RTCPeerConnection', 'webkitRTCPeerConnection', 'RTCSessionDescription', 'RTCIceCandidate']) {
    delete window[name];
  }
})();
