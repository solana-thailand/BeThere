// Worker entry point. The build copies this file to build/worker/shim.mjs
// after wasm-bindgen runs (wrangler.toml [build]).
//
// Workers imports WASM as a WebAssembly.Module, so it is instantiated here
// before __wbg_set_wasm.
import * as imports from "./event_checkin_worker_bg.js";
import wasmModule from "./event_checkin_worker_bg.wasm";

const instance = new WebAssembly.Instance(wasmModule, {
  "./event_checkin_worker_bg.js": imports,
});
imports.__wbg_set_wasm(instance.exports);

// The frontend wasm and jsQR, served from their brotli-11 siblings here in JS
// instead of in Rust. Streaming the ~1.5 MB body through the Rust/wasm side
// cost 46-186 ms CPU per download on staging (2026-12-13), against the free
// plan's 10 ms. A burst of first loads at the Cinema Prompt door (12 Dec
// 13:13) got the isolate killed for CPU and every path then hung (1101) until
// the watchdog restarted it. Here the body is passed through untouched.
//
// Only the hot path lives here: GET/HEAD, brotli accepted, the .br sibling
// present. Everything else (no brotli, a missing .br, an ASSETS error) falls
// through to Rust's precompressed::serve, unchanged. This table mirrors
// precompressed::PRECOMPRESSED_ASSETS; tests/precompressed_asset.rs pins both.
const PRECOMPRESSED = [
  ["/event-checkin-frontend-", "_bg.wasm", "application/wasm"],
  ["/jsqr-", ".js", "text/javascript"],
];
const BROTLI_SUFFIX = ".br";
const IMMUTABLE = "public, max-age=31536000, immutable";

// Same rule as precompressed::precompressed_asset.
function precompressedType(path) {
  for (const [prefix, suffix, type] of PRECOMPRESSED) {
    if (
      path.length > prefix.length + suffix.length &&
      path.startsWith(prefix) &&
      path.endsWith(suffix) &&
      !path.slice(1).includes("/")
    ) {
      return type;
    }
  }
  return null;
}

// Same rule as precompressed::accepts_brotli: "br", unless refused by q=0.
function acceptsBrotli(value) {
  return value.split(",").some((coding) => {
    const [name, ...params] = coding.split(";");
    if (name.trim().toLowerCase() !== "br") return false;
    return !params.some((param) => {
      const eq = param.indexOf("=");
      if (eq < 0 || param.slice(0, eq).trim().toLowerCase() !== "q") return false;
      const q = param.slice(eq + 1).trim();
      return q !== "" && !Number.isNaN(Number(q)) && Number(q) <= 0;
    });
  });
}

// The .br response, or null to fall back to Rust (same checks as fetch_brotli).
async function serveBrotli(request, env, type) {
  const url = new URL(request.url);
  const init = { method: request.method };
  const etag = request.headers.get("if-none-match");
  if (etag) init.headers = { "if-none-match": etag };
  let upstream;
  try {
    upstream = await env.ASSETS.fetch(new URL(url.pathname + BROTLI_SUFFIX, url.origin), init);
  } catch (e) {
    console.warn("precompressed (js): ASSETS fetch failed, falling back", String(e));
    return null;
  }
  const isHtml = (upstream.headers.get("content-type") || "").startsWith("text/html");
  if (isHtml || !(upstream.status === 200 || upstream.status === 304)) {
    upstream.body?.cancel();
    return null;
  }
  const headers = new Headers({ "cache-control": IMMUTABLE, vary: "Accept-Encoding" });
  const tag = upstream.headers.get("etag");
  if (tag) headers.set("etag", tag);
  if (upstream.status === 304) {
    return new Response(null, { status: 304, headers });
  }
  headers.set("content-type", type);
  headers.set("x-content-type-options", "nosniff");
  headers.set("content-encoding", "br");
  return new Response(upstream.body, { status: 200, headers, encodeBody: "manual" });
}

export default {
  ...imports,
  async fetch(request, env, ctx) {
    if (request.method === "GET" || request.method === "HEAD") {
      const type = precompressedType(new URL(request.url).pathname);
      if (type && acceptsBrotli(request.headers.get("accept-encoding") || "")) {
        const resp = await serveBrotli(request, env, type);
        if (resp) return resp;
      }
    }
    return imports.fetch(request, env, ctx);
  },
};
export { EventDurableObject } from "./event_checkin_worker_bg.js";
