// jco loads this module in place of componentize-qjs (`JCO_QJS_BINDING_PATH`)
// for a QuickJS build. It passes rekindle's copy of the sync runtime, whose
// clocks and hash seed are fixed while Wizer runs the plugin's top level, so
// the same source always makes the same component. componentize-qjs refuses
// `sync` together with a runtime of its own, and this runtime is the sync one.
const qjs = require(process.env.REKINDLE_QJS_MODULE);

module.exports = {
  ...qjs,
  componentize({ sync: _sync, runtime: _runtime, ...opts }) {
    return qjs.componentize({ ...opts, runtime: process.env.REKINDLE_QJS_RUNTIME });
  },
};
