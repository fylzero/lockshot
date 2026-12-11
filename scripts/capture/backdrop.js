// Solid-color borderless backdrop window for capture.sh's GIF recording, so
// other desktop windows don't show behind Lockshot's floating toolbars.
//
// Usage (screen points, top-left origin):
//   osascript -l JavaScript backdrop.js X Y WIDTH HEIGHT [HEX]
ObjC.import("AppKit");

function run(argv) {
  const [x, y, w, h] = argv.slice(0, 4).map(Number);
  const hex = (argv[4] || "#161b22").replace(/^#/, "");
  const r = parseInt(hex.slice(0, 2), 16) / 255;
  const g = parseInt(hex.slice(2, 4), 16) / 255;
  const b = parseInt(hex.slice(4, 6), 16) / 255;

  const app = $.NSApplication.sharedApplication;
  app.setActivationPolicy($.NSApplicationActivationPolicyAccessory);

  // Convert top-left screen points to AppKit bottom-left coordinates.
  const screenH = $.NSScreen.mainScreen.frame.size.height;
  const rect = $.NSMakeRect(x, screenH - y - h, w, h);

  const win = $.NSWindow.alloc.initWithContentRectStyleMaskBackingDefer(
    rect,
    $.NSWindowStyleMaskBorderless,
    $.NSBackingStoreBuffered,
    false
  );
  win.setBackgroundColor($.NSColor.colorWithSRGBRedGreenBlueAlpha(r, g, b, 1.0));
  win.setOpaque(true);
  win.setHasShadow(false);
  win.setIgnoresMouseEvents(true);
  win.orderFront(null);

  app.run;
}
