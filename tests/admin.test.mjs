import test from "node:test";
import assert from "node:assert/strict";
import { readFileSync } from "node:fs";
import { lib } from "./load.mjs";

const { dict } = await lib("i18n");
const read = (p) => readFileSync(new URL(`../${p}`, import.meta.url), "utf8");

test("where Windows wants an administrator there is a button for it, and only where a Yes is enough", () => {
  const button = read("src/lib/AdminRestart.svelte");
  assert.match(button, /\{#if admin\.rights === "can"\}/, "not for an account that is none, nor when it runs so already");
  assert.match(button, /await invoke\("restart_as_admin"\)/);
  assert.match(button, /e === "declined" \? "adminDeclined" : "adminFailed"/);
  const page = read("src/routes/+page.svelte");
  assert.match(page, /m\?\.fps\?\.error === "denied"\}<AdminRestart \/>/, "FPS, under the sentence that says so");
  const menu = read("src/lib/AppMenu.svelte");
  assert.match(menu, /key === "ctrlDenied" && admin\.rights === "admin" \? "ctrlProtected" : key/, "an administrator is not told to be one");
  for (const k of ["adminRestart", "adminBusy", "adminTip", "adminDeclined", "adminFailed"]) assert.ok(dict.en[k] && dict.tr[k], k);
});

test("the restart: this PulseTray ends only after the Yes, and the new one waits for it", () => {
  const lib = read("src-tauri/src/lib.rs");
  const cmd = lib.match(/async fn restart_as_admin\([\s\S]*?\n\}\n/)[0];
  assert.match(cmd, /admin::rights\(\) != admin::Rights::Can/);
  assert.match(cmd, /settle::restart_args\(&args, std::process::id\(\)\)/, "--wait-pid");
  assert.ok(cmd.indexOf("admin::start_again") < cmd.indexOf("app.exit(0)"));
  assert.match(cmd, /start_again\(&args, owner, &hold\)\)\.await\.map_err\(\|e\| e\.to_string\(\)\)\?\?;/, "a No leaves everything as it was");
  assert.match(lib, /start::wait_for_previous_instance\(\);\s+settle::wait_for_its_web_views\(\);/, "an administrator's web views need the folder for themselves");
  assert.match(lib, /admin::let_ordinary_starts_in\(&app\.config\(\)\.identifier\)/, "a second start still finds the one that runs");
  assert.doesNotMatch(lib + read("src-tauri/src/apps.rs"), /ShellExecuteW|"explorer\.exe"/, "what an administrator's PulseTray opens is opened by the desktop");
  assert.match(lib, /admin::prepare\(\);\s+start::wait_for/, "before anything else");
  assert.match(read("src-tauri/src/admin.rs"), /app_kit::updater::start_with\(start_ordinary\)/, "an update ends it: the new version is an ordinary one");
});
