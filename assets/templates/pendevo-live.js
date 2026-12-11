// PenDevo live reload (roadmap 43.2, design updates BX 8 and 9).
//
// The Web proxy adds this script to the pages of a PHP project with live reload on. It listens
// to PenDevo's event stream at /__pendevo/live: a changed stylesheet the page links swaps in
// without a reload, any other change reloads the page. Tabs of the same origin share one stream: one tab
// holds a Web Lock and the stream and passes each message on a BroadcastChannel. Nothing is
// shown on the page itself; window.__pendevoLive counts the updates for PenDevo's tests.
(function () {
  'use strict';

  if (window.__pendevoLive) {
    return;
  }

  /** The event stream's address on the project's own domain. */
  var STREAM_PATH = '/__pendevo/live';
  /** The name of the Web Lock and the BroadcastChannel the tabs of an origin share. */
  var SHARED_NAME = 'pendevo-live';
  /** How long the page waits before it asks again after a 404 or 503, in milliseconds. */
  var LONG_WAIT = 30000;
  /** The query parameter that makes a swapped stylesheet's address new. */
  var SWAP_PARAMETER = 'pdv';
  /** The attribute of a stylesheet that is being replaced by its clone. */
  var OLD_MARK = 'data-pendevo-old';

  /** What the page did, read by PenDevo's real test. */
  var state = {
    /** The change batches that swapped stylesheets. */
    updates: 0,
    /** The run id the page keeps: the first non-empty one it saw. */
    run: '',
    /** Whether this tab holds the shared stream. */
    leading: false
  };
  window.__pendevoLive = state;

  /** How long the page waits before it asks again after the stream ended (`retry:`). */
  var retryWait = 2000;
  var retryTimer = 0;
  var greeted = false;
  var stopped = false;
  var reloading = false;
  /** The BroadcastChannel of the origin's tabs; null without Web Locks. */
  var channel = null;
  /** The last hello of the stream, for a tab that joins later. */
  var lastHello = null;

  /**
   * Reloads the page, once. A frame leaves the reload to its top page when that page is of
   * the same origin, since the top page reloads the frame with it.
   */
  function reloadPage() {
    if (reloading || isFrameOfSameOrigin()) {
      return;
    }
    reloading = true;
    location.reload();
  }

  /**
   * Tells whether this page is a frame inside a page of the same origin.
   * @returns {boolean} true for such a frame.
   */
  function isFrameOfSameOrigin() {
    if (window.top === window) {
      return false;
    }
    try {
      return window.top.location.origin === location.origin;
    } catch (error) {
      return false;
    }
  }

  /**
   * Returns a URL's path, decoded when it can be.
   * @param {URL} url - the URL.
   * @returns {string} the path.
   */
  function decodedPath(url) {
    try {
      return decodeURIComponent(url.pathname);
    } catch (error) {
      return url.pathname;
    }
  }

  /**
   * Returns the page's stylesheets of its own origin that are not being replaced.
   * @returns {Array<{link: HTMLLinkElement, path: string}>} each link and its URL path.
   */
  function ownStylesheets() {
    var found = [];
    var links = document.querySelectorAll('link[rel]');
    for (var index = 0; index < links.length; index += 1) {
      var link = links[index];
      var kinds = link.rel.toLowerCase().split(/\s+/);
      if (kinds.indexOf('stylesheet') === -1 || link.hasAttribute(OLD_MARK) || !link.href) {
        continue;
      }
      var url;
      try {
        url = new URL(link.href, location.href);
      } catch (error) {
        continue;
      }
      if (url.origin !== location.origin) {
        continue;
      }
      found.push({ link: link, path: decodedPath(url) });
    }
    return found;
  }

  /**
   * Tells whether a stylesheet's path ends with a changed path, in whole path segments.
   * @param {string} linkPath - the stylesheet's URL path, without its query.
   * @param {string} changed - the changed file's URL path.
   * @returns {boolean} true when they match.
   */
  function endsWithPath(linkPath, changed) {
    if (changed === '') {
      return false;
    }
    if (linkPath === changed) {
      return true;
    }
    var tail = changed.charAt(0) === '/' ? changed : '/' + changed;
    return linkPath.length > tail.length && linkPath.slice(-tail.length) === tail;
  }

  /**
   * Returns the last segment of a path.
   * @param {string} path - the path.
   * @returns {string} the file name.
   */
  function fileName(path) {
    var parts = path.split('/');
    return parts[parts.length - 1];
  }

  /**
   * Returns the other name a stylesheet is built under: X.min.css for X.css, X.css for
   * X.min.css.
   * @param {string} path - the stylesheet's URL path.
   * @returns {string} the path with the other name, or '' when it is no .css file.
   */
  function minifiedTwin(path) {
    if (/\.min\.css$/i.test(path)) {
      return path.replace(/\.min\.css$/i, '.css');
    }
    if (/\.css$/i.test(path)) {
      return path.replace(/\.css$/i, '.min.css');
    }
    return '';
  }

  /**
   * Returns the stylesheets whose path ends with a changed path.
   * @param {string} changed - the changed file's URL path.
   * @param {Array<{link: HTMLLinkElement, path: string}>} sheets - the page's stylesheets.
   * @returns {Array<HTMLLinkElement>} the matching links, maybe none.
   */
  function linksFor(changed, sheets) {
    var found = [];
    for (var index = 0; index < sheets.length; index += 1) {
      if (endsWithPath(sheets[index].path, changed)) {
        found.push(sheets[index].link);
      }
    }
    return found;
  }

  /**
   * Writes a console line when a changed X.css matches no stylesheet while the page loads
   * X.min.css, and the batch did not build X.min.css too (design updates BX 6).
   * @param {string} changed - the changed file's URL path.
   * @param {Array<string>} changedPaths - every path of the batch.
   */
  function warnAboutMinified(changed, changedPaths) {
    var name = fileName(changed);
    if (/\.min\.css$/i.test(name) || changedPaths.indexOf(minifiedTwin(changed)) !== -1) {
      return;
    }
    var minified = fileName(minifiedTwin(changed));
    console.warn('PenDevo live reload: ' + name + ' changed, but this page loads ' + minified +
      '. Turn on debug (WordPress: SCRIPT_DEBUG; Joomla: Debug System) or build ' +
      minified + ' too.');
  }

  /**
   * Returns a stylesheet's address with the swap parameter set to a new value. The rest of
   * the query stays as it was written: `?ver=1` gives `?ver=1&pdv=<time>` and a bare `?abc`
   * gives `?abc&pdv=<time>`; an earlier `pdv` is replaced.
   * @param {string} href - the stylesheet's address.
   * @param {number} time - the new value.
   * @returns {string} the new address.
   */
  function swappedAddress(href, time) {
    var hash = '';
    var hashAt = href.indexOf('#');
    if (hashAt !== -1) {
      hash = href.slice(hashAt);
      href = href.slice(0, hashAt);
    }
    var base = href;
    var kept = [];
    var queryAt = href.indexOf('?');
    if (queryAt !== -1) {
      base = href.slice(0, queryAt);
      var parts = href.slice(queryAt + 1).split('&');
      for (var index = 0; index < parts.length; index += 1) {
        var part = parts[index];
        var name = part.split('=')[0];
        if (part === '' || name === SWAP_PARAMETER) {
          continue;
        }
        kept.push(part);
      }
    }
    kept.push(SWAP_PARAMETER + '=' + String(time));
    return base + '?' + kept.join('&') + hash;
  }

  /**
   * Loads a stylesheet again: a clone with a new address goes in right after it, and the old
   * link is removed once the clone has loaded or failed, so the page never shows unstyled.
   * @param {HTMLLinkElement} link - the stylesheet.
   */
  function refreshStylesheet(link) {
    var parent = link.parentNode;
    if (!parent) {
      return;
    }
    var href = swappedAddress(link.href, Date.now());
    var clone = link.cloneNode(false);
    link.setAttribute(OLD_MARK, '');
    var finished = false;
    function removeOld() {
      if (finished) {
        return;
      }
      finished = true;
      if (link.parentNode) {
        link.parentNode.removeChild(link);
      }
    }
    clone.addEventListener('load', removeOld);
    clone.addEventListener('error', removeOld);
    clone.href = href;
    parent.insertBefore(clone, link.nextSibling);
  }

  /**
   * Swaps the changed stylesheets. A changed path that matches no linked stylesheet reaches
   * the page some other way (WordPress puts small theme stylesheets inline in a `<style>`),
   * so the page reloads once instead; a changed X.css while the page links X.min.css (or the
   * other way round) does not count as such a path. A change without paths (a stylesheet
   * outside the web root) loads every stylesheet of the page's origin again.
   * @param {Array<string>} changedPaths - the URL paths of the changed stylesheets.
   * @returns {boolean} true when the page reloads instead.
   */
  function swapStylesheets(changedPaths) {
    var sheets = ownStylesheets();
    var chosen = [];
    if (changedPaths.length === 0) {
      for (var allIndex = 0; allIndex < sheets.length; allIndex += 1) {
        chosen.push(sheets[allIndex].link);
      }
    }
    for (var pathIndex = 0; pathIndex < changedPaths.length; pathIndex += 1) {
      var changed = String(changedPaths[pathIndex]);
      var links = linksFor(changed, sheets);
      if (links.length === 0) {
        var twin = minifiedTwin(changed);
        if (twin === '' || linksFor(twin, sheets).length === 0) {
          reloadPage();
          return true;
        }
        warnAboutMinified(changed, changedPaths);
      }
      for (var linkIndex = 0; linkIndex < links.length; linkIndex += 1) {
        if (chosen.indexOf(links[linkIndex]) === -1) {
          chosen.push(links[linkIndex]);
        }
      }
    }
    for (var index = 0; index < chosen.length; index += 1) {
      refreshStylesheet(chosen[index]);
    }
    return false;
  }

  /**
   * Handles a hello: the page keeps the first non-empty run id; another non-empty id means
   * the project or PenDevo started again, and the page reloads once. An empty id (the project
   * stopped) only waits, so an open tab never starts a stopped project.
   * @param {string} run - the run id.
   */
  function onHello(run) {
    if (!greeted) {
      greeted = true;
      console.info('PenDevo live reload is on: CSS changes swap in, other changes reload the page.');
    }
    if (!run) {
      return;
    }
    if (!state.run) {
      state.run = run;
      return;
    }
    if (run !== state.run) {
      reloadPage();
    }
  }

  /**
   * Handles one batch of changes.
   * @param {{css: Array<string>, reload: boolean}} data - the batch.
   */
  function onChange(data) {
    if (data.reload) {
      reloadPage();
      return;
    }
    if (swapStylesheets(Array.isArray(data.css) ? data.css : [])) {
      return;
    }
    state.updates += 1;
  }

  /** Stops listening: the switch was turned off. */
  function stop() {
    stopped = true;
    if (retryTimer) {
      clearTimeout(retryTimer);
      retryTimer = 0;
    }
    if (channel) {
      channel.close();
      channel = null;
    }
  }

  /**
   * Handles a message of the stream, from this tab's stream or from the tab that holds it.
   * @param {{event: string, data: Object}} message - the message.
   */
  function handle(message) {
    if (stopped || !message || !message.data) {
      return;
    }
    if (message.event === 'hello') {
      onHello(String(message.data.run || ''));
    } else if (message.event === 'change') {
      onChange(message.data);
    } else if (message.event === 'off') {
      stop();
    }
  }

  /**
   * Passes a message of this tab's stream to the other tabs, then handles it here.
   * @param {{event: string, data: Object}} message - the message.
   */
  function deliver(message) {
    if (message.event === 'hello') {
      lastHello = message;
    }
    if (channel) {
      channel.postMessage(message);
    }
    handle(message);
  }

  /**
   * Reads one block of the stream: its event, data and retry lines.
   * @param {string} block - the lines of one event, without the empty line after them.
   */
  function takeBlock(block) {
    var lines = block.split('\n');
    var event = 'message';
    var dataLines = [];
    for (var index = 0; index < lines.length; index += 1) {
      var line = lines[index].replace(/\r$/, '');
      if (line === '' || line.charAt(0) === ':') {
        continue;
      }
      var colon = line.indexOf(':');
      var field = colon === -1 ? line : line.slice(0, colon);
      var value = colon === -1 ? '' : line.slice(colon + 1).replace(/^ /, '');
      if (field === 'event') {
        event = value;
      } else if (field === 'data') {
        dataLines.push(value);
      } else if (field === 'retry') {
        var wait = parseInt(value, 10);
        if (wait > 0) {
          retryWait = wait;
        }
      }
    }
    if (dataLines.length === 0) {
      return;
    }
    var data;
    try {
      data = JSON.parse(dataLines.join('\n'));
    } catch (error) {
      return;
    }
    deliver({ event: event, data: data });
  }

  /**
   * Reads the stream until it ends.
   * @param {ReadableStreamDefaultReader} reader - the stream's reader.
   * @returns {Promise} done when the stream ended.
   */
  function readEvents(reader) {
    var decoder = new TextDecoder();
    var buffer = '';
    function readMore() {
      return reader.read().then(function (part) {
        if (part.done) {
          return undefined;
        }
        buffer += decoder.decode(part.value, { stream: true });
        var end = buffer.indexOf('\n\n');
        while (end !== -1) {
          takeBlock(buffer.slice(0, end));
          buffer = buffer.slice(end + 2);
          end = buffer.indexOf('\n\n');
        }
        if (stopped) {
          reader.cancel();
          return undefined;
        }
        return readMore();
      });
    }
    return readMore();
  }

  /**
   * Asks again after a wait, unless the page stopped listening or already waits.
   * @param {number} wait - the wait in milliseconds.
   */
  function retryLater(wait) {
    if (stopped || retryTimer) {
      return;
    }
    retryTimer = setTimeout(connect, wait);
  }

  /** Opens the stream. When it ends the page asks again after `retry:` (2 s); after a 404 or
   *  503 (live reload off, too many streams) after 30 s. */
  function connect() {
    retryTimer = 0;
    if (stopped) {
      return;
    }
    var request;
    try {
      request = fetch(STREAM_PATH, {
        cache: 'no-store',
        credentials: 'same-origin',
        headers: { Accept: 'text/event-stream' }
      });
    } catch (error) {
      retryLater(retryWait);
      return;
    }
    request.then(function (response) {
      if (response.status === 404 || response.status === 503) {
        retryLater(LONG_WAIT);
        return undefined;
      }
      if (!response.ok || !response.body) {
        retryLater(retryWait);
        return undefined;
      }
      return readEvents(response.body.getReader()).then(function () {
        retryLater(retryWait);
      });
    }).catch(function () {
      retryLater(retryWait);
    });
  }

  /**
   * Handles a message from another tab of the origin: a stream message, or a new tab asking
   * the tab that holds the stream for the last hello.
   * @param {MessageEvent} incoming - the message.
   */
  function onChannelMessage(incoming) {
    var message = incoming.data;
    if (!message) {
      return;
    }
    if (message.ask === 'hello') {
      if (state.leading && lastHello && channel) {
        channel.postMessage(lastHello);
      }
      return;
    }
    handle(message);
  }

  /** Starts listening: through the shared stream when the browser has Web Locks, else with a
   *  stream of its own. */
  function start() {
    var canShare = navigator.locks && typeof navigator.locks.request === 'function' &&
      typeof BroadcastChannel === 'function';
    if (!canShare) {
      connect();
      return;
    }
    channel = new BroadcastChannel(SHARED_NAME);
    channel.onmessage = onChannelMessage;
    channel.postMessage({ ask: 'hello' });
    navigator.locks.request(SHARED_NAME, function () {
      if (stopped) {
        return undefined;
      }
      state.leading = true;
      connect();
      // Held until the tab closes; then another tab takes the stream over.
      return new Promise(function () {});
    }).catch(function () {
      if (!state.leading) {
        connect();
      }
    });
  }

  start();
}());
