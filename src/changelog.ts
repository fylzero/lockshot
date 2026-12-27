export interface ChangelogRelease {
  version: string;
  date: string;
  notes: string[];
}

/* Newest first. Add an entry with every version bump. */
export const CHANGELOG: ChangelogRelease[] = [
  {
    version: "1.13.3",
    date: "December 27, 2026",
    notes: [
      "Sharpened the macOS app icon for Command-Tab and Dock: every icon size is now rendered directly from native vectors with larger optical scale, crisp luminous shading, and a tighter shadow.",
    ],
  },
  {
    version: "1.13.2",
    date: "December 27, 2026",
    notes: [
      "Redesigned the macOS app icon to feature the simplified Lockshot glyph over the RazorKode dark teal ambient gradient.",
      "Updated the About Lockshot dialog to display the simplified icon.",
    ],
  },
  {
    version: "1.13.1",
    date: "December 22, 2026",
    notes: [
      "Added annotation duplication and multi-selection in the editor: Command-click (Ctrl-click on Windows and Linux) to select multiple annotations and move, restyle, delete, or duplicate them together, press ⌘D (Ctrl+D) or right-click an annotation and choose Duplicate to place a copy nearby (with numbered steps auto-incrementing), and customize the duplicate shortcut under Settings › Hotkeys › In the editor (duplicateHotkey).",
      "Populated the macOS About Lockshot dialog with the proper application icon, copyright notice, MIT license info, and website link.",
    ],
  },
  {
    version: "1.13.0",
    date: "December 18, 2026",
    notes: [
      "Replaced the legacy full-width tab bar on Home and Onboarding with the slim floating top bar (and kept macOS traffic lights hidden across every view), so opening Lockshot from the menu bar or tray matches the rest of the app.",
      "Added a Position the editor setting under Settings › Editor (editorPosition) to choose where the window appears after a capture: Center of screen (default), Over the captured area (opens right where you selected and centers full-screen captures and opened images), or Last window position. On macOS, window sizing and positioning apply in a single atomic frame update before reveal so the editor appears smoothly without flickering or jumping.",
      "Full-screen captures (Capture Screen or clicking without dragging in Capture Area) now open in a slimmed-down, centered window instead of maximizing—leaving room for all floating bars—and default to Fit zoom instead of 1:1 so the capture clearly reads as a screenshot of the screen.",
      "Moved the Editor settings out of Settings › General into their own Settings › Editor tab, leaving General focused on app settings.",
      "Added a drag handle separator and green active tab highlight to the floating top bar.",
      "Added an About card with the app icon to Settings › General and moved the GitHub link out of the top-right title bar into it, matching Airwave.",
      "Updated the Toast position picker in Settings › Appearance to match Airwave's compact 3×3 tile grid.",
      "Cleaned up the transparent app icon edges, bold dark outlines, smooth wordmark, and unified star bar so the icon renders crisply on light backgrounds.",
      "Enabled text selection on Change Log notes so entries can be copied cleanly, matching sibling apps.",
    ],
  },
  {
    version: "1.12.0",
    date: "December 15, 2026",
    notes: [
      "Resizing a text annotation by dragging its corner handle now shows a live px readout beside the handle, sticks as the default size for new text fields, and saves to settings.json (textSize) so it persists across restarts. Picking a preset from the Size menu while using or editing text updates it too, while resizing arrows or shapes leaves your text size untouched.",
      "Raised the minimum dragged text size to 6px at 100% zoom across both 1x and Retina displays so text can no longer shrink down to an unreadable sliver.",
      "Opening a screenshot in the editor no longer flashes an empty background before the image appears: the window waits until the capture has loaded, sized, and painted its first frame before becoming visible.",
      "Click and drag anywhere on the bottom zoom bar (except the zoom slider) to move the editor window—both when it floats below the window on macOS and when docked inside—matching the top bar, and double-click its non-button areas to maximize or restore.",
    ],
  },
  {
    version: "1.11.0",
    date: "December 14, 2026",
    notes: [
      "The full-width tab bar is replaced on captures, Settings, and Change Log by a slim floating top bar—matching the floating toolbar, zoom bar, and file icon. On macOS it floats centered above the window (with traffic lights hidden) and snaps cleanly inside when you hit the top edge, or stays centered inside on Windows and Linux. Drag anywhere on the top bar (or empty gutter around the image) to move the window, and click Settings or the version number to toggle those views right in place.",
      "Closing the last open tab now hides the window straight back to the menu bar or tray instead of landing on the Home screen first, and taking a new screenshot opens directly into the editor with no Home flicker. Home stays available on demand from the tray icon or hotkey when no captures are open.",
      "Added an Allow multiple screenshots in tabs setting under Settings › General (on by default). Turn it off if you prefer a single-screenshot workflow where each new capture or opened image replaces the current one.",
      "Right-click any screenshot tab for Rename, Copy name, and Copy name with extension (using that capture's active export format).",
      "Reorganized Settings into a centered, max-width layout and split Capture and Scrolling out of General into their own tabs. Default appearance is now a #dedede background at 80% opacity with 4px blur.",
      "On macOS, Settings… and Check for Updates… in the Lockshot application menu now unminimize and bring the main window forward—matching the menu bar icon—and clicking Check for Updates… while a check or download is already in progress now shows feedback instead of silently doing nothing.",
      "On macOS, the transparent shadow padding around floating panels (the left annotation toolbar, top bar, zoom bar, and file icon) now passes clicks through to the editor so you can annotate right up to every edge of an image. When the annotation toolbar docks inside the window near a screen edge, it now overlays cleanly like the other panels instead of shifting the image right and triggering scrollbars.",
    ],
  },
  {
    version: "1.10.0",
    date: "December 12, 2026",
    notes: [
      "Lockshot now registers as an image editor for PNG, JPG, GIF, BMP, TIFF, and HEIC files across macOS, Windows, and Linux—so you can right-click an image and choose Open With › Lockshot, associate a file or format to always open in Lockshot from Get Info / Properties, or open one or more images directly from Finder, Explorer, the Dock, or the command line.",
      "On macOS, capture overlays (Capture Area, Capture Window, and Scrolling Capture) and the Scrolling Capture border strips now disable macOS's default window open/close animation, so starting or ending a capture no longer causes the screen to briefly zoom in from the corners and flicker.",
      "On macOS, clicking a tool in the floating toolbar no longer leaves a stuck hover outline on that button after switching tools or taking a new screenshot.",
    ],
  },
  {
    version: "1.9.0",
    date: "December 10, 2026",
    notes: [
      "On macOS with multiple displays (including a MacBook open beside an external monitor), full-screen and area captures now capture each display directly via ScreenCaptureKit at its native resolution and aspect ratio, overlays fill the full display without getting clamped below the menu bar or notch, and the editor, floating panels, and save toast adapt cleanly across mixed-DPI screens.",
      "Hovering over the file icon now shows an open-hand grab cursor—including when it floats beside the editor on macOS—highlighting that you can drag it out to drop the file anywhere.",
      "The zoom bar now includes an inline slider between − and + for fine-grained zoom from 5% to 400%, with a 100% tick mark that lightly snaps into place as you drag or scroll past it (hold Shift or use the arrow keys to fine-tune past it, double-click the slider to jump straight to 1:1, or scroll over the slider or percentage to zoom).",
      "Hold Option (Alt on Windows and Linux) and scroll in the editor to zoom smoothly toward the cursor—joining Command/Ctrl + scroll and trackpad pinch, which now zoom smoothly toward the pointer as well.",
      "Color, size, and text outline stay in place in the toolbar instead of hiding and shifting the column—text outline is disabled when not using or editing text, and all three are disabled while cropping.",
      "The pixelate tool now pixelates text and other annotations drawn underneath it, instead of sampling only the original screenshot.",
      "On macOS, the floating toolbar, zoom bar, and their menus now fade their drop shadows out smoothly instead of clipping them into a visible box on light backgrounds.",
    ],
  },
  {
    version: "1.8.0",
    date: "December 9, 2026",
    notes: [
      "Rename a capture by double-clicking its tab and typing the new name in place. Enter or clicking away keeps it; Escape leaves it as it was. Clear the name entirely and it goes back to the default, from the file name template in Settings with the time of the capture. The file name box at the top right of the editor is gone.",
      "Click the file icon for Save, Save As…, Copy to clipboard, and a Format submenu to pick PNG, JPG and the rest, in a menu that opens beside it. It replaces the ⋮ menu and format picker at the top right. Dragging the icon still drops the file, and a drag never opens the menu.",
      "On macOS, the editor's tools float just outside the window on its left and the file icon on its right, both centered top to bottom, and the zoom bar floats just below it, centered left to right, so the image gets the whole window. Each moves back inside the window when there's no room for it on that side of the screen, or with the window maximized or full screen. Inside, the tools and the file icon are centered top to bottom on their sides, and the zoom bar sits centered along the bottom. While you drag the file icon out, the floating panels fade away with the window.",
      "The toolbar keeps one size: Undo, Redo and Reset are always there, grayed out until there's something to undo or clear. Reset, now a trash can, removes every annotation and the crop; the separate Delete and Remove crop buttons are gone. Press Delete to remove a selected annotation.",
      "With the zoom on Fit, the image keeps filling the window as you make it bigger, past 100% if need be, instead of stopping at 1:1. The Fit button stays lit while it's on; 1:1 still shows the image at actual size.",
      "When resizing the window at 1:1 (or zooming in) adds scrollbars, the image stays centered horizontally and vertically instead of jumping to the top left.",
      "Captures now open right against the editor window's edges (0px gutter). Add space around the image with the new Gutter setting under Settings › Appearance.",
      "On macOS, Lockshot takes its proper place in Command-Tab after a capture. Before, if you took a screenshot and then Command-Tabbed or clicked into another app, Command-Tab listed Lockshot last instead of right after the app you're in.",
      "On macOS, clicking or dragging the top bar after a capture or after Command-Tabbing back to Lockshot no longer jumps the window's top-left corner to the cursor.",
      "On macOS, the editor window fades out of the way while you drag the file icon, so you can drop the image on a folder or app the window was covering. It comes back as soon as you let go.",
    ],
  },
  {
    version: "1.7.0",
    date: "December 4, 2026",
    notes: [
      "Settings has a new Toast position setting, under Appearance. Pick any of nine spots in the window, from the corners to the center, for messages like “Copied” to pop up; choosing one shows a sample there. Toasts still start at the bottom left.",
      "When there are more tabs than fit, an edge of the tab bar fades out while more tabs are past it, matching Dispatch, so it's clear the row scrolls that way. The left fade starts after Home, which stays put, and the tab you switch to scrolls into view clear of the fade.",
    ],
  },
  {
    version: "1.6.4",
    date: "November 30, 2026",
    notes: [
      "Scrolling Capture stitches long images cleanly across windows with tall toolbars, fixed headers or footers, fading macOS scrollbars, and subtle font smoothing instead of duplicating overlapping pages or slicing fixed headers into the middle.",
      "On macOS, Scrolling Capture keeps the pointer pinned on the capture border instead of jumping or drifting away between scrolls, whether or not you touch the mouse.",
    ],
  },
  {
    version: "1.6.3",
    date: "November 30, 2026",
    notes: [
      "Capture Area keeps the crosshair pointer reliably from the moment the overlay appears and as you move the mouse across displays, instead of reverting to the arrow.",
      "Capture Window now shows a camera pointer instead of a crosshair, matching macOS Screenshot.",
      "Scrolling Capture uses the target ring directly as the pointer, so it moves with zero lag and no separate arrow pointer behind it.",
    ],
  },
  {
    version: "1.6.2",
    date: "November 25, 2026",
    notes: [
      "While typing or editing text, the box around it now stays snug against the text instead of leaving more and more empty space on the right as the line gets longer.",
      "Capture Area, Capture Window and Scrolling Capture show the crosshair pointer right away. Before, it often stayed the normal arrow until you moved the mouse.",
      "The capture buttons in the tab bar moved into a ⋮ menu beside the version, so they no longer crowd your tabs. The Home screen, the menu bar icon and your hotkeys still capture as before.",
      "The four capture cards on the Home screen stay in one row however narrow you make the window, instead of switching to two by two. At the smallest window size the Home screen also fits without a scrollbar.",
      "Each new capture opens with the Arrow tool picked, instead of whichever tool you used last. Your shape, color, size and Redact style are still remembered.",
    ],
  },
  {
    version: "1.6.1",
    date: "November 25, 2026",
    notes: [
      "On Windows, the Lockshot installer is now signed by RazorKode LLC, so Windows names RazorKode LLC as the publisher instead of an unknown one. For a little while after a new release, SmartScreen may still say Windows protected your PC; click More info, then Run anyway.",
    ],
  },
  {
    version: "1.6.0",
    date: "November 25, 2026",
    notes: [
      "Lockshot checks for updates on its own: when it starts and every few hours after. When a new version is ready, the update icon appears in the tab bar and Lockshot asks whether to install it. Nothing installs without your OK.",
      "Lockshot usually lives in the menu bar, so when an update turns up while its window is closed you get a system notification, and the install prompt opens the next time the Lockshot window comes up.",
      "An update found while you're working doesn't interrupt you. The tab bar icon appears right away, and the prompt waits until you next come back to the window.",
      "Turn this off with Check for updates automatically in General settings. Check for Updates… in the menu still works either way.",
      "Later is remembered across restarts. Automatic checks wait a day before asking about that version again, while Check for Updates… always asks.",
      "New Appearance defaults for the background behind the image: white at 5% opacity with a 30px blur, for a frosted-glass look with more contrast against the image. If you never changed these, you get the new look when you update; any you changed stay as they are. Reset on Background color now goes back to white.",
      "On macOS, starting Capture Area (⌘4) no longer sometimes flashes the previous capture across the screen for an instant before the selection overlay appears.",
    ],
  },
  {
    version: "1.5.0",
    date: "November 24, 2026",
    notes: [
      "The background behind the image in the editor is see-through by default, at 30% opacity with a 4px blur of what shows through, as in Dispatch. Change them with Window opacity and Background blur in Appearance settings. Windows uses its Acrylic blur, which is on or off; Linux has no blur.",
      "The background behind the image is now the same near-black (or white in the light theme) as Dispatch's terminal.",
      "Pick your own color for the background behind the image with Background color in Appearance settings. Reset goes back to the theme's.",
      "The editor's toolbar is now two small floating panels over the image area, like the zoom controls at the bottom: the tools in a column down the left side, and the file name and format along the top right. Their menus open to the side, and Clear crop and Reset are icon buttons (hover for their names).",
      "The drawing tools and the redact styles are each one button now, like color and size: clicking it picks the one it shows, so you can start drawing right away, and opens a menu to choose another. Keyboard shortcuts still switch tools directly.",
      "Save, Save As, and Copy to clipboard moved into a ⋮ menu beside the file name. Their shortcuts still work, and Enter in the file name still saves.",
      "While cropping, Apply and Cancel sit inside the crop box's lower-right corner, or just below a box too small to hold them.",
      "The file icon in the lower-right corner of the editor is a little larger, so it's easier to grab and drag out.",
      "On macOS, you can drag the file icon out of the Lockshot window while another app is in front, without clicking Lockshot first. The window stays behind the app you drop into; a plain click on the icon still brings Lockshot forward.",
    ],
  },
  {
    version: "1.4.5",
    date: "November 23, 2026",
    notes: [
      "On macOS, Lockshot has a refreshed icon in the Dock and the Command-Tab switcher. It now shows as a proper rounded square on the latest macOS, instead of shrunk inside a gray tile with thin lines along its edges.",
    ],
  },
  {
    version: "1.4.4",
    date: "November 23, 2026",
    notes: [
      "On macOS, the Lockshot icon in the Dock and the Command-Tab switcher now follows the system's rounded-square shape exactly, so the thin lines along its top and bottom edges are gone.",
    ],
  },
  {
    version: "1.4.3",
    date: "November 23, 2026",
    notes: [
      "On macOS, Lockshot has a new icon in the Dock and the Command-Tab switcher, so it's easier to tell apart from Dispatch, Recon, and Shipyard at a glance. The logo inside the app and everywhere else is unchanged.",
      "On macOS, the first setup step asks for Accessibility (used by Scrolling Capture) right below Screen Recording, so both permissions are out of the way at once. It's optional: skip it and allow it later in Settings.",
    ],
  },
  {
    version: "1.4.2",
    date: "November 23, 2026",
    notes: [
      "The GitHub link and the version number moved from the bottom of the window into the tab bar, next to the settings gear, and the bar along the bottom is gone. Click the version to open the Change Log, as before.",
    ],
  },
  {
    version: "1.4.1",
    date: "November 23, 2026",
    notes: [
      "On macOS the window's close, minimize and zoom buttons sit in the tab bar, so there's no separate title bar strip above the tabs. Drag the window by any empty part of the tab bar, or double-click it to zoom.",
    ],
  },
  {
    version: "1.4.0",
    date: "November 23, 2026",
    notes: [
      "Drag with the Numbered step tool to add a cone pointing at something. Drag the dot at its tip to re-aim it; hold Shift for 45° angles.",
      "The editor opens on the desktop (Space) and screen you captured on. To always use one screen, pick it in Settings › General › Open the editor on.",
      "The window sizes itself to each capture so it shows at 1:1, and fits captures too big for the screen. New settings in General turn this off or always open at 1:1.",
      "Scrolling Capture can pick a window: hover to highlight it, then click the part that scrolls.",
      "Scrolling Capture keeps other windows and the mouse pointer out of the pages.",
      "Area capture with more than one display no longer shows one screen's image squished onto another.",
    ],
  },
  {
    version: "1.3.5",
    date: "November 22, 2026",
    notes: [
      "While Scrolling Capture reads the text (OCR) after it stops, the Saving notice has a Skip button. Skip stops the reading right away; the pages and the long image are still saved, along with the text read so far.",
      "In the light theme, the logo on the home screen sits on its dark rounded tile, so it no longer shows rough dark edges and pale lettering on the light background.",
    ],
  },
  {
    version: "1.3.4",
    date: "November 21, 2026",
    notes: [
      "Dragging the file icon in the preview's corner onto the Desktop or a Finder folder now drops the file there. Before, Finder took the drop but wrote nothing. Dropping on a browser, a chat or another app works as before, even with a big capture dropped the instant it is grabbed.",
      "The file icon picks up a drag the moment you move, even with a quick flick, and every grab works. Before, a fast drag often ended before it began, and the grab after each drag did nothing.",
      "Start a Scrolling Capture from the buttons at the top right of the window, between Capture window and Capture screen, as on the home screen.",
    ],
  },
  {
    version: "1.3.3",
    date: "November 21, 2026",
    notes: [
      "Scrolling Capture no longer repeats the bottom of the page in the long image. When a page reached its end on a list of look-alike rows, like a GitHub or email list, a last scroll that moved nothing could be taken for a small one and part of the page was stitched on again.",
      "Scrolling Capture no longer pauses on a page while the text is read. The first capture after installing or updating could sit on one page for 15 seconds or more while macOS loaded its text-reading models; now scrolling carries on and the text catches up while it saves.",
    ],
  },
  {
    version: "1.3.2",
    date: "November 21, 2026",
    notes: [
      "Scrolling Capture no longer stops after one page when the middle of the selected area is over something that does not scroll, like a still window or a header. Lockshot now tries other spots in the area until one scrolls, and keeps scrolling there. If nothing in the area scrolls, it says so.",
      "Saving text from the first Scrolling Capture after installing or updating is quicker. macOS loads its text-reading models the first time a new version reads text, which could take a while, so Lockshot now does that in the background when it starts.",
      "When Scrolling Capture finishes, the Saving and Saved notices stay where the progress notice was, instead of jumping to another corner of the screen.",
      "The Saving notice says what Scrolling Capture is doing: stitching the long image, then reading the text (OCR), with how many parts are read so far on a long capture.",
    ],
  },
  {
    version: "1.3.1",
    date: "November 21, 2026",
    notes: [
      "Clearer setup steps for Screen Recording and Accessibility on macOS. Allow access opens System Settings right on the list you need, so the steps now just say to turn on the switch next to Lockshot instead of pointing you through Privacy & Security menus.",
    ],
  },
  {
    version: "1.3.0",
    date: "November 21, 2026",
    notes: [
      "Scrolling Capture selects an area instead of a window. Drag over the part of the screen to scroll, like a chat thread or a web page, or click for the whole screen. Lockshot scrolls the middle of it and saves just that area as pages, a long image or text, as before. A white border frames the area while it runs, and the progress notice keeps out of it, so neither lands in the pages.",
      "On macOS and Windows the mouse pointer is locked in place while Scrolling Capture runs, so bumping the mouse no longer ends it early. Press Esc or the scrolling hotkey again to stop.",
      "Selected text in a text box keeps its color while you edit it, with a light highlight behind it, instead of turning white and blending into a white outline.",
      "Selected text now shows a resize dot on its lower-right corner, so you can make it bigger or smaller without opening it for editing first.",
      "Home has an Open screenshot folder link under Open image… that opens the folder your captures go to in Finder, File Explorer or your file manager. The folder settings have an Open button too.",
    ],
  },
  {
    version: "1.2.0",
    date: "November 20, 2026",
    notes: [
      "Hold Shift with the Highlighter to draw a straight horizontal highlight.",
      "Hold Shift with the Pen to draw a straight line, horizontal or vertical depending on which way you drag. Let go of Shift mid-stroke to go back to freehand.",
      "Select a rectangle, ellipse, line or arrow to get a resize dot, like the one on Redact boxes. Drag the dot on a rectangle or ellipse's lower-right corner to change its size, or the dot on a line or arrow's lower-right end to make it longer or shorter. The stroke stays the same thickness. Hold Shift to keep a rectangle or ellipse square, or a line at 45° steps.",
    ],
  },
  {
    version: "1.1.0",
    date: "November 20, 2026",
    notes: [
      "Capture Window (⌥⇧5): click a window to capture just that window.",
      "Scrolling Capture (⌥⇧6): click inside a window and Lockshot scrolls it a page at a time, saving every page to a new folder until it reaches the end. Made for backing up long Slack, Discord and Teams threads. Scroll down, or up to save a thread's history. Esc, Stop or moving the mouse ends it early. Options are in Settings › General; on macOS it asks for Accessibility permission the first time.",
      "Scrolling Capture also joins the pages into one long image as it goes, with no overlap and the window's header and message box kept once. Choose pages and a long image, just the image, or just the pages in Settings › General.",
      "On macOS, Scrolling Capture can save the text of the thread too: turn on Save the text and the messages are read off the pages into Text.txt, on your Mac.",
      "Home shows all four capture buttons in one row.",
      "Save Without Editing: turn it on from the menu bar icon or Settings and every capture is saved straight to a file in your default format, without opening the editor. A small notice in the corner shows each one, with Edit to open it for markup. Pick a separate folder for these in Settings › General.",
      "Annotations are the same size on every screenshot. A size looks the same at 1:1 zoom whether the capture is a small area or a full Retina screen, instead of growing with the image.",
      "The back end of an arrow is rounded, like the Line tool.",
      "The editor remembers your tool, shape, color, size and Redact style after you quit and reopen Lockshot.",
      "Select a Redact box to get a dot on its corner, and drag the dot to resize the box. Hold Shift to keep it square.",
      "Settings no longer has an About tab. The version and GitHub link are in the status bar at the bottom of the window.",
      "Toast messages appear in the bottom-left corner, just above the status bar, and their close button is a plain × that lights up on hover, matching Recon and Shipyard.",
      "New setting on macOS: Keep running in the background. With it on (the default), ⌘Q closes the window and leaves Lockshot in the menu bar so your hotkeys keep working. Quit Lockshot from the menu bar icon to stop it.",
    ],
  },
  {
    version: "1.0.0",
    date: "November 20, 2026",
    notes: [
      "Redact (B) replaces Pixelate, with three styles: Pixelate, solid white or solid black.",
      "Pixelate is cleaner and adapts to the box: fine blocks on small areas, bigger blocks on large ones.",
      "The file name, format and Save buttons moved into the toolbar, and the bottom bar is gone.",
      "Drag the file icon in the preview's corner out of the window to drop the image as a file anywhere.",
      "Zoom controls and the image size sit in the preview's lower-left corner.",
      "Arrow has its own button; the other drawing tools and the Redact styles are split buttons.",
      "Click any annotation to select or move it. There's no separate Select tool.",
      "Drag the corner dot on a text box to resize it, and pick its outline from the Text outline menu.",
      "Crop has Apply (Enter) and Cancel (Esc).",
      "Thicker default annotation sizes, a new Extra large size, and a new color set with pink as default.",
      "Settings has a JSON page for editing, importing and exporting settings.json.",
      "If macOS's own screenshot shortcuts still own a Lockshot hotkey, Lockshot says so and can turn them off for you, with Undo.",
      "On a Mac with a PC keyboard, PrtSc can be your capture key: click Use PrtSc (PC keyboard) in Settings → Hotkeys for PrtSc (area) and Shift+PrtSc (screen).",
      "On Windows 11, if the Snipping Tool still owns PrtSc, Lockshot says so and opens the setting to turn it off.",
      "Lockshot starts at login. Turn it off in Settings → General.",
      "Setup's Screen Recording step and the Home tab icon are tidied up.",
    ],
  },
  {
    version: "0.2.0",
    date: "November 19, 2026",
    notes: [
      "Each screenshot, and each image you open, gets its own Editor tab named after its file. Every tab keeps its own annotations, undo history, crop and file name while you switch between them, and closing a tab frees its memory.",
      "⌘W (Ctrl+W on Windows and Linux) closes the tab you're on, working back to Home, and only then closes the window. Lockshot keeps running in the menu bar.",
      "On macOS, Lockshot has a full menu bar, with Settings (⌘,) and Check for Updates in the Lockshot menu.",
      "Home walks through setup one step at a time: allow Screen Recording, pick your hotkeys, then find Lockshot in the menu bar. The capture buttons appear once setup is done, and the Screen Recording card comes back if access is ever turned off.",
      "The Home tab is a home icon in the corner, and stays put while lots of screenshot tabs scroll past it. The tab bar no longer shows a scrollbar; scroll it with the wheel or a swipe, and the tab you're on is always in view.",
      "Capture Area no longer dims the screen or draws guide lines that trailed the mouse. You get the normal crosshair pointer, and the selection is a solid white outline.",
      "The editor sits on a plain neutral grey instead of a checkerboard, and its toolbar no longer changes height when Reset or Clear crop appears.",
      "The export bar is a single row, with the file name, format, and buttons all the same height. Choose where Save puts files in Settings.",
      "The hotkeys shown on Home's capture buttons are easier to read.",
    ],
  },
  {
    version: "0.1.2",
    date: "November 19, 2026",
    notes: [
      "Capture Area no longer quits Lockshot on macOS.",
      "Captures show up in the editor again, and Capture Area's selection overlay appears, instead of an empty editor or nothing at all.",
      "Capture Area opens almost instantly instead of after a few seconds. The overlay covers the whole display right away, and your first drag starts the selection.",
      "The Drag to capture hint sits at the bottom of the screen, clear of the notch and menu bar.",
    ],
  },
  {
    version: "0.1.1",
    date: "November 19, 2026",
    notes: [
      "On macOS 26 and later, the app icon fills its rounded square on a dark olive background instead of sitting on a plain grey tile in the Dock, Finder, and Launchpad.",
    ],
  },
  {
    version: "0.1.0",
    date: "November 19, 2026",
    notes: [
      "Lockshot lives in the menu bar on macOS and the system tray on Windows and Linux, with Capture Area, Capture Screen, Hotkeys and Settings in its menu. Closing the window keeps it running.",
      "Capture an area by dragging over a frozen image of your screens, so menus and hover states stay put. Click without dragging to take the whole screen, or press Esc to cancel.",
      "Global hotkeys default to ⌥⇧4 for an area and ⌥⇧3 for the whole screen (Alt+Shift on Windows and Linux). Change them in Settings by pressing the new keys, or switch to the system screenshot keys with step-by-step instructions for freeing them.",
      "On macOS, Lockshot checks for Screen Recording permission before each capture and walks you through allowing it in System Settings.",
      "Mark up captures with arrows, lines, rectangles, ellipses, a pen, a highlighter, text, numbered steps, pixelate for hiding sensitive details, and crop. Shapes can be selected, moved, restyled and undone.",
      "The export bar shows the file type, an editable file name (Screenshot-date-time by default) and the save folder. Save as PNG, JPG, HEIC, TIFF, GIF, BMP or PDF, or copy the image to the clipboard.",
      "The Home tab has quick buttons to capture an area or the screen, and a short setup guide for permissions, hotkeys and the menu bar icon. An Editor tab opens beside it whenever you take a capture or open an image, and closes when you're done.",
      "Open an existing PNG, JPG, GIF, BMP, TIFF or HEIC image to mark it up, from Open image… on Home or by dropping the file on the window.",
      "On Linux under Wayland, bind lockshot --area and lockshot --screen to keys in your desktop's settings.",
    ],
  },
];
