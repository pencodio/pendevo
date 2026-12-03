// Written by PenDevo. Loaded with --require in NODE_OPTIONS for every Node process of a
// project, so server-side code resolves *.localhost (and the custom suffix from Settings >
// Web proxy, passed in PENDEVO_DNS_SUFFIXES) to 127.0.0.1 without the hosts file (spec:
// "Server-side calls to *.localhost"). Every other name goes to Node's own lookup.
'use strict';

const dns = require('dns');

function readSuffixes() {
  const list = [];
  const text = process.env.PENDEVO_DNS_SUFFIXES || 'localhost';
  for (const part of text.split(',')) {
    const suffix = part.trim().toLowerCase();
    if (suffix !== '') {
      list.push(suffix);
    }
  }
  return list;
}

const suffixes = readSuffixes();

function isLocalName(hostname) {
  if (typeof hostname !== 'string') {
    return false;
  }
  let name = hostname.toLowerCase();
  if (name.endsWith('.')) {
    name = name.slice(0, -1);
  }
  if (name === 'localhost') {
    return true;
  }
  for (const suffix of suffixes) {
    if (name.endsWith('.' + suffix)) {
      return true;
    }
  }
  return false;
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

// Reading dns.promises prints an "experimental" warning into the project's log before
// Node 11.14 (it does not exist before 10.6), so older Node keeps only dns.lookup.
function promisesWithoutWarning() {
  const parts = process.versions.node.split('.');
  const major = Number(parts[0]);
  const minor = Number(parts[1]);
  return major > 11 || (major === 11 && minor >= 14);
}

if (promisesWithoutWarning() && dns.promises && typeof dns.promises.lookup === 'function') {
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
