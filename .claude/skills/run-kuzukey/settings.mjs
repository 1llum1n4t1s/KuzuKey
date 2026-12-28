// 設定アプリの frontend を vite の開発表示で起動し、headless Chrome で設定を 1 つ切り替えて撮影する。
// Tauri の IPC はページ内で模擬するので、実際の設定ファイルと常駐中の server には触れない。
// 使い方（リポジトリ直下）: bun --no-env-file .claude/skills/run-kuzukey/settings.mjs [出力先フォルダー]
import fs from "node:fs";
import os from "node:os";
import path from "node:path";
import { spawn } from "node:child_process";
import { fileURLToPath } from "node:url";

const REPO = path.resolve(path.dirname(fileURLToPath(import.meta.url)), "../../..");
const FRONTEND = path.join(REPO, "frontend");
const CHROME = process.env.CHROME_PATH ?? path.join(process.env.ProgramFiles, "Google/Chrome/Application/chrome.exe");
const PORT = 14231;
const outDir = path.resolve(process.argv[2] ?? path.join(os.tmpdir(), "run-kuzukey"));
fs.mkdirSync(outDir, { recursive: true });

// ページより先に入れる IPC の模擬。保存された設定はページ内の変数に持つ
function mockTauri() {
  let config = {
    version: "0.1.0",
    zenzai: { enable: false, profile: "", backend: "cpu" },
    appearance: { font_family: "", font_size: 16, theme: "light", bold: false, show_gloss: true },
    keys: { template: "msime", custom: false, muhenkan: "none", henkan: "none", ctrl_space: "none",
      shift_space: "none", space_width: "auto", number_width: "half", rewrite: "none" },
    input: { live_conversion: true, roman_recovery: true, typo_correction: true, proofreading: true,
      initial_mode: "kana", app_modes: [] },
    candidates: { hiragana: true, katakana: true, half_katakana: false, romaji: true, charset: "all",
      prediction: true, number_width: "half" },
    learning: { enable: true, threshold: 1, record_corrections: true },
    update: { auto_update: true },
    dictionary_sync: { enable: false, folder: "", drive_account: "", drive_connection: "" },
    rewrite: { enable: false, selection_button: true, translate_to: "en" },
  };
  window.__saved = [];
  let callbackId = 0;
  window.__TAURI_INTERNALS__ = {
    metadata: { currentWindow: { label: "main" }, currentWebview: { label: "main", windowLabel: "main" } },
    transformCallback: () => ++callbackId,
    unregisterCallback: () => {},
    invoke: async (command, args) => {
      if (command === "get_config") return structuredClone(config);
      if (command === "update_config") {
        config = structuredClone(args.newConfig);
        window.__saved.push(config);
        return null;
      }
      if (command === "bundled_font") throw "開発表示には同梱フォントがない";
      if (command === "list_apps" || command === "list_fonts") return [];
      if (command.startsWith("plugin:event|")) return ++callbackId;
      return null;
    },
  };
  window.__TAURI_EVENT_PLUGIN_INTERNALS__ = { unregisterListener: () => {} };
}

const sleep = (ms) => new Promise((r) => setTimeout(r, ms));
async function until(label, check) {
  for (let i = 0; i < 150; i++) {
    const value = await check().catch(() => null);
    if (value) return value;
    await sleep(200);
  }
  throw new Error(`時間切れ: ${label}`);
}

// Windows アカウントのロック防止: 起動前に Local State を書く（省かない）
const profile = fs.mkdtempSync(path.join(outDir, "profile-"));
fs.writeFileSync(path.join(profile, "Local State"), JSON.stringify({
  password_manager: { os_password_blank: false, os_password_last_changed: "9223372036854775000" },
}));

let vite, chrome, socket, send;
const errors = [];
try {
  let viteLog = "";
  // PATH の node は中継役のことがあり、止めても子が残る。自分と同じ bun で直接動かす
  vite = spawn(process.execPath, ["--no-env-file", "node_modules/vite/bin/vite.js","--port", String(PORT), "--host", "127.0.0.1"],
    { cwd: FRONTEND, windowsHide: true });
  vite.stdout.on("data", (d) => { viteLog += d; });
  vite.stderr.on("data", (d) => { viteLog += d; });
  const url = `http://127.0.0.1:${PORT}/`;
  await until("vite の起動", async () => {
    if (vite.exitCode !== null) throw new Error(viteLog);
    return viteLog.includes("ready") && (await fetch(url)).ok;
  }).catch((e) => { throw new Error(`${e.message}\n${viteLog}`); });
  console.log(`vite PID ${vite.pid} ${url}`);

  chrome = spawn(CHROME, ["--headless=new", "--remote-debugging-port=0", `--user-data-dir=${profile}`,
    "--no-first-run", "--window-size=1100,800", "about:blank"], { stdio: "ignore", windowsHide: true });
  const portFile = path.join(profile, "DevToolsActivePort");
  const debugPort = await until("Chrome の起動", async () => fs.readFileSync(portFile, "utf8").split("\n")[0]);
  const target = await until("ページ", async () =>
    (await (await fetch(`http://127.0.0.1:${debugPort}/json/list`)).json()).find((t) => t.type === "page"));
  console.log(`Chrome PID ${chrome.pid}`);

  socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise((ok, ng) => { socket.onopen = ok; socket.onerror = ng; });
  const pending = new Map();
  let id = 0;
  socket.onmessage = (event) => {
    const message = JSON.parse(event.data);
    if (message.method === "Runtime.exceptionThrown") errors.push(message.params.exceptionDetails.exception?.description);
    if (message.method === "Runtime.consoleAPICalled" && message.params.type === "error")
      errors.push(message.params.args.map((a) => a.value ?? a.description).join(" "));
    pending.get(message.id)?.(message);
  };
  send = (method, params = {}) => new Promise((ok, ng) => {
    pending.set(++id, (m) => (m.error ? ng(new Error(m.error.message)) : ok(m.result)));
    socket.send(JSON.stringify({ id, method, params }));
  });
  const evaluate = async (expression) =>
    (await send("Runtime.evaluate", { expression, returnByValue: true })).result.value;
  const shot = async (name) => {
    const file = path.join(outDir, `${name}.png`);
    fs.writeFileSync(file, Buffer.from((await send("Page.captureScreenshot")).data, "base64"));
    console.log(`撮影: ${file}`);
  };

  await send("Runtime.enable");
  await send("Page.enable");
  await send("Page.addScriptToEvaluateOnNewDocument", { source: `(${mockTauri})()` });
  await send("Page.navigate", { url });
  const liveSwitch = `document.querySelector('[role=switch]')`;
  await until("設定画面", () => evaluate(`${liveSwitch}?.getAttribute('aria-checked') === 'true'`));
  await sleep(500);
  await shot("settings-before");
  await evaluate(`${liveSwitch}.click()`);
  await until("保存", () => evaluate(
    `window.__saved.at(-1)?.input.live_conversion === false && ${liveSwitch}.getAttribute('aria-checked') === 'false'`));
  await sleep(500);
  await shot("settings-after");
  console.log("ライブ変換をオフにした: update_config の live_conversion=false");
  if (errors.length) throw new Error(`コンソールエラー:\n${errors.join("\n")}`);
  console.log("OK");
} finally {
  // この driver が起動した Chrome と vite だけを終了する
  if (chrome) {
    const exited = new Promise((r) => chrome.once("exit", r));
    await Promise.race([send?.("Browser.close").catch(() => {}), sleep(3000)]);
    await Promise.race([exited, sleep(5000)]);
    chrome.kill();
  }
  socket?.close();
  vite?.kill();
  fs.rmSync(profile, { recursive: true, force: true, maxRetries: 10, retryDelay: 300 });
}
