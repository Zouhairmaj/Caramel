// Stands in for `rvfc-polyfill`, which JASSUB imports for its side effect only. That
// polyfill is GPL-3.0 and cannot ship inside MIT-licensed Caramel. It only adds
// HTMLVideoElement.requestVideoFrameCallback, which every current browser already has
// (Chrome/Edge 83+, Safari 15.4+, Firefox 132+).
export {};
