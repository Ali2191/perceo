// The engine's prelude: runs in every page before the page's own scripts.
//
// It writes, over a few native primitives (`__perceo`, see
// src/bindings/host.rs), the web APIs that are simpler in JavaScript than as
// generated bindings. The primitives are taken into this closure and removed
// from the global object before any page script can see them.
//
// What is partial is said where it is defined; nothing here pretends to do
// more than it does. Network access goes through the host, which applies
// the engine's resource policy.
(function (global) {
  "use strict";
  const host = global.__perceo;
  delete global.__perceo;

  const define = (target, name, value) =>
    Object.defineProperty(target, name, { value, writable: true, configurable: true, enumerable: false });
  const getter = (target, name, get) => Object.defineProperty(target, name, { get, configurable: true, enumerable: true });

  // ---- Lists: the iteration the WebIDL `iterable` declarations stand for.
  const array = Array.prototype;
  for (const list of [NodeList, HTMLCollection, DOMTokenList]) {
    define(list.prototype, Symbol.iterator, array[Symbol.iterator]);
  }
  for (const list of [NodeList, DOMTokenList]) {
    for (const name of ["forEach", "entries", "keys", "values"]) define(list.prototype, name, array[name]);
  }

  // ---- DOMException.
  class DOMException extends Error {
    constructor(message = "", name = "Error") {
      super(message);
      define(this, "name", String(name));
    }
  }
  define(global, "DOMException", DOMException);

  // ---- Events with their own constructors: fields from the init dictionary.
  const eventClass = (name, fields, base = Event) => {
    const cls = class extends base {
      constructor(type, init = {}) {
        super(type, init);
        for (const [field, fallback] of Object.entries(fields)) {
          define(this, field, init[field] === undefined ? fallback : init[field]);
        }
      }
    };
    Object.defineProperty(cls, "name", { value: name });
    define(global, name, cls);
    return cls;
  };
  const UIEvent = eventClass("UIEvent", { view: null, detail: 0 });
  const mouse = { screenX: 0, screenY: 0, clientX: 0, clientY: 0, button: 0, buttons: 0, ctrlKey: false, shiftKey: false, altKey: false, metaKey: false, relatedTarget: null };
  const MouseEvent = eventClass("MouseEvent", mouse, UIEvent);
  eventClass("PointerEvent", { pointerId: 0, pointerType: "mouse", isPrimary: true }, MouseEvent);
  eventClass("FocusEvent", { relatedTarget: null }, UIEvent);
  eventClass("KeyboardEvent", { key: "", code: "", repeat: false, ctrlKey: false, shiftKey: false, altKey: false, metaKey: false }, UIEvent);
  eventClass("InputEvent", { data: null, inputType: "", isComposing: false }, UIEvent);
  eventClass("ErrorEvent", { message: "", filename: "", lineno: 0, colno: 0, error: null });
  eventClass("PopStateEvent", { state: null });
  eventClass("HashChangeEvent", { oldURL: "", newURL: "" });
  eventClass("ProgressEvent", { lengthComputable: false, loaded: 0, total: 0 });
  eventClass("StorageEvent", { key: null, oldValue: null, newValue: null, url: "", storageArea: null });
  eventClass("MessageEvent", { data: null, origin: "", lastEventId: "", source: null, ports: [] });

  // ---- navigator.
  const userAgent = host.userAgent();
  const navigator = {
    userAgent,
    appName: "Netscape",
    appVersion: userAgent.replace(/^Mozilla\//, ""),
    product: "Gecko",
    vendor: "",
    platform: "",
    language: "en-US",
    languages: Object.freeze(["en-US", "en"]),
    onLine: true,
    cookieEnabled: false,
    hardwareConcurrency: 4,
    maxTouchPoints: 0,
    doNotTrack: null,
    javaEnabled: () => false,
    sendBeacon: () => true, // beacons are analytics: accepted and dropped
  };
  define(global, "navigator", navigator);

  // ---- The screen: a fixed desktop viewport (no layout engine behind it).
  const viewport = { width: 1280, height: 800 };
  for (const [name, value] of Object.entries({
    innerWidth: viewport.width, innerHeight: viewport.height, outerWidth: viewport.width, outerHeight: viewport.height,
    devicePixelRatio: 1, scrollX: 0, scrollY: 0, pageXOffset: 0, pageYOffset: 0, screenX: 0, screenY: 0,
  })) define(global, name, value);
  define(global, "screen", { width: viewport.width, height: viewport.height, availWidth: viewport.width, availHeight: viewport.height, colorDepth: 24, pixelDepth: 24, orientation: { type: "landscape-primary", angle: 0 } });
  for (const name of ["scrollTo", "scroll", "scrollBy", "focus", "blur", "print", "stop", "moveTo", "resizeTo"]) define(global, name, () => {});
  define(global, "alert", () => {});
  define(global, "confirm", () => false);
  define(global, "prompt", () => null);
  for (const name of ["top", "parent", "frames"]) getter(global, name, () => global);
  define(global, "opener", null);
  define(global, "frameElement", null);
  define(global, "name", "");

  // matchMedia: width, height and orientation queries are answered for the
  // fixed viewport; everything else (colour scheme, hover, motion) is false.
  const mediaMatches = (query) => {
    const conditions = String(query).toLowerCase().split(/\band\b/);
    return conditions.every((condition) => {
      const match = /\(\s*(min|max)-(width|height)\s*:\s*([\d.]+)(px|em|rem)?\s*\)/.exec(condition);
      if (match) {
        const size = parseFloat(match[3]) * (match[4] === "em" || match[4] === "rem" ? 16 : 1);
        const actual = viewport[match[2]];
        return match[1] === "min" ? actual >= size : actual <= size;
      }
      if (/orientation\s*:\s*landscape/.test(condition)) return true;
      if (/\b(screen|all)\b/.test(condition) && !/[(:]/.test(condition)) return true;
      return false;
    });
  };
  define(global, "matchMedia", (query) => {
    const list = new EventTarget();
    define(list, "media", String(query));
    define(list, "matches", mediaMatches(query));
    define(list, "onchange", null);
    define(list, "addListener", () => {});
    define(list, "removeListener", () => {});
    return list;
  });

  // ---- base64.
  const alphabet = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
  define(global, "btoa", (input) => {
    const text = String(input);
    let out = "";
    for (let i = 0; i < text.length; i += 3) {
      const codes = [text.charCodeAt(i), text.charCodeAt(i + 1), text.charCodeAt(i + 2)];
      if (codes.some((code) => code > 255)) throw new DOMException("The string contains characters outside of Latin-1.", "InvalidCharacterError");
      const [a, b, c] = codes;
      const n = (a << 16) | ((b || 0) << 8) | (c || 0);
      out += alphabet[n >> 18] + alphabet[(n >> 12) & 63] + (i + 1 < text.length ? alphabet[(n >> 6) & 63] : "=") + (i + 2 < text.length ? alphabet[n & 63] : "=");
    }
    return out;
  });
  define(global, "atob", (input) => {
    let text = String(input).replace(/[\t\n\f\r ]/g, "");
    if (text.length % 4 === 0) text = text.replace(/==?$/, "");
    if (text.length % 4 === 1 || /[^A-Za-z0-9+/]/.test(text)) throw new DOMException("The string to be decoded is not correctly encoded.", "InvalidCharacterError");
    let out = "";
    let bits = 0;
    let value = 0;
    for (const char of text) {
      value = (value << 6) | alphabet.indexOf(char);
      bits += 6;
      if (bits >= 8) {
        bits -= 8;
        out += String.fromCharCode((value >> bits) & 255);
      }
    }
    return out;
  });

  // ---- TextEncoder / TextDecoder (UTF-8 only, as the Encoding Standard's encoder is).
  class TextEncoder {
    get encoding() { return "utf-8"; }
    encode(input = "") { return host.utf8Encode(String(input)); }
    encodeInto(input, destination) {
      const bytes = host.utf8Encode(String(input));
      const written = Math.min(bytes.length, destination.length);
      destination.set(bytes.subarray(0, written));
      return { read: String(input).length, written };
    }
  }
  class TextDecoder {
    constructor(label = "utf-8", options = {}) {
      const name = String(label).trim().toLowerCase();
      if (name !== "utf-8" && name !== "utf8" && name !== "unicode-1-1-utf-8") {
        throw new RangeError(`The encoding '${label}' is not supported`);
      }
      this.fatal = Boolean(options.fatal);
      this.ignoreBOM = Boolean(options.ignoreBOM);
    }
    get encoding() { return "utf-8"; }
    decode(input = new Uint8Array(0)) {
      const text = host.utf8Decode(input, this.fatal);
      return !this.ignoreBOM && text.charCodeAt(0) === 0xfeff ? text.slice(1) : text;
    }
  }
  define(global, "TextEncoder", TextEncoder);
  define(global, "TextDecoder", TextDecoder);

  // ---- URLSearchParams and URL.
  const formEncode = (text) =>
    encodeURIComponent(text).replace(/%20/g, "+").replace(/[!'()~]/g, (c) => "%" + c.charCodeAt(0).toString(16).toUpperCase());
  const formDecode = (text) => {
    try { return decodeURIComponent(text.replace(/\+/g, " ")); } catch { return text; }
  };
  const ownerUrl = Symbol("url");
  class URLSearchParams {
    constructor(init = "") {
      this._list = [];
      if (init instanceof URLSearchParams) this._list = init._list.map((pair) => pair.slice());
      else if (typeof init === "object" && init !== null) {
        const pairs = typeof init[Symbol.iterator] === "function" ? Array.from(init) : Object.entries(init);
        for (const pair of pairs) this._list.push([String(pair[0]), String(pair[1])]);
      } else this._parse(String(init));
    }
    _parse(text) {
      this._list = [];
      for (const part of text.replace(/^\?/, "").split("&")) {
        if (!part) continue;
        const at = part.indexOf("=");
        this._list.push(at < 0 ? [formDecode(part), ""] : [formDecode(part.slice(0, at)), formDecode(part.slice(at + 1))]);
      }
    }
    _update() { if (this[ownerUrl]) this[ownerUrl]._setSearch(this.toString()); }
    get size() { return this._list.length; }
    append(name, value) { this._list.push([String(name), String(value)]); this._update(); }
    delete(name, value) {
      this._list = this._list.filter(([n, v]) => n !== String(name) || (value !== undefined && v !== String(value)));
      this._update();
    }
    get(name) { const found = this._list.find(([n]) => n === String(name)); return found ? found[1] : null; }
    getAll(name) { return this._list.filter(([n]) => n === String(name)).map(([, v]) => v); }
    has(name, value) { return this._list.some(([n, v]) => n === String(name) && (value === undefined || v === String(value))); }
    set(name, value) {
      const at = this._list.findIndex(([n]) => n === String(name));
      if (at < 0) this._list.push([String(name), String(value)]);
      else {
        this._list[at][1] = String(value);
        this._list = this._list.filter(([n], index) => index <= at || n !== String(name));
      }
      this._update();
    }
    sort() { this._list.sort((a, b) => (a[0] < b[0] ? -1 : a[0] > b[0] ? 1 : 0)); this._update(); }
    forEach(callback, thisArg) { for (const [n, v] of this._list) callback.call(thisArg, v, n, this); }
    *entries() { yield* this._list.map((pair) => pair.slice()); }
    *keys() { for (const [n] of this._list) yield n; }
    *values() { for (const [, v] of this._list) yield v; }
    [Symbol.iterator]() { return this.entries(); }
    toString() { return this._list.map(([n, v]) => formEncode(n) + "=" + formEncode(v)).join("&"); }
  }
  define(global, "URLSearchParams", URLSearchParams);

  const urlParts = ["href", "origin", "protocol", "username", "password", "host", "hostname", "port", "pathname", "search", "hash"];
  class URL {
    constructor(input, base) {
      const parts = host.urlParse(String(input), base === undefined ? null : String(base));
      if (parts === null) throw new TypeError(`Failed to construct 'URL': Invalid URL '${input}'`);
      this._parts = parts;
      this._params = new URLSearchParams(parts[9]);
      this._params[ownerUrl] = this;
    }
    static canParse(input, base) { return host.urlParse(String(input), base === undefined ? null : String(base)) !== null; }
    static parse(input, base) { try { return new URL(input, base); } catch { return null; } }
    _set(component, value) {
      this._parts = host.urlSet(this._parts[0], component, String(value));
      if (component !== "search") this._params._parse(this._parts[9]);
    }
    _setSearch(search) { this._parts = host.urlSet(this._parts[0], "search", search); }
    get searchParams() { return this._params; }
    toString() { return this._parts[0]; }
    toJSON() { return this._parts[0]; }
  }
  urlParts.forEach((name, index) => {
    Object.defineProperty(URL.prototype, name, {
      get() { return this._parts[index]; },
      set: name === "origin" ? undefined : function (value) {
        this._set(name, value);
        if (name === "href" || name === "search") this._params._parse(this._parts[9]);
      },
      configurable: true,
      enumerable: true,
    });
  });
  define(URL, "createObjectURL", () => "blob:" + location.origin + "/" + Math.random().toString(36).slice(2));
  define(URL, "revokeObjectURL", () => {});
  define(global, "URL", URL);

  // ---- AbortController / AbortSignal.
  class AbortSignal extends EventTarget {
    constructor() {
      super();
      define(this, "aborted", false);
      define(this, "reason", undefined);
      define(this, "onabort", null);
    }
    throwIfAborted() { if (this.aborted) throw this.reason; }
    _abort(reason) {
      if (this.aborted) return;
      define(this, "aborted", true);
      define(this, "reason", reason === undefined ? new DOMException("signal is aborted without reason", "AbortError") : reason);
      this.dispatchEvent(new Event("abort"));
    }
    static abort(reason) { const signal = new AbortSignal(); signal._abort(reason); return signal; }
    static timeout(ms) {
      const signal = new AbortSignal();
      setTimeout(() => signal._abort(new DOMException("signal timed out", "TimeoutError")), ms);
      return signal;
    }
    static any(signals) {
      const signal = new AbortSignal();
      for (const each of signals) {
        if (each.aborted) { signal._abort(each.reason); break; }
        each.addEventListener("abort", () => signal._abort(each.reason));
      }
      return signal;
    }
  }
  class AbortController {
    constructor() { define(this, "signal", new AbortSignal()); }
    abort(reason) { this.signal._abort(reason); }
  }
  define(global, "AbortSignal", AbortSignal);
  define(global, "AbortController", AbortController);

  // ---- Headers, Request, Response, fetch.
  class Headers {
    constructor(init) {
      this._list = [];
      if (init instanceof Headers) this._list = init._list.map((pair) => pair.slice());
      else if (init && typeof init[Symbol.iterator] === "function") for (const [n, v] of init) this.append(n, v);
      else if (init && typeof init === "object") for (const [n, v] of Object.entries(init)) this.append(n, v);
    }
    append(name, value) { this._list.push([String(name).toLowerCase(), String(value).trim()]); }
    delete(name) { this._list = this._list.filter(([n]) => n !== String(name).toLowerCase()); }
    get(name) {
      const values = this._list.filter(([n]) => n === String(name).toLowerCase()).map(([, v]) => v);
      return values.length ? values.join(", ") : null;
    }
    getSetCookie() { return this._list.filter(([n]) => n === "set-cookie").map(([, v]) => v); }
    has(name) { return this._list.some(([n]) => n === String(name).toLowerCase()); }
    set(name, value) { this.delete(name); this.append(name, value); }
    forEach(callback, thisArg) { for (const [n, v] of this.entries()) callback.call(thisArg, v, n, this); }
    *entries() {
      const names = [...new Set(this._list.map(([n]) => n))].sort();
      for (const name of names) yield [name, this.get(name)];
    }
    *keys() { for (const [n] of this.entries()) yield n; }
    *values() { for (const [, v] of this.entries()) yield v; }
    [Symbol.iterator]() { return this.entries(); }
  }
  define(global, "Headers", Headers);

  const bodyText = (body) => {
    if (body === undefined || body === null) return null;
    if (typeof body === "string") return body;
    if (body instanceof URLSearchParams) return body.toString();
    if (body instanceof ArrayBuffer || ArrayBuffer.isView(body)) return host.utf8Decode(body, false);
    return String(body);
  };

  // Body reading shared by Request and Response; the body is kept as bytes.
  const bodyMixin = (cls) => {
    Object.assign(cls.prototype, {
      _take() {
        if (this.bodyUsed) return Promise.reject(new TypeError("Body has already been consumed."));
        define(this, "bodyUsed", true);
        return Promise.resolve(this._bytes || new Uint8Array(0));
      },
      text() { return this._take().then((bytes) => host.utf8Decode(bytes, false)); },
      json() { return this.text().then((text) => JSON.parse(text)); },
      arrayBuffer() { return this._take().then((bytes) => bytes.buffer.slice(bytes.byteOffset, bytes.byteOffset + bytes.byteLength)); },
      bytes() { return this._take().then((bytes) => new Uint8Array(bytes)); },
      blob() { return this._take().then((bytes) => new Blob([bytes], { type: this.headers.get("content-type") || "" })); },
      formData() { return Promise.reject(new TypeError("formData() is not supported by this engine")); },
    });
    getter(cls.prototype, "body", function () {
      const bytes = this._bytes;
      if (!bytes) return null;
      const owner = this;
      return new ReadableStream({
        start(controller) {
          define(owner, "bodyUsed", true);
          controller.enqueue(bytes);
          controller.close();
        },
      });
    });
  };

  class Request {
    constructor(input, init = {}) {
      const source = input instanceof Request ? input : null;
      define(this, "url", new URL(source ? source.url : String(input), location.href).href);
      define(this, "method", String(init.method || (source && source.method) || "GET").toUpperCase());
      define(this, "headers", new Headers(init.headers || (source && source.headers) || undefined));
      define(this, "signal", init.signal || (source && source.signal) || new AbortSignal());
      define(this, "credentials", init.credentials || "same-origin");
      define(this, "mode", init.mode || "cors");
      define(this, "cache", init.cache || "default");
      define(this, "redirect", init.redirect || "follow");
      define(this, "referrer", "about:client");
      define(this, "bodyUsed", false);
      const text = bodyText(init.body !== undefined ? init.body : null);
      this._bytes = text === null ? (source ? source._bytes : null) : host.utf8Encode(text);
    }
    clone() { return new Request(this); }
  }
  bodyMixin(Request);
  define(global, "Request", Request);

  const statusTexts = { 200: "OK", 201: "Created", 204: "No Content", 301: "Moved Permanently", 302: "Found", 304: "Not Modified", 400: "Bad Request", 401: "Unauthorized", 403: "Forbidden", 404: "Not Found", 500: "Internal Server Error" };
  class Response {
    constructor(body = null, init = {}) {
      const status = init.status === undefined ? 200 : Number(init.status);
      define(this, "status", status);
      define(this, "ok", status >= 200 && status < 300);
      define(this, "statusText", init.statusText === undefined ? statusTexts[status] || "" : String(init.statusText));
      define(this, "headers", new Headers(init.headers));
      define(this, "url", init._url || "");
      define(this, "redirected", Boolean(init._redirected));
      define(this, "type", init._url ? "basic" : "default");
      define(this, "bodyUsed", false);
      if (body instanceof Uint8Array && init._raw) this._bytes = body;
      else {
        const text = bodyText(body);
        this._bytes = text === null ? null : host.utf8Encode(text);
      }
    }
    clone() {
      const copy = new Response(null, { status: this.status, statusText: this.statusText, headers: this.headers, _url: this.url });
      copy._bytes = this._bytes;
      return copy;
    }
    static json(data, init = {}) {
      const headers = new Headers(init.headers);
      if (!headers.has("content-type")) headers.set("content-type", "application/json");
      return new Response(JSON.stringify(data), { ...init, headers });
    }
    static error() { return new Response(null, { status: 0 }); }
    static redirect(url, status = 302) { return new Response(null, { status, headers: { location: String(url) } }); }
  }
  bodyMixin(Response);
  define(global, "Response", Response);

  // A request through the host: resolves with (status, url, headers, bytes).
  const send = (method, url, headers, body) =>
    new Promise((resolve, reject) => {
      host.request(method, url, headers, body, (status, finalUrl, responseHeaders, bytes) => {
        if (status === 0) reject(new TypeError("Failed to fetch: " + finalUrl));
        else resolve({ status, url: finalUrl, headers: responseHeaders, bytes });
      });
    });

  define(global, "fetch", function fetch(input, init = {}) {
    let request;
    try { request = new Request(input, init); } catch (error) { return Promise.reject(error); }
    if (request.signal.aborted) return Promise.reject(request.signal.reason);
    const body = request._bytes ? host.utf8Decode(request._bytes, false) : null;
    const sent = send(request.method, request.url, [...request.headers], body).then(
      (answer) =>
        new Response(answer.bytes, {
          status: answer.status,
          headers: answer.headers,
          _url: answer.url,
          _redirected: answer.url !== request.url,
          _raw: true,
        }),
    );
    return new Promise((resolve, reject) => {
      request.signal.addEventListener("abort", () => reject(request.signal.reason));
      sent.then(resolve, reject);
    });
  });

  // ---- XMLHttpRequest over the same host request.
  class XMLHttpRequest extends EventTarget {
    constructor() {
      super();
      Object.assign(this, { readyState: 0, status: 0, statusText: "", responseText: "", response: "", responseURL: "", responseType: "", timeout: 0, withCredentials: false, upload: new EventTarget() });
      this._headers = [];
      this._responseHeaders = [];
    }
    // dispatchEvent also runs the `on<type>` property handler.
    _fire(type) { this.dispatchEvent(new ProgressEvent(type)); }
    _state(state) { this.readyState = state; this._fire("readystatechange"); }
    open(method, url, async = true) {
      this._method = String(method).toUpperCase();
      this._url = new URL(String(url), location.href).href;
      if (async === false) throw new DOMException("Synchronous XMLHttpRequest is not supported by this engine", "InvalidAccessError");
      this._aborted = false;
      this._state(1);
    }
    setRequestHeader(name, value) { this._headers.push([String(name), String(value)]); }
    overrideMimeType() {}
    getResponseHeader(name) {
      const values = this._responseHeaders.filter(([n]) => n === String(name).toLowerCase()).map(([, v]) => v);
      return values.length ? values.join(", ") : null;
    }
    getAllResponseHeaders() { return this._responseHeaders.map(([n, v]) => `${n}: ${v}\r\n`).join(""); }
    abort() {
      this._aborted = true;
      if (this.readyState !== 0 && this.readyState !== 4) {
        this.readyState = 4;
        this._fire("abort");
        this._fire("loadend");
      }
      this.readyState = 0;
    }
    send(body = null) {
      this._fire("loadstart");
      send(this._method, this._url, this._headers, bodyText(body)).then(
        (answer) => {
          if (this._aborted) return;
          this.status = answer.status;
          this.statusText = statusTexts[answer.status] || "";
          this.responseURL = answer.url;
          this._responseHeaders = answer.headers;
          this._state(2);
          const text = host.utf8Decode(answer.bytes, false);
          this.responseText = text;
          if (this.responseType === "json") { try { this.response = JSON.parse(text); } catch { this.response = null; } }
          else if (this.responseType === "arraybuffer") this.response = answer.bytes.buffer;
          else this.response = text;
          this._state(3);
          this._state(4);
          this._fire("load");
          this._fire("loadend");
        },
        () => {
          if (this._aborted) return;
          this._state(4);
          this._fire("error");
          this._fire("loadend");
        },
      );
    }
  }
  for (const [name, value] of Object.entries({ UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 })) {
    define(XMLHttpRequest, name, value);
    define(XMLHttpRequest.prototype, name, value);
  }
  define(global, "XMLHttpRequest", XMLHttpRequest);

  // ---- Blob and File: in memory, bytes kept as UTF-8 of their text parts.
  class Blob {
    constructor(parts = [], options = {}) {
      const chunks = parts.map((part) =>
        part instanceof Blob ? part._bytes : part instanceof ArrayBuffer || ArrayBuffer.isView(part) ? new Uint8Array(part.buffer || part, part.byteOffset || 0, part.byteLength) : host.utf8Encode(String(part)),
      );
      const size = chunks.reduce((total, chunk) => total + chunk.length, 0);
      this._bytes = new Uint8Array(size);
      let at = 0;
      for (const chunk of chunks) { this._bytes.set(chunk, at); at += chunk.length; }
      define(this, "type", String(options.type || "").toLowerCase());
    }
    get size() { return this._bytes.length; }
    text() { return Promise.resolve(host.utf8Decode(this._bytes, false)); }
    arrayBuffer() { return Promise.resolve(this._bytes.slice().buffer); }
    slice(start = 0, end = this.size, type = "") { return new Blob([this._bytes.slice(start, end)], { type }); }
  }
  class File extends Blob {
    constructor(parts, name, options = {}) {
      super(parts, options);
      define(this, "name", String(name));
      define(this, "lastModified", options.lastModified || 0);
    }
  }
  define(global, "Blob", Blob);
  define(global, "File", File);

  // ---- ReadableStream: the small part response bodies need.
  class ReadableStream {
    constructor(source = {}) {
      this._chunks = [];
      this._closed = false;
      this._waiting = [];
      const controller = {
        enqueue: (chunk) => { this._chunks.push(chunk); this._wake(); },
        close: () => { this._closed = true; this._wake(); },
        error: (error) => { this._error = error; this._wake(); },
      };
      if (source.start) source.start(controller);
    }
    _wake() { for (const wake of this._waiting.splice(0)) wake(); }
    getReader() {
      const stream = this;
      return {
        read() {
          return new Promise(function attempt(resolve, reject) {
            if (stream._error) reject(stream._error);
            else if (stream._chunks.length) resolve({ value: stream._chunks.shift(), done: false });
            else if (stream._closed) resolve({ value: undefined, done: true });
            else stream._waiting.push(() => attempt(resolve, reject));
          });
        },
        releaseLock() {},
        cancel() { stream._closed = true; return Promise.resolve(); },
        get closed() { return Promise.resolve(); },
      };
    }
    get locked() { return false; }
    cancel() { this._closed = true; return Promise.resolve(); }
    async *[Symbol.asyncIterator]() {
      const reader = this.getReader();
      for (;;) {
        const { value, done } = await reader.read();
        if (done) return;
        yield value;
      }
    }
  }
  define(global, "ReadableStream", ReadableStream);

  // ---- Storage: in memory, gone with the page.
  class Storage {
    constructor() { Object.defineProperty(this, "_map", { value: new Map() }); }
    get length() { return this._map.size; }
    key(index) { return Array.from(this._map.keys())[index] ?? null; }
    getItem(key) { return this._map.has(String(key)) ? this._map.get(String(key)) : null; }
    setItem(key, value) { this._map.set(String(key), String(value)); }
    removeItem(key) { this._map.delete(String(key)); }
    clear() { this._map.clear(); }
  }
  define(global, "Storage", Storage);
  define(global, "localStorage", new Storage());
  define(global, "sessionStorage", new Storage());

  // ---- History: pushState/replaceState change the address without loading.
  const entries = [{ state: null }];
  let current = 0;
  const changeUrl = (url) => {
    if (url === undefined || url === null) return;
    if (!host.replaceUrl(String(url))) {
      throw new DOMException(`A history state with URL '${url}' cannot be created in a document with origin '${location.origin}'.`, "SecurityError");
    }
  };
  const history = {
    get length() { return entries.length; },
    get state() { return entries[current].state; },
    scrollRestoration: "auto",
    pushState(state, _title, url) {
      changeUrl(url);
      entries.splice(current + 1);
      entries.push({ state });
      current = entries.length - 1;
    },
    replaceState(state, _title, url) {
      changeUrl(url);
      entries[current] = { state };
    },
    back() {},
    forward() {},
    go() {},
  };
  define(global, "history", history);

  // ---- Observers.
  // MutationObserver is accepted but not yet fed: no records are delivered.
  class MutationObserver {
    constructor(callback) { this._callback = callback; }
    observe() {}
    disconnect() {}
    takeRecords() { return []; }
  }
  // IntersectionObserver reports every observed element as fully visible,
  // once: without layout there is no viewport to be outside of, and content
  // that waits to be scrolled into view should load.
  class IntersectionObserver {
    constructor(callback, options = {}) {
      this._callback = callback;
      this.root = options.root || null;
      this.rootMargin = options.rootMargin || "0px";
      this.thresholds = [].concat(options.threshold || 0);
    }
    observe(target) {
      setTimeout(() => {
        const entry = { target, isIntersecting: true, intersectionRatio: 1, time: performance.now(), boundingClientRect: {}, intersectionRect: {}, rootBounds: null };
        this._callback([entry], this);
      }, 0);
    }
    unobserve() {}
    disconnect() {}
    takeRecords() { return []; }
  }
  class ResizeObserver {
    constructor(callback) { this._callback = callback; }
    observe() {}
    unobserve() {}
    disconnect() {}
  }
  class PerformanceObserver {
    constructor() {}
    observe() {}
    disconnect() {}
    takeRecords() { return []; }
  }
  define(PerformanceObserver, "supportedEntryTypes", Object.freeze([]));
  for (const cls of [MutationObserver, IntersectionObserver, ResizeObserver, PerformanceObserver]) define(global, cls.name, cls);

  // ---- Custom elements: a registry without upgrades.
  const registry = new Map();
  const waiting = new Map();
  define(global, "customElements", {
    define(name, constructor) {
      if (registry.has(name)) throw new DOMException(`'${name}' has already been defined`, "NotSupportedError");
      registry.set(name, constructor);
      (waiting.get(name) || []).forEach((resolve) => resolve(constructor));
      waiting.delete(name);
    },
    get: (name) => registry.get(name),
    getName: (constructor) => [...registry].find(([, c]) => c === constructor)?.[0] ?? null,
    whenDefined: (name) =>
      registry.has(name) ? Promise.resolve(registry.get(name)) : new Promise((resolve) => waiting.set(name, [...(waiting.get(name) || []), resolve])),
    upgrade() {},
  });

  // ---- Scheduling.
  define(global, "requestIdleCallback", (callback) => setTimeout(() => callback({ didTimeout: false, timeRemaining: () => 50 }), 1));
  define(global, "cancelIdleCallback", (id) => clearTimeout(id));
  define(global, "structuredClone", function structuredClone(value) {
    const seen = new Map();
    const clone = (input) => {
      if (input === null || typeof input !== "object") {
        if (typeof input === "function" || typeof input === "symbol") throw new DOMException("could not be cloned", "DataCloneError");
        return input;
      }
      if (seen.has(input)) return seen.get(input);
      let out;
      if (input instanceof Date) out = new Date(input.getTime());
      else if (input instanceof RegExp) out = new RegExp(input.source, input.flags);
      else if (input instanceof Map) { out = new Map(); seen.set(input, out); input.forEach((v, k) => out.set(clone(k), clone(v))); return out; }
      else if (input instanceof Set) { out = new Set(); seen.set(input, out); input.forEach((v) => out.add(clone(v))); return out; }
      else if (ArrayBuffer.isView(input)) out = input.slice();
      else if (input instanceof ArrayBuffer) out = input.slice(0);
      else if (Array.isArray(input)) { out = []; seen.set(input, out); input.forEach((v, i) => (out[i] = clone(v))); return out; }
      else { out = {}; seen.set(input, out); for (const key of Object.keys(input)) out[key] = clone(input[key]); return out; }
      seen.set(input, out);
      return out;
    };
    return clone(value);
  });
  define(global, "reportError", (error) => { console.error(String(error && error.stack || error)); });
  define(global, "isSecureContext", location.protocol === "https:");
  define(global, "origin", location.origin);
  // crypto: random values from the operating system. No SubtleCrypto.
  define(global, "crypto", {
    getRandomValues(array) {
      if (!ArrayBuffer.isView(array) || array instanceof Float32Array || array instanceof Float64Array || array instanceof DataView) {
        throw new DOMException("The provided ArrayBufferView is not an integer array", "TypeMismatchError");
      }
      new Uint8Array(array.buffer, array.byteOffset, array.byteLength).set(host.randomBytes(array.byteLength));
      return array;
    },
    randomUUID() {
      const bytes = host.randomBytes(16);
      bytes[6] = (bytes[6] & 0x0f) | 0x40;
      bytes[8] = (bytes[8] & 0x3f) | 0x80;
      const hex = Array.from(bytes, (byte) => byte.toString(16).padStart(2, "0")).join("");
      return `${hex.slice(0, 8)}-${hex.slice(8, 12)}-${hex.slice(12, 16)}-${hex.slice(16, 20)}-${hex.slice(20)}`;
    },
  });
})(globalThis);
