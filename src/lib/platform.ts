/**
 * Which platform the island runs on, and which features exist there.
 * Features that aren't built for a platform yet are hidden, not left broken.
 * Mac entries flip to true as each phase of the macOS port lands.
 */

export const IS_MAC = /Mac/i.test(navigator.platform || navigator.userAgent);

export const caps = {
  /** Wi-Fi, Bluetooth, volume and brightness controls in the expanded island. */
  systemControls: true,
  /** Screen-record button (Mac: the Screenshot toolbar). */
  record: true,
  /** Screen colour picker (Mac: the system colour sampler). */
  colorPicker: true,
  /** Recent screenshots/recordings on the shelf. */
  captures: true,
  /** Drag clips and captures out of the shelf into other apps. */
  dragOut: IS_MAC,
  /** "Copy all" clips at once (paste all in Finder or Figma). */
  copyAll: IS_MAC,
  /** Liquid-glass look and 3D tilt (the Mac island is solid black, like the notch). */
  glass: !IS_MAC,
  tilt: !IS_MAC,
  /** Keep the island out of screenshots. */
  hideFromCapture: !IS_MAC,
  /** Device location (Mac: choose a city for now). */
  autoLocation: !IS_MAC,
  /** In-app updates from GitHub Releases (Windows installer only). */
  updater: !IS_MAC,
};

/** The OS's own name for things, for labels. */
export const OS = {
  startAtLogin: IS_MAC ? "Start at login" : "Start with Windows",
  notification: IS_MAC ? "Mac notification" : "Windows notification",
};

if (IS_MAC) document.documentElement.classList.add("mac");
