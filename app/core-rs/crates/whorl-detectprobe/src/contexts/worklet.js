import {localeSnapshot} from './snapshot.js';

class ContextProbe extends AudioWorkletProcessor {
  constructor(options) {
    super();
    const {token} = options.processorOptions;
    try {
      this.port.postMessage({token, values: localeSnapshot(globalThis)});
    } catch (error) {
      this.port.postMessage({token, error: String(error)});
    }
  }

  process() {
    return false;
  }
}

registerProcessor('whorl-context-probe', ContextProbe);
