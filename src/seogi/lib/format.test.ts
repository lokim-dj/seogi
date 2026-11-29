// Run with: bun src/seogi/lib/format.test.ts

import assert from "node:assert/strict";
import { keysLabel as label } from "./format";

const keysLabel = (shortcut: string, mac: boolean) =>
  label(shortcut, mac, { left: "Left", right: "Right" });

// A Mac shortcut is said in words, never in the menu symbols.
assert.equal(keysLabel("ctrl+alt+r", true), "Control+Option+R");
assert.equal(keysLabel("control+option+m", true), "Control+Option+M");
assert.equal(keysLabel("cmd+shift+k", true), "Command+Shift+K");
assert.equal(keysLabel("option+space", true), "Option+Space");
// A key of one side only says which, in the words it is given.
assert.equal(
  label("option_left+space", true, { left: "왼쪽", right: "오른쪽" }),
  "왼쪽 Option+Space",
);
assert.equal(keysLabel("option_left+space", true), "Left Option+Space");
assert.equal(keysLabel("ctrl_right+space", false), "Right Ctrl+Space");
assert.doesNotMatch(keysLabel("ctrl+alt+shift+cmd+r", true), /[⌃⌥⇧⌘]/);

// Windows keeps its own names.
assert.equal(keysLabel("ctrl+alt+r", false), "Ctrl+Alt+R");
assert.equal(keysLabel("option+space", false), "Alt+Space");
assert.equal(keysLabel("super+r", false), "Win+R");

// Spaces around the parts and other keys pass through.
assert.equal(keysLabel(" Ctrl + F5 ", false), "Ctrl+F5");

// Named keys as stored in lower case start with a capital.
assert.equal(keysLabel("f13", true), "F13");
assert.equal(keysLabel("option+f13", true), "Option+F13");
assert.equal(keysLabel("ctrl+return", true), "Control+Return");
assert.equal(keysLabel("option+up", true), "Option+Up");
assert.equal(keysLabel("escape", false), "Esc");
assert.equal(keysLabel("fn", true), "fn");

// Tauri's CmdOrCtrl: the system's own main key.
assert.equal(keysLabel("CmdOrCtrl+Shift+R", true), "Command+Shift+R");
assert.equal(keysLabel("CommandOrControl+Shift+R", false), "Ctrl+Shift+R");

console.log("format: ok");
