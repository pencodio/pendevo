// Opens a page in headless Edge through the DevTools protocol, then changes a CSS file and
// waits until the open page shows the change without a reload (Vite's hot reload). Prints
// what the page loaded (requests, responses, failed loads, WebSockets, console and browser log
// lines) and how the hot reload went. Used by real_laravel.rs (roadmap 29.5).
// Usage: node hot-reload-check.js <msedge.exe> <url> <profile folder> <css file>
//        <host resolver rules or "">
const { spawn } = require('child_process');
const fs = require('fs');
const path = require('path');

const [edge, url, profile, cssFile, resolverRules] = process.argv.slice(2);
const MARKER_RULE = '\nbody{outline:3px solid rgb(1,2,3)}\n';
const MARKER_COLOR = 'rgb(1, 2, 3)';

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
];
if (resolverRules) {
  browserArguments.push('--host-resolver-rules=' + resolverRules);
}
browserArguments.push('about:blank');
const browser = spawn(edge, browserArguments, { stdio: 'ignore' });

function sleep(milliseconds) {
  return new Promise(function (resolve) { setTimeout(resolve, milliseconds); });
}

async function main() {
  let port = null;
  for (let attempt = 0; attempt < 150 && port === null; attempt++) {
    try {
      port = fs.readFileSync(path.join(profile, 'DevToolsActivePort'), 'utf8').split('\n')[0].trim();
    } catch (error) {
      await sleep(200);
    }
  }
  const targets = await (await fetch('http://127.0.0.1:' + port + '/json/list')).json();
  const page = targets.find(function (target) { return target.type === 'page'; });
  const socket = new WebSocket(page.webSocketDebuggerUrl);
  await new Promise(function (resolve) { socket.addEventListener('open', resolve); });
  let id = 0;
  const waiting = new Map();
  function send(method, params) {
    id += 1;
    const sent = id;
    socket.send(JSON.stringify({ id: sent, method: method, params: params || {} }));
    return new Promise(function (resolve) { waiting.set(sent, resolve); });
  }
  async function evaluate(expression) {
    const answer = await send('Runtime.evaluate', { expression: expression, returnByValue: true });
    if (!answer.result || answer.result.exceptionDetails) {
      return null;
    }
    return answer.result.result.value;
  }
  const result = {
    requests: [], mixed: [], websockets: [], logs: [], console: [], responses: [], failed: [],
    navigations: 0,
  };
  let loaded = false;
  socket.addEventListener('message', function (event) {
    const message = JSON.parse(event.data);
    if (message.id && waiting.has(message.id)) {
      waiting.get(message.id)(message);
      waiting.delete(message.id);
      return;
    }
    const params = message.params || {};
    if (message.method === 'Page.loadEventFired') {
      loaded = true;
    } else if (message.method === 'Page.frameNavigated') {
      if (!params.frame.parentId) {
        result.navigations += 1;
      }
    } else if (message.method === 'Network.requestWillBeSent') {
      result.requests.push(params.request.url);
      const kind = params.request.mixedContentType;
      if (kind && kind !== 'none') {
        result.mixed.push(kind + ' ' + params.request.url);
      }
    } else if (message.method === 'Network.responseReceived') {
      result.responses.push(params.response.status + ' ' + params.response.url);
    } else if (message.method === 'Network.loadingFailed') {
      result.failed.push(params.errorText + ' ' + (params.blockedReason || '') + ' '
        + (params.corsErrorStatus ? params.corsErrorStatus.corsError : '') + ' ' + params.type);
    } else if (message.method === 'Network.webSocketCreated') {
      result.websockets.push(params.url);
    } else if (message.method === 'Log.entryAdded') {
      result.logs.push(params.entry.level + ': ' + params.entry.text);
    } else if (message.method === 'Runtime.consoleAPICalled') {
      const parts = params.args.map(function (argument) {
        return argument.value !== undefined ? String(argument.value) : String(argument.description);
      });
      result.console.push(params.type + ': ' + parts.join(' '));
    } else if (message.method === 'Runtime.exceptionThrown') {
      const details = params.exceptionDetails;
      const description = details.exception ? details.exception.description : '';
      result.console.push('exception: ' + details.text + ' ' + description);
    }
  });
  await send('Network.enable');
  await send('Log.enable');
  await send('Runtime.enable');
  await send('Page.enable');
  await send('Page.navigate', { url: url });
  for (let waited = 0; waited < 60000 && !loaded; waited += 250) {
    await sleep(250);
  }
  result.loaded = loaded;
  // Give the Vite client time to open its WebSocket.
  await sleep(3000);
  await evaluate("window.__pendevoMark = 'kept'");
  result.before = await evaluate('getComputedStyle(document.body).outlineColor');
  const navigationsBefore = result.navigations;
  const original = fs.readFileSync(cssFile, 'utf8');
  const changedAt = Date.now();
  fs.writeFileSync(cssFile, original + MARKER_RULE);
  result.hotMs = null;
  try {
    for (let waited = 0; waited < 30000; waited += 200) {
      const state = await evaluate(
        "JSON.stringify([window.__pendevoMark || null, getComputedStyle(document.body).outlineColor])");
      if (state) {
        const [mark, color] = JSON.parse(state);
        result.after = color;
        result.mark = mark;
        if (color === MARKER_COLOR) {
          result.hotMs = Date.now() - changedAt;
          break;
        }
      }
      await sleep(200);
    }
  } finally {
    fs.writeFileSync(cssFile, original);
  }
  result.reloaded = result.navigations !== navigationsBefore || result.mark !== 'kept';
  console.log('RESULT ' + JSON.stringify(result));
  socket.close();
  browser.kill();
}

main().catch(function (error) {
  console.log('ERROR ' + error.stack);
  browser.kill();
});
