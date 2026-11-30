// Written by PenDevo. Loaded with --require in NODE_OPTIONS for every Node process of a
// project, so server-side code resolves *.localhost to 127.0.0.1 without the hosts file
// (spec: "Server-side calls to *.localhost"). Every other name goes to Node's own lookup.
'use strict';

const dns = require('dns');

function isLocalName(hostname) {
  if (typeof hostname !== 'string') {
    return false;
  }
  let name = hostname.toLowerCase();
  if (name.endsWith('.')) {
    name = name.slice(0, -1);
  }
  return name === 'localhost' || name.endsWith('.localhost');
}

function wantsAll(options) {
  return options !== null && typeof options === 'object' && options.all === true;
}

const originalLookup = dns.lookup;

function lookup(hostname, options, callback) {
  if (!isLocalName(hostname)) {
    return originalLookup.apply(dns, arguments);
  }
  if (typeof options === 'function') {
    callback = options;
    options = {};
  }
  if (wantsAll(options)) {
    process.nextTick(callback, null, [{ address: '127.0.0.1', family: 4 }]);
  } else {
    process.nextTick(callback, null, '127.0.0.1', 4);
  }
  return {};
}

dns.lookup = lookup;

if (dns.promises && typeof dns.promises.lookup === 'function') {
  const originalPromiseLookup = dns.promises.lookup;
  dns.promises.lookup = function promiseLookup(hostname, options) {
    if (!isLocalName(hostname)) {
      return originalPromiseLookup.apply(dns.promises, arguments);
    }
    if (wantsAll(options)) {
      return Promise.resolve([{ address: '127.0.0.1', family: 4 }]);
    }
    return Promise.resolve({ address: '127.0.0.1', family: 4 });
  };
}
