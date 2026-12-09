// Opens a page in headless Edge through the DevTools protocol and prints what it loaded:
// every request URL, the requests Edge marked as mixed content, WebSockets, and console and
// browser log lines. Used by real_https.rs (roadmap 12.6, mixed content).
// Usage: node browser-check.js <msedge.exe> <url> <seconds> <profile folder>
const { spawn } = require('child_process');
const fs = require('fs');
const path = require('path');

const [edge, url, seconds, profile] = process.argv.slice(2);
fs.rmSync(profile, { recursive: true, force: true });
fs.mkdirSync(profile, { recursive: true });
const browser = spawn(edge, [
  '--headless=new',
  '--remote-debugging-port=0',
  '--user-data-dir=' + profile,
  '--ignore-certificate-errors',
  '--no-first-run',
  '--no-default-browser-check',
  '--disable-extensions',
  'about:blank',
], { stdio: 'ignore' });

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
  function send(method, params) {
    id += 1;
    socket.send(JSON.stringify({ id: id, method: method, params: params || {} }));
  }
  const result = { requests: [], mixed: [], websockets: [], logs: [], console: [], responses: [], failed: [] };
  let loaded = false;
  socket.addEventListener('message', function (event) {
    const message = JSON.parse(event.data);
    const params = message.params || {};
    if (message.method === 'Page.loadEventFired') {
      loaded = true;
    }
    if (message.method === 'Network.requestWillBeSent') {
      result.requests.push(params.request.url);
      const kind = params.request.mixedContentType;
      if (kind && kind !== 'none') {
        result.mixed.push(kind + ' ' + params.request.url);
      }
    } else if (message.method === 'Network.responseReceived') {
      result.responses.push(params.response.status + ' ' + params.response.url);
    } else if (message.method === 'Network.loadingFailed') {
      result.failed.push(params.errorText + ' ' + (params.blockedReason || '') + ' ' + params.type);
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
  send('Network.enable');
  send('Log.enable');
  send('Runtime.enable');
  send('Page.enable');
  send('Page.navigate', { url: url });
  // Wait for the load event (a cold Edge profile can take a while), then the given seconds
  // more for scripts, hot reload sockets and late requests.
  for (let waited = 0; waited < 60000 && !loaded; waited += 250) {
    await sleep(250);
  }
  result.loaded = loaded;
  await sleep(Number(seconds) * 1000);
  console.log('RESULT ' + JSON.stringify(result));
  socket.close();
  browser.kill();
}

main().catch(function (error) {
  console.log('ERROR ' + error.stack);
  browser.kill();
});
