// Drives headless Edge through the DevTools protocol for real_live_reload.rs (roadmap 43.7,
// design updates BX 9). Built from hot-reload-check.js, but the Rust test decides what happens
// and when: it changes the project's files and starts and stops the project itself, and asks
// this script to open tabs and to read what their pages show.
//
// Commands come on stdin, one per line: "<id> <command> <arguments>". Each answer is one line
// on stdout: "ANSWER <id> <json>" (or "ANSWER <id> {"error": "..."}"). Commands:
//   open <tab> <url>      opens a new tab with the page; answers once the page has loaded
//   navigate <tab> <url>  loads a page in a tab again; answers once it has loaded
//   mark <tab>            sets a mark in the page's script state; a reload loses it
//   state <tab>           what the tab's page shows and did (see readState)
//   close <tab>           closes a tab
//   quit                  closes the browser and ends (also when stdin ends)
//
// Usage: node live-reload-check.js <msedge.exe> <profile folder> <host resolver rules or "">
const { spawn } = require('child_process');
const fs = require('fs');
const path = require('path');
const readline = require('readline');

const [edge, profile, resolverRules] = process.argv.slice(2);

/** The path of PenDevo's live reload stream, to count the tab's stream requests. */
const STREAM_PATH = '/__pendevo/live';

/** The longest wait for a page's load event, in milliseconds. */
const LOAD_TIMEOUT = 60000;

fs.rmSync(profile, { recursive: true, force: true });
fs.mkdirSync(profile, { recursive: true });
const browserArguments = [
  '--headless=new',
  '--remote-debugging-port=0',
  '--user-data-dir=' + profile,
  '--ignore-certificate-errors',
  '--no-first-run',
  '--no-default-browser-check',
  '--disable-extensions',
  // Background tabs keep their timers and streams, as a visible tab would.
  '--disable-background-timer-throttling',
  '--disable-renderer-backgrounding',
  '--disable-backgrounding-occluded-windows',
];
if (resolverRules) {
  browserArguments.push('--host-resolver-rules=' + resolverRules);
}
browserArguments.push('about:blank');
const browser = spawn(edge, browserArguments, { stdio: 'ignore' });

/** The browser's DevTools port, once it is known. */
let devToolsPort = null;

/** The open tabs by the test's name for them. */
const tabs = new Map();

/**
 * Waits a while.
 * @param {number} milliseconds - how long.
 * @returns {Promise} done after the wait.
 */
function sleep(milliseconds) {
  return new Promise(function (resolve) { setTimeout(resolve, milliseconds); });
}

/**
 * Writes one answer line for the Rust test.
 * @param {string} id - the command's id.
 * @param {Object} value - the answer.
 */
function answer(id, value) {
  process.stdout.write('ANSWER ' + id + ' ' + JSON.stringify(value) + '\n');
}

/**
 * Waits for the browser's DevTools port, which Edge writes to its profile folder.
 * @returns {Promise<string>} the port.
 */
async function waitForDevTools() {
  for (let attempt = 0; attempt < 150; attempt += 1) {
    try {
      const text = fs.readFileSync(path.join(profile, 'DevToolsActivePort'), 'utf8');
      const port = text.split('\n')[0].trim();
      if (port) {
        return port;
      }
    } catch (error) {
      // Not written yet.
    }
    await sleep(200);
  }
  throw new Error('Edge wrote no DevToolsActivePort');
}

/**
 * Connects to a tab's page target and starts counting what it does.
 * @param {Object} target - the target from /json/new.
 * @returns {Promise<Object>} the tab: its socket, counters and lists.
 */
async function attach(target) {
  const socket = new WebSocket(target.webSocketDebuggerUrl);
  await new Promise(function (resolve, reject) {
    socket.addEventListener('open', resolve);
    socket.addEventListener('error', reject);
  });
  const tab = {
    target: target,
    socket: socket,
    nextId: 0,
    waiting: new Map(),
    navigations: 0,
    loads: 0,
    requests: [],
    console: [],
  };
  socket.addEventListener('message', function (event) {
    const message = JSON.parse(event.data);
    if (message.id && tab.waiting.has(message.id)) {
      tab.waiting.get(message.id)(message);
      tab.waiting.delete(message.id);
      return;
    }
    const params = message.params || {};
    if (message.method === 'Page.loadEventFired') {
      tab.loads += 1;
    } else if (message.method === 'Page.frameNavigated') {
      if (!params.frame.parentId) {
        tab.navigations += 1;
      }
    } else if (message.method === 'Network.requestWillBeSent') {
      tab.requests.push(params.request.url);
    } else if (message.method === 'Runtime.consoleAPICalled') {
      const parts = params.args.map(function (argument) {
        return argument.value !== undefined ? String(argument.value) : String(argument.description);
      });
      tab.console.push(params.type + ': ' + parts.join(' '));
    } else if (message.method === 'Runtime.exceptionThrown') {
      const details = params.exceptionDetails;
      const description = details.exception ? details.exception.description : '';
      tab.console.push('exception: ' + details.text + ' ' + description);
    } else if (message.method === 'Log.entryAdded') {
      tab.console.push(params.entry.level + ': ' + params.entry.text);
    }
  });
  await send(tab, 'Network.enable');
  await send(tab, 'Log.enable');
  await send(tab, 'Runtime.enable');
  await send(tab, 'Page.enable');
  return tab;
}

/**
 * Sends a DevTools command to a tab.
 * @param {Object} tab - the tab.
 * @param {string} method - the command.
 * @param {Object} params - its parameters.
 * @returns {Promise<Object>} the answer message.
 */
function send(tab, method, params) {
  tab.nextId += 1;
  const sent = tab.nextId;
  tab.socket.send(JSON.stringify({ id: sent, method: method, params: params || {} }));
  return new Promise(function (resolve) { tab.waiting.set(sent, resolve); });
}

/**
 * Evaluates an expression in a tab's page.
 * @param {Object} tab - the tab.
 * @param {string} expression - the expression.
 * @returns {Promise<*>} its value, or null when it threw.
 */
async function evaluate(tab, expression) {
  const result = await send(tab, 'Runtime.evaluate', { expression: expression, returnByValue: true });
  if (!result.result || result.result.exceptionDetails) {
    return null;
  }
  return result.result.result.value;
}

/**
 * Loads a page in a tab and waits for its load event.
 * @param {Object} tab - the tab.
 * @param {string} url - the page.
 * @returns {Promise<boolean>} true when the page fired its load event in time.
 */
async function load(tab, url) {
  const loadsBefore = tab.loads;
  await send(tab, 'Page.navigate', { url: url });
  for (let waited = 0; waited < LOAD_TIMEOUT; waited += 100) {
    if (tab.loads > loadsBefore) {
      return true;
    }
    await sleep(100);
  }
  return false;
}

/** What readState evaluates in the page: the page's own view of itself, as JSON text. */
const PAGE_STATE = `JSON.stringify((function () {
  function colorOf(id) {
    var element = document.getElementById(id);
    return element ? getComputedStyle(element).color : null;
  }
  var live = window.__pendevoLive;
  var sheets = [];
  var links = document.querySelectorAll('link[rel="stylesheet"]');
  for (var index = 0; index < links.length; index += 1) {
    sheets.push(links[index].href);
  }
  var text = document.getElementById('text');
  return {
    url: location.href,
    mark: window.__pendevoTestMark || null,
    live: live ? { updates: live.updates, run: live.run, leading: live.leading } : null,
    scripts: document.querySelectorAll('script[src="/__pendevo/live.js"]').length,
    colorA: colorOf('a'),
    colorB: colorOf('b'),
    colorC: colorOf('c'),
    text: text ? text.textContent : null,
    sheets: sheets
  };
}()))`;

/**
 * Reads what a tab's page shows and what the tab did.
 * @param {Object} tab - the tab.
 * @returns {Promise<Object>} the page's state with the tab's counters: navigations, loads,
 *   streams (requests of the live reload stream), requests and console lines.
 */
async function readState(tab) {
  const text = await evaluate(tab, PAGE_STATE);
  const page = text ? JSON.parse(text) : {};
  let streams = 0;
  for (let index = 0; index < tab.requests.length; index += 1) {
    if (new URL(tab.requests[index]).pathname === STREAM_PATH) {
      streams += 1;
    }
  }
  page.navigations = tab.navigations;
  page.loads = tab.loads;
  page.streams = streams;
  page.requests = tab.requests;
  page.console = tab.console;
  return page;
}

/**
 * Returns a tab by name, or throws when there is none.
 * @param {string} name - the tab's name.
 * @returns {Object} the tab.
 */
function tabNamed(name) {
  const tab = tabs.get(name);
  if (!tab) {
    throw new Error('no tab ' + name);
  }
  return tab;
}

/**
 * Runs one command line and writes its answer.
 * @param {string} line - "<id> <command> <arguments>".
 * @returns {Promise<boolean>} false after quit.
 */
async function runCommand(line) {
  const parts = line.trim().split(' ');
  const id = parts[0];
  const command = parts[1];
  const tabName = parts[2];
  const url = parts[3];
  try {
    if (command === 'quit') {
      answer(id, { quit: true });
      return false;
    }
    if (command === 'open') {
      const created = await fetch('http://127.0.0.1:' + devToolsPort + '/json/new?about:blank', { method: 'PUT' });
      const tab = await attach(await created.json());
      tabs.set(tabName, tab);
      const loaded = await load(tab, url);
      const state = await readState(tab);
      state.loaded = loaded;
      answer(id, state);
    } else if (command === 'navigate') {
      const tab = tabNamed(tabName);
      const loaded = await load(tab, url);
      const state = await readState(tab);
      state.loaded = loaded;
      answer(id, state);
    } else if (command === 'mark') {
      const tab = tabNamed(tabName);
      await evaluate(tab, "window.__pendevoTestMark = 'kept'");
      answer(id, await readState(tab));
    } else if (command === 'state') {
      answer(id, await readState(tabNamed(tabName)));
    } else if (command === 'close') {
      const tab = tabNamed(tabName);
      tab.socket.close();
      await fetch('http://127.0.0.1:' + devToolsPort + '/json/close/' + tab.target.id);
      tabs.delete(tabName);
      answer(id, { closed: tabName });
    } else {
      answer(id, { error: 'unknown command ' + command });
    }
  } catch (error) {
    answer(id, { error: String(error && error.stack ? error.stack : error) });
  }
  return true;
}

/** Waits for the browser, then runs the commands from stdin one after the other. */
async function main() {
  devToolsPort = await waitForDevTools();
  process.stdout.write('READY\n');
  const lines = readline.createInterface({ input: process.stdin });
  let running = true;
  for await (const line of lines) {
    if (!line.trim()) {
      continue;
    }
    running = await runCommand(line);
    if (!running) {
      break;
    }
  }
  for (const tab of tabs.values()) {
    tab.socket.close();
  }
  browser.kill();
  process.exit(0);
}

main().catch(function (error) {
  process.stdout.write('FATAL ' + error.stack + '\n');
  browser.kill();
  process.exit(1);
});
