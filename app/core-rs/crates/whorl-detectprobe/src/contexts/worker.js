import {snapshot} from './snapshot.js';

function reply(event, port) {
  if (!port) return;
  try {
    port.postMessage({token: event.data, values: snapshot(self)});
  } catch (error) {
    port.postMessage({token: event.data, error: String(error)});
  }
}

if ('clients' in self) {
  self.addEventListener('install', event => event.waitUntil(self.skipWaiting()));
  self.addEventListener('message', event => reply(event, event.ports[0]));
} else if ('onconnect' in self) {
  self.addEventListener('connect', event => {
    const port = event.ports[0];
    port.onmessage = message => reply(message, port);
  });
} else {
  self.addEventListener('message', event => reply(event, self));
}
