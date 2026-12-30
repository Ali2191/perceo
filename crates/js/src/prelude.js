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
  eventClass("KeyboardEvent", { key: "", code: "", repeat: false, ctrlKey: false, shiftKey: false, altKey: false, metaKey: false, keyCode: 0, charCode: 0, which: 0 }, UIEvent);
  eventClass("InputEvent", { data: null, inputType: "", isComposing: false }, UIEvent);
  eventClass("ErrorEvent", { message: "", filename: "", lineno: 0, colno: 0, error: null });
  eventClass("PopStateEvent", { state: null });
  eventClass("HashChangeEvent", { oldURL: "", newURL: "" });
  eventClass("ProgressEvent", { lengthComputable: false, loaded: 0, total: 0 });
  eventClass("StorageEvent", { key: null, oldValue: null, newValue: null, url: "", storageArea: null });
  eventClass("MessageEvent", { data: null, origin: "", lastEventId: "", source: null, ports: [] });

  // ---- Geometry. There is no layout engine behind scripts yet, so every
  // box is empty at the origin, as in other engines without layout.
  class DOMRectReadOnly {
    constructor(x = 0, y = 0, width = 0, height = 0) {
      Object.assign(this, { x, y, width, height, top: Math.min(y, y + height), left: Math.min(x, x + width), right: Math.max(x, x + width), bottom: Math.max(y, y + height) });
    }
    static fromRect(rect = {}) { return new this(rect.x, rect.y, rect.width, rect.height); }
    toJSON() { return { ...this }; }
  }
  class DOMRect extends DOMRectReadOnly {}
  define(global, "DOMRectReadOnly", DOMRectReadOnly);
  define(global, "DOMRect", DOMRect);
  define(Element.prototype, "getBoundingClientRect", function getBoundingClientRect() { return new DOMRect(); });
  define(Element.prototype, "getClientRects", function getClientRects() { return []; });
  define(Element.prototype, "scrollIntoView", function scrollIntoView() {});
  for (const name of ["scroll", "scrollTo", "scrollBy"]) define(Element.prototype, name, () => {});
  for (const name of ["clientWidth", "clientHeight", "clientTop", "clientLeft", "scrollWidth", "scrollHeight"]) {
    getter(Element.prototype, name, () => 0);
  }
  for (const name of ["scrollTop", "scrollLeft"]) {
    Object.defineProperty(Element.prototype, name, { get: () => 0, set: () => {}, configurable: true, enumerable: true });
  }
  for (const name of ["offsetWidth", "offsetHeight", "offsetTop", "offsetLeft"]) getter(HTMLElement.prototype, name, () => 0);
  getter(HTMLElement.prototype, "offsetParent", () => null);

  // ---- Canvas: a 2D context that accepts drawing and draws nothing (no
  // pixels are ever read by the engine; text drawn on a canvas was never
  // page text). WebGL is not offered: getContext answers null, which
  // libraries handle.
  const gradient = () => ({ addColorStop() {} });
  const context2d = (canvas) => {
    const context = {
      canvas,
      fillStyle: "#000000", strokeStyle: "#000000", lineWidth: 1, lineCap: "butt", lineJoin: "miter", miterLimit: 10,
      lineDashOffset: 0, font: "10px sans-serif", textAlign: "start", textBaseline: "alphabetic", direction: "ltr",
      globalAlpha: 1, globalCompositeOperation: "source-over", imageSmoothingEnabled: true, shadowBlur: 0,
      shadowColor: "rgba(0, 0, 0, 0)", shadowOffsetX: 0, shadowOffsetY: 0, filter: "none",
      getLineDash: () => [],
      getTransform: () => ({ a: 1, b: 0, c: 0, d: 1, e: 0, f: 0 }),
      // Without fonts, a width proportional to the text's length is the
      // least wrong answer for code that lays text out.
      measureText: (text) => ({ width: String(text).length * 6, actualBoundingBoxAscent: 8, actualBoundingBoxDescent: 2, fontBoundingBoxAscent: 8, fontBoundingBoxDescent: 2 }),
      createLinearGradient: gradient, createRadialGradient: gradient, createConicGradient: gradient, createPattern: () => null,
      getImageData: (_x, _y, width, height) => ({ width, height, data: new Uint8ClampedArray(Math.max(0, width * height * 4)) }),
      createImageData: (width, height) => ({ width, height, data: new Uint8ClampedArray(Math.max(0, width * height * 4)) }),
      isPointInPath: () => false, isPointInStroke: () => false, getContextAttributes: () => ({ alpha: true }),
    };
    for (const name of ["fillRect", "clearRect", "strokeRect", "beginPath", "closePath", "moveTo", "lineTo", "bezierCurveTo",
      "quadraticCurveTo", "arc", "arcTo", "ellipse", "rect", "roundRect", "fill", "stroke", "clip", "save", "restore",
      "translate", "rotate", "scale", "transform", "setTransform", "resetTransform", "drawImage", "fillText", "strokeText",
      "putImageData", "setLineDash", "drawFocusIfNeeded", "reset"]) context[name] = () => {};
    return context;
  };
  const contexts = new WeakMap();
  define(HTMLCanvasElement.prototype, "getContext", function getContext(kind) {
    if (kind !== "2d") return null;
    if (!contexts.has(this)) contexts.set(this, context2d(this));
    return contexts.get(this);
  });
  define(HTMLCanvasElement.prototype, "toDataURL", () => "data:,");
  define(HTMLCanvasElement.prototype, "toBlob", (callback) => setTimeout(() => callback(null), 0));

  // ---- Media: nothing plays (media is never fetched). play() resolves so
  // pages that autoplay carry on; the element stays paused at time 0.
  const media = HTMLMediaElement.prototype;
  define(media, "play", function play() { return Promise.resolve(); });
  for (const name of ["pause", "load", "fastSeek", "addTextTrack"]) define(media, name, () => {});
  define(media, "canPlayType", () => "");
  for (const [name, value] of Object.entries({ paused: true, ended: false, seeking: false, duration: NaN, readyState: 0, networkState: 0, playbackRate: 1, volume: 1, muted: false, currentTime: 0 })) {
    Object.defineProperty(media, name, { get() { return this["_" + name] ?? value; }, set(v) { this["_" + name] = v; }, configurable: true, enumerable: true });
  }
  // The text tracks of the element's <track> children, as they are now.
  getter(media, "textTracks", function () {
    const tracks = Array.from(this.children).filter((child) => child instanceof HTMLTrackElement).map((child) => child.track);
    return Object.assign(tracks, { addEventListener() {}, removeEventListener() {}, getTrackById: (id) => tracks.find((track) => track.id === id) ?? null });
  });
  getter(media, "buffered", () => ({ length: 0, start: () => 0, end: () => 0 }));
  getter(HTMLTrackElement.prototype, "track", function () {
    return this._track ??= Object.assign(new EventTarget(), { kind: this.getAttribute("kind") || "subtitles", label: this.getAttribute("label") || "", language: this.getAttribute("srclang") || "", mode: "disabled", cues: null, activeCues: null });
  });

  // ---- Messaging. Ports and window.postMessage deliver asynchronously (a
  // task), which schedulers such as React's rely on. Workers do not run:
  // a Worker can be created and posted to, and never answers.
  class MessagePort extends EventTarget {
    constructor() { super(); define(this, "onmessage", null); define(this, "_other", null); }
    postMessage(data) {
      const other = this._other;
      if (other) setTimeout(() => other.dispatchEvent(new MessageEvent("message", { data, origin: "" })), 0);
    }
    start() {}
    close() { this._other = null; }
  }
  class MessageChannel {
    constructor() {
      define(this, "port1", new MessagePort());
      define(this, "port2", new MessagePort());
      this.port1._other = this.port2;
      this.port2._other = this.port1;
    }
  }
  define(global, "MessagePort", MessagePort);
  define(global, "MessageChannel", MessageChannel);
  define(global, "postMessage", function postMessage(data) {
    setTimeout(() => global.dispatchEvent(new MessageEvent("message", { data, origin: location.origin, source: global })), 0);
  });
  class Worker extends EventTarget {
    constructor(url) { super(); define(this, "onmessage", null); define(this, "onerror", null); define(this, "_url", String(url)); }
    postMessage() {}
    terminate() {}
  }
  define(global, "Worker", Worker);
  define(global, "SharedWorker", class SharedWorker extends EventTarget { constructor() { super(); define(this, "port", new MessagePort()); } });
  define(global, "BroadcastChannel", class BroadcastChannel extends EventTarget {
    constructor(name) { super(); define(this, "name", String(name)); define(this, "onmessage", null); }
    postMessage() {}
    close() {}
  });

  // ---- Traversal: NodeFilter, TreeWalker and NodeIterator, over the tree
  // as it is when each step is taken.
  const NodeFilter = Object.freeze({
    FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3,
    SHOW_ALL: 0xffffffff, SHOW_ELEMENT: 0x1, SHOW_ATTRIBUTE: 0x2, SHOW_TEXT: 0x4, SHOW_CDATA_SECTION: 0x8,
    SHOW_PROCESSING_INSTRUCTION: 0x40, SHOW_COMMENT: 0x80, SHOW_DOCUMENT: 0x100, SHOW_DOCUMENT_TYPE: 0x200,
    SHOW_DOCUMENT_FRAGMENT: 0x400,
  });
  define(global, "NodeFilter", NodeFilter);
  const accepts = (walker, node) => {
    if (!((1 << (node.nodeType - 1)) & walker.whatToShow)) return NodeFilter.FILTER_SKIP;
    const filter = walker.filter;
    if (!filter) return NodeFilter.FILTER_ACCEPT;
    return typeof filter === "function" ? filter(node) : filter.acceptNode(node);
  };
  // The node after `node` in document order, staying inside `root`.
  const following = (node, root, skipChildren = false) => {
    if (!skipChildren && node.firstChild) return node.firstChild;
    for (let current = node; current && current !== root; current = current.parentNode) {
      if (current.nextSibling) return current.nextSibling;
    }
    return null;
  };
  const preceding = (node, root) => {
    if (node === root) return null;
    let current = node.previousSibling;
    if (!current) return node.parentNode;
    while (current.lastChild) current = current.lastChild;
    return current;
  };
  class TreeWalker {
    constructor(root, whatToShow, filter) {
      define(this, "root", root);
      define(this, "whatToShow", whatToShow >>> 0);
      define(this, "filter", filter ?? null);
      this.currentNode = root;
    }
    _walk(step, skipRejected) {
      for (let node = step(this.currentNode, false); node; ) {
        const verdict = accepts(this, node);
        if (verdict === NodeFilter.FILTER_ACCEPT) return (this.currentNode = node);
        node = step(node, skipRejected && verdict === NodeFilter.FILTER_REJECT);
      }
      return null;
    }
    nextNode() { return this._walk((node, skip) => following(node, this.root, skip), true); }
    previousNode() { return this._walk((node) => preceding(node, this.root), false); }
    parentNode() {
      for (let node = this.currentNode; node && node !== this.root; ) {
        node = node.parentNode;
        if (node && accepts(this, node) === NodeFilter.FILTER_ACCEPT) return (this.currentNode = node);
      }
      return null;
    }
    _child(first) {
      for (let node = first ? this.currentNode.firstChild : this.currentNode.lastChild; node; node = first ? node.nextSibling : node.previousSibling) {
        if (accepts(this, node) === NodeFilter.FILTER_ACCEPT) return (this.currentNode = node);
      }
      return null;
    }
    firstChild() { return this._child(true); }
    lastChild() { return this._child(false); }
    _sibling(next) {
      for (let node = next ? this.currentNode.nextSibling : this.currentNode.previousSibling; node; node = next ? node.nextSibling : node.previousSibling) {
        if (accepts(this, node) === NodeFilter.FILTER_ACCEPT) return (this.currentNode = node);
      }
      return null;
    }
    nextSibling() { return this._sibling(true); }
    previousSibling() { return this._sibling(false); }
  }
  class NodeIterator {
    constructor(root, whatToShow, filter) {
      define(this, "root", root);
      define(this, "whatToShow", whatToShow >>> 0);
      define(this, "filter", filter ?? null);
      this._reference = root;
      this._before = true;
    }
    get referenceNode() { return this._reference; }
    get pointerBeforeReferenceNode() { return this._before; }
    nextNode() {
      for (let node = this._before ? this._reference : following(this._reference, this.root); node; node = following(node, this.root)) {
        this._reference = node;
        this._before = false;
        if (accepts(this, node) === NodeFilter.FILTER_ACCEPT) return node;
      }
      return null;
    }
    previousNode() {
      for (let node = this._before ? preceding(this._reference, this.root) : this._reference; node; node = preceding(node, this.root)) {
        this._reference = node;
        this._before = true;
        if (accepts(this, node) === NodeFilter.FILTER_ACCEPT) return node;
      }
      return null;
    }
    detach() {}
  }
  define(global, "TreeWalker", TreeWalker);
  define(global, "NodeIterator", NodeIterator);
  define(Document.prototype, "createTreeWalker", function createTreeWalker(root, whatToShow = NodeFilter.SHOW_ALL, filter = null) {
    return new TreeWalker(root, whatToShow, filter);
  });
  define(Document.prototype, "createNodeIterator", function createNodeIterator(root, whatToShow = NodeFilter.SHOW_ALL, filter = null) {
    return new NodeIterator(root, whatToShow, filter);
  });

  // ---- Selection and ranges. Nothing is ever selected (no one types or
  // drags here); a range records its boundary points and can make a
  // fragment from markup.
  class Range {
    constructor() {
      Object.assign(this, { startContainer: document, startOffset: 0, endContainer: document, endOffset: 0 });
    }
    get collapsed() { return this.startContainer === this.endContainer && this.startOffset === this.endOffset; }
    get commonAncestorContainer() {
      for (let node = this.startContainer; node; node = node.parentNode) if (node.contains(this.endContainer)) return node;
      return document;
    }
    setStart(node, offset) { Object.assign(this, { startContainer: node, startOffset: offset }); }
    setEnd(node, offset) { Object.assign(this, { endContainer: node, endOffset: offset }); }
    setStartBefore(node) { this.setStart(node.parentNode, Array.prototype.indexOf.call(node.parentNode.childNodes, node)); }
    setStartAfter(node) { this.setStart(node.parentNode, Array.prototype.indexOf.call(node.parentNode.childNodes, node) + 1); }
    setEndBefore(node) { this.setEnd(node.parentNode, Array.prototype.indexOf.call(node.parentNode.childNodes, node)); }
    setEndAfter(node) { this.setEnd(node.parentNode, Array.prototype.indexOf.call(node.parentNode.childNodes, node) + 1); }
    selectNode(node) { this.setStartBefore(node); this.setEndAfter(node); }
    selectNodeContents(node) { this.setStart(node, 0); this.setEnd(node, node.childNodes.length); }
    collapse(toStart = false) { if (toStart) this.setEnd(this.startContainer, this.startOffset); else this.setStart(this.endContainer, this.endOffset); }
    cloneRange() { const range = new Range(); Object.assign(range, this); return range; }
    detach() {}
    getBoundingClientRect() { return new DOMRect(); }
    getClientRects() { return []; }
    createContextualFragment(markup) {
      const template = document.createElement("template");
      template.innerHTML = String(markup);
      const fragment = document.createDocumentFragment();
      while (template.firstChild) fragment.appendChild(template.firstChild);
      return fragment;
    }
    toString() { return ""; }
  }
  define(global, "Range", Range);
  define(Document.prototype, "createRange", function createRange() { return new Range(); });
  const selection = {
    anchorNode: null, anchorOffset: 0, focusNode: null, focusOffset: 0, isCollapsed: true, rangeCount: 0, type: "None",
    getRangeAt() { throw new DOMException("The index is not in the allowed range.", "IndexSizeError"); },
    addRange() {}, removeRange() {}, removeAllRanges() {}, empty() {}, collapse() {}, collapseToStart() {}, collapseToEnd() {},
    extend() {}, setBaseAndExtent() {}, selectAllChildren() {}, deleteFromDocument() {}, containsNode: () => false,
    modify() {}, toString: () => "",
  };
  define(global, "getSelection", () => selection);
  // Focus: the page never has it (no one is typing into it); the body is the
  // active element, as in a page nobody has interacted with.
  define(Document.prototype, "hasFocus", () => false);
  getter(Document.prototype, "activeElement", function () { return this.body || this.documentElement; });
  define(Document.prototype, "getSelection", () => selection);

  // ---- Element.attributes: a live NamedNodeMap. Live matters: React empties
  // an element with `while (map.length) element.removeAttributeNode(map[0])`,
  // which never ends on a copy.
  class Attr {
    constructor(element, name, value = "") {
      define(this, "_element", element);
      define(this, "_value", value);
      define(this, "name", name);
    }
    get localName() { return this.name; }
    get nodeName() { return this.name; }
    get nodeType() { return 2; }
    get namespaceURI() { return null; }
    get prefix() { return null; }
    get specified() { return true; }
    get ownerElement() { return this._element; }
    get value() { return this._element ? this._element.getAttribute(this.name) ?? "" : this._value; }
    set value(value) { if (this._element) this._element.setAttribute(this.name, value); else this._value = String(value); }
    get nodeValue() { return this.value; }
    set nodeValue(value) { this.value = value; }
    get textContent() { return this.value; }
    set textContent(value) { this.value = value; }
  }
  define(global, "Attr", Attr);
  // The Attr objects handed out per element: the same attribute is the same
  // object until it is removed.
  const attributeNodes = new WeakMap();
  const attributeNode = (element, name) => {
    if (name === undefined || !element.hasAttribute(name)) return null;
    if (!attributeNodes.has(element)) attributeNodes.set(element, new Map());
    const nodes = attributeNodes.get(element);
    if (!nodes.has(name)) nodes.set(name, new Attr(element, name));
    return nodes.get(name);
  };
  const detachAttribute = (element, attribute) => {
    const value = attribute.value;
    element.removeAttribute(attribute.name);
    attributeNodes.get(element)?.delete(attribute.name);
    attribute._value = value;
    attribute._element = null;
    return attribute;
  };
  // The name an attribute is stored under: HTML elements ignore its case.
  const storedName = (element, name) => element.getAttributeNames().find((own) => own === String(name) || own === String(name).toLowerCase());
  class NamedNodeMap {
    constructor(element) { define(this, "_element", element); }
    get length() { return this._element.getAttributeNames().length; }
    item(index) { return attributeNode(this._element, this._element.getAttributeNames()[index >>> 0]); }
    getNamedItem(name) { return attributeNode(this._element, storedName(this._element, name)); }
    getNamedItemNS(_namespace, name) { return this.getNamedItem(name); }
    setNamedItem(attribute) { return this._element.setAttributeNode(attribute); }
    setNamedItemNS(attribute) { return this._element.setAttributeNode(attribute); }
    removeNamedItem(name) {
      const attribute = this.getNamedItem(name);
      if (!attribute) throw new DOMException("No item with this name was found.", "NotFoundError");
      return detachAttribute(this._element, attribute);
    }
    removeNamedItemNS(_namespace, name) { return this.removeNamedItem(name); }
  }
  define(NamedNodeMap.prototype, Symbol.iterator, Array.prototype[Symbol.iterator]);
  define(global, "NamedNodeMap", NamedNodeMap);
  const isIndex = (key) => typeof key === "string" && /^(0|[1-9]\d*)$/.test(key);
  const attributeMapHandler = {
    get(map, key) {
      if (isIndex(key)) return map.item(key) ?? undefined;
      if (typeof key === "symbol" || key in map) {
        return Reflect.get(map, key, map);
      }
      return map.getNamedItem(key) ?? undefined;
    },
    has(map, key) { return isIndex(key) ? Number(key) < map.length : key in map || (typeof key === "string" && map.getNamedItem(key) !== null); },
    ownKeys(map) { return [...Reflect.ownKeys(map), ...map._element.getAttributeNames().map((_, index) => String(index))]; },
    getOwnPropertyDescriptor(map, key) {
      if (!isIndex(key)) return Reflect.getOwnPropertyDescriptor(map, key);
      const value = map.item(key);
      return value ? { value, writable: false, enumerable: true, configurable: true } : undefined;
    },
  };
  const attributeMaps = new WeakMap();
  getter(Element.prototype, "attributes", function () {
    if (!attributeMaps.has(this)) attributeMaps.set(this, new Proxy(new NamedNodeMap(this), attributeMapHandler));
    return attributeMaps.get(this);
  });

  // ---- document.implementation. A page has one document; a "new" HTML
  // document is a head and a body detached from the page's own, which is
  // what parsing HTML into it (jQuery.parseHTML and the like) needs.
  // Scripts in it never run: they are not connected.
  const implementation = {
    hasFeature: () => true,
    createHTMLDocument(title) {
      const html = document.createElement("html");
      const head = html.appendChild(document.createElement("head"));
      const body = html.appendChild(document.createElement("body"));
      if (title !== undefined) head.appendChild(document.createElement("title")).textContent = String(title);
      return {
        documentElement: html, head, body, implementation, nodeType: 9, defaultView: null,
        title: title === undefined ? "" : String(title), URL: "about:blank", location: null,
        createElement: (tag) => document.createElement(tag),
        createElementNS: (namespace, tag) => document.createElementNS(namespace, tag),
        createTextNode: (data) => document.createTextNode(data),
        createComment: (data) => document.createComment(data),
        createDocumentFragment: () => document.createDocumentFragment(),
        querySelector: (selectors) => html.querySelector(selectors),
        querySelectorAll: (selectors) => html.querySelectorAll(selectors),
        getElementById: (id) => html.querySelector("#" + CSS.escape(id)),
        getElementsByTagName: (tag) => html.getElementsByTagName(tag),
      };
    },
    createDocumentType: (name, publicId = "", systemId = "") => ({ nodeType: 10, name, publicId, systemId }),
  };
  getter(Document.prototype, "implementation", () => implementation);
  define(global, "CSS", {
    escape: (value) => String(value).replace(/[\0-\x1f\x7f]|^-?\d|^-$|[^\w-\u0080-\uffff]/g, (char) =>
      char === "\0" ? "\ufffd" : /[\0-\x1f\x7f]|\d/.test(char) ? "\\" + char.charCodeAt(0).toString(16) + " " : "\\" + char),
    supports: () => false,
  });

  // ---- document.write: during the page's scripts, the markup goes where
  // the running script is, after what that script already wrote. After
  // loading it does nothing (it would replace the whole page).
  const written = new WeakMap();
  const write = function (...parts) {
    const script = document.currentScript;
    if (!script || !script.parentNode) return;
    const html = parts.join("");
    const template = document.createElement("template");
    template.innerHTML = html;
    // Parsed markup's scripts never run; written ones do, in order, as the
    // parser's would: each becomes a fresh element.
    for (const old of Array.from(template.content.querySelectorAll("script"))) {
      const fresh = document.createElement("script");
      for (const name of old.getAttributeNames()) fresh.setAttribute(name, old.getAttribute(name));
      fresh.async = old.hasAttribute("async");
      fresh.text = old.text;
      old.replaceWith(fresh);
    }
    const after = written.get(script) || script;
    let last = after;
    for (const node of Array.from(template.content ? template.content.childNodes : template.childNodes)) {
      last.parentNode.insertBefore(node, last.nextSibling);
      last = node;
    }
    written.set(script, last);
  };
  define(Document.prototype, "write", write);
  define(Document.prototype, "writeln", function (...parts) { write.call(this, ...parts, "\n"); });
  define(Document.prototype, "open", function () { return this; });
  define(Document.prototype, "close", () => {});

  // ---- Shadow DOM: a shadow root is a fragment the host element owns. Its
  // content is not part of the document (so it is not read either).
  define(Element.prototype, "attachShadow", function attachShadow(init = {}) {
    if (this._shadowRoot) throw new DOMException("Shadow root cannot be created on a host which already hosts a shadow tree.", "NotSupportedError");
    const root = document.createDocumentFragment();
    const host = this;
    define(root, "host", host);
    define(root, "mode", init.mode === "closed" ? "closed" : "open");
    define(root, "adoptedStyleSheets", []);
    getter(root, "styleSheets", () => Array.from(root.querySelectorAll(sheetOwners), sheetFor));
    getter(root, "activeElement", () => null);
    Object.defineProperty(root, "innerHTML", {
      get() { return Array.from(root.childNodes, (node) => node.outerHTML ?? node.textContent).join(""); },
      set(markup) {
        const template = document.createElement("template");
        template.innerHTML = String(markup);
        root.replaceChildren(...Array.from((template.content || template).childNodes));
      },
      configurable: true,
    });
    define(this, "_shadowRoot", root);
    return root;
  });
  getter(Element.prototype, "shadowRoot", function () { return this._shadowRoot?.mode === "open" ? this._shadowRoot : null; });

  // CSSStyleDeclaration has an indexed getter, so WebIDL makes it iterable.
  define(CSSStyleDeclaration.prototype, Symbol.iterator, array[Symbol.iterator]);

  // ---- `getPropertyPriority`: the declared value keeps its "!important".
  define(CSSStyleDeclaration.prototype, "getPropertyPriority", function getPropertyPriority(property) {
    const wanted = String(property).trim().toLowerCase();
    for (const declaration of this.cssText.split(";")) {
      const colon = declaration.indexOf(":");
      if (colon >= 0 && declaration.slice(0, colon).trim().toLowerCase() === wanted) {
        return /!\s*important\s*$/i.test(declaration.slice(colon + 1)) ? "important" : "";
      }
    }
    return "";
  });

  // ---- Constructable stylesheets: accepted, not applied (the visibility
  // analysis reads only the document's own stylesheets).
  class CSSStyleSheet {
    constructor() { define(this, "cssRules", []); define(this, "disabled", false); }
    replaceSync(text) { this.cssRules.length = 0; this.cssRules.push({ cssText: String(text) }); }
    replace(text) { this.replaceSync(text); return Promise.resolve(this); }
    insertRule(rule, index = 0) { this.cssRules.splice(index, 0, { cssText: String(rule) }); return index; }
    deleteRule(index) { this.cssRules.splice(index, 1); }
  }
  define(global, "CSSStyleSheet", CSSStyleSheet);
  define(Document.prototype, "adoptedStyleSheets", []);

  // ---- IndexedDB is not available: opening a database fails, as it does
  // in a browser that blocks storage, and pages fall back.
  define(global, "indexedDB", {
    open(name) {
      const request = Object.assign(new EventTarget(), { result: undefined, error: null, readyState: "pending", onsuccess: null, onerror: null, onupgradeneeded: null, onblocked: null });
      setTimeout(() => {
        request.readyState = "done";
        request.error = new DOMException(`IndexedDB is not available (opening '${name}')`, "UnknownError");
        request.dispatchEvent(new Event("error"));
      }, 0);
      return request;
    },
    deleteDatabase() { return this.open(""); },
    databases: () => Promise.resolve([]),
    cmp: (a, b) => (a < b ? -1 : a > b ? 1 : 0),
  });

  // ---- console: the rest of the namespace, recorded through log.
  const log = console.log;
  for (const name of ["group", "groupCollapsed", "dir", "dirxml", "table", "timeLog", "countReset", "timeStamp", "profile", "profileEnd"]) {
    define(console, name, (...data) => (data.length ? log(...data) : undefined));
  }
  define(console, "groupEnd", () => {});
  define(console, "assert", (condition, ...data) => { if (!condition) console.error("Assertion failed:", ...data); });
  const counts = new Map();
  define(console, "count", (label = "default") => { counts.set(label, (counts.get(label) || 0) + 1); log(`${label}: ${counts.get(label)}`); });
  const timers = new Map();
  define(console, "time", (label = "default") => timers.set(label, performance.now()));
  define(console, "timeEnd", (label = "default") => { if (timers.has(label)) { log(`${label}: ${performance.now() - timers.get(label)} ms`); timers.delete(label); } });

  // ---- Document collections (a snapshot each time, not live).
  const collection = (selector) => function () { return Array.from(this.querySelectorAll(selector)); };
  getter(Document.prototype, "scripts", collection("script"));
  getter(Document.prototype, "images", collection("img"));
  getter(Document.prototype, "links", collection("a[href], area[href]"));
  getter(Document.prototype, "forms", collection("form"));
  getter(Document.prototype, "embeds", collection("embed"));
  getter(Document.prototype, "plugins", collection("embed"));
  // The document's sheets: rules a script inserts are accepted, not applied.
  const sheetOf = (owner) => ({
    ownerNode: owner, href: owner.href || null, cssRules: [], disabled: false, media: [],
    insertRule(rule, index = 0) { this.cssRules.splice(index, 0, { cssText: String(rule) }); return index; },
    deleteRule(index) { this.cssRules.splice(index, 1); },
  });
  const sheetOwners = 'style, link[rel~="stylesheet"]';
  const sheets = new WeakMap();
  const sheetFor = (owner) => {
    if (!sheets.has(owner)) sheets.set(owner, sheetOf(owner));
    return sheets.get(owner);
  };
  getter(Document.prototype, "styleSheets", function () {
    return Array.from(this.querySelectorAll(sheetOwners), sheetFor);
  });
  for (const cls of [HTMLStyleElement, HTMLLinkElement]) {
    getter(cls.prototype, "sheet", function () {
      if (!this.isConnected || (this.localName === "link" && !/(^|\s)stylesheet(\s|$)/i.test(this.rel))) return null;
      return sheetFor(this);
    });
  }
  // `relList`: a token list over the `rel` attribute (a JavaScript object,
  // not the native DOMTokenList, which serves `classList`).
  const relLists = new WeakMap();
  const tokenList = (element, attribute) => {
    const read = () => (element.getAttribute(attribute) || "").split(/[\t\n\f\r ]+/).filter(Boolean);
    const write = (tokens) => element.setAttribute(attribute, [...new Set(tokens)].join(" "));
    const list = {
      get length() { return read().length; },
      get value() { return element.getAttribute(attribute) || ""; },
      set value(text) { element.setAttribute(attribute, String(text)); },
      item: (index) => read()[index] ?? null,
      contains: (token) => read().includes(String(token)),
      add: (...tokens) => write([...read(), ...tokens.map(String)]),
      remove: (...tokens) => write(read().filter((token) => !tokens.map(String).includes(token))),
      toggle(token, force) {
        token = String(token);
        const has = read().includes(token);
        const want = force === undefined ? !has : Boolean(force);
        if (want && !has) list.add(token);
        if (!want && has) list.remove(token);
        return want;
      },
      replace(old, token) {
        const tokens = read();
        const at = tokens.indexOf(String(old));
        if (at < 0) return false;
        tokens[at] = String(token);
        write(tokens);
        return true;
      },
      supports: () => true,
      forEach: (callback, thisArg) => read().forEach((token, index) => callback.call(thisArg, token, index, list)),
      [Symbol.iterator]: () => read()[Symbol.iterator](),
      toString: () => list.value,
    };
    return list;
  };
  for (const cls of [HTMLLinkElement, HTMLAnchorElement, HTMLAreaElement]) {
    Object.defineProperty(cls.prototype, "relList", {
      get() {
        if (!relLists.has(this)) relLists.set(this, tokenList(this, "rel"));
        return relLists.get(this);
      },
      set(value) { this.setAttribute("rel", String(value)); },
      configurable: true,
      enumerable: true,
    });
  }

  // Without layout no point is inside any element.
  define(Document.prototype, "elementFromPoint", () => null);
  define(Document.prototype, "elementsFromPoint", () => []);

  // ---- Forms: `form.elements` (the listed elements the form owns, in tree
  // order: a snapshot, with `namedItem` and named properties) and FormData.
  const listed = "button, fieldset, input, object, output, select, textarea";
  const formOwner = (control) => {
    const id = control.getAttribute("form");
    if (id === null) return control.closest("form");
    const owner = control.ownerDocument.getElementById(id);
    return owner && owner.localName === "form" ? owner : null;
  };
  const controlsOf = (form) => Array.from(
    (form.id ? form.ownerDocument : form).querySelectorAll(listed),
  ).filter((control) => !(control.localName === "input" && control.getAttribute("type")?.toLowerCase() === "image") && formOwner(control) === form);
  const namedList = (items) => {
    const list = items.slice();
    define(list, "item", (index) => list[index] ?? null);
    define(list, "namedItem", (name) => list.find((item) => item.id === name || item.getAttribute("name") === name) ?? null);
    for (const item of items) {
      for (const key of [item.id, item.getAttribute("name")]) if (key && !(key in list)) define(list, key, item);
    }
    return list;
  };
  getter(HTMLFormElement.prototype, "elements", function () { return namedList(controlsOf(this)); });
  getter(HTMLFormElement.prototype, "length", function () { return controlsOf(this).length; });
  const accessor = (target, name, get, set) => Object.defineProperty(target, name, { get, set, configurable: true, enumerable: true });
  // Attributes of every element that scripts read as properties.
  const oneOf = (attribute, known, fallback = "") => [
    function () { const value = (this.getAttribute(attribute) || "").toLowerCase(); return known.includes(value) ? value : fallback; },
    function (value) { this.setAttribute(attribute, String(value)); },
  ];
  accessor(HTMLElement.prototype, "dir", ...oneOf("dir", ["ltr", "rtl", "auto"]));
  accessor(HTMLElement.prototype, "inputMode", ...oneOf("inputmode", ["none", "text", "tel", "url", "email", "numeric", "decimal", "search"]));
  accessor(HTMLElement.prototype, "enterKeyHint", ...oneOf("enterkeyhint", ["enter", "done", "go", "next", "previous", "search", "send"]));
  const [editable, setEditable] = oneOf("contenteditable", ["true", "false", "plaintext-only"], "inherit");
  // The attribute without a value means "true".
  accessor(HTMLElement.prototype, "contentEditable", function () { return this.getAttribute("contenteditable") === "" ? "true" : editable.call(this); }, setEditable);
  getter(HTMLElement.prototype, "isContentEditable", function () {
    const nearest = this.closest("[contenteditable]")?.getAttribute("contenteditable").toLowerCase();
    return nearest !== undefined && nearest !== "false";
  });
  accessor(HTMLElement.prototype, "draggable",
    function () {
      const value = this.getAttribute("draggable")?.toLowerCase();
      return value === "true" || (value !== "false" && (this.localName === "img" || (this.localName === "a" && this.hasAttribute("href"))));
    },
    function (value) { this.setAttribute("draggable", String(Boolean(value))); });
  accessor(HTMLElement.prototype, "autofocus",
    function () { return this.hasAttribute("autofocus"); },
    function (value) { this.toggleAttribute("autofocus", Boolean(value)); });
  accessor(Element.prototype, "tabIndex",
    function () {
      const given = parseInt(this.getAttribute("tabindex"), 10);
      if (!Number.isNaN(given)) return given;
      return this.matches("a[href], area[href], button, input, select, textarea, iframe, summary, [contenteditable]") ? 0 : -1;
    },
    function (value) { this.setAttribute("tabindex", String(Math.trunc(Number(value)) || 0)); });
  // ARIA: the property is the attribute, or null without one.
  for (const name of [
    "role", "ariaAtomic", "ariaAutoComplete", "ariaBusy", "ariaChecked", "ariaColCount", "ariaColIndex", "ariaColSpan", "ariaCurrent",
    "ariaDescription", "ariaDisabled", "ariaExpanded", "ariaHasPopup", "ariaHidden", "ariaInvalid", "ariaKeyShortcuts", "ariaLabel",
    "ariaLevel", "ariaLive", "ariaModal", "ariaMultiLine", "ariaMultiSelectable", "ariaOrientation", "ariaPlaceholder", "ariaPosInSet",
    "ariaPressed", "ariaReadOnly", "ariaRequired", "ariaRoleDescription", "ariaRowCount", "ariaRowIndex", "ariaRowSpan", "ariaSelected",
    "ariaSetSize", "ariaSort", "ariaValueMax", "ariaValueMin", "ariaValueNow", "ariaValueText",
  ]) {
    const attribute = name === "role" ? name : "aria-" + name.slice(4).toLowerCase();
    accessor(Element.prototype, name,
      function () { return this.getAttribute(attribute); },
      function (value) { if (value === null || value === undefined) this.removeAttribute(attribute); else this.setAttribute(attribute, String(value)); });
  }
  accessor(Document.prototype, "dir",
    function () { return this.documentElement?.dir ?? ""; },
    function (value) { if (this.documentElement) this.documentElement.dir = value; });
  accessor(Document.prototype, "domain", () => location.hostname, () => {});
  getter(Document.prototype, "scrollingElement", function () { return this.documentElement; });
  for (const cls of [HTMLButtonElement, HTMLFieldSetElement, HTMLInputElement, HTMLObjectElement, HTMLOutputElement, HTMLSelectElement, HTMLTextAreaElement]) {
    getter(cls.prototype, "form", function () { return formOwner(this); });
  }
  // `type`: the attribute if it is a value HTML knows, else the default.
  const knownType = (known, fallback) => [
    function () { const type = (this.getAttribute("type") || "").toLowerCase(); return known.includes(type) ? type : fallback; },
    function (type) { this.setAttribute("type", String(type)); },
  ];
  accessor(HTMLButtonElement.prototype, "type", ...knownType(["submit", "reset", "button"], "submit"));
  accessor(HTMLInputElement.prototype, "type", ...knownType([
    "hidden", "text", "search", "tel", "url", "email", "password", "date", "month", "week", "time", "datetime-local",
    "number", "range", "color", "checkbox", "radio", "file", "submit", "image", "reset", "button",
  ], "text"));
  getter(HTMLTextAreaElement.prototype, "type", () => "textarea");
  // A text area's text is its content, as the rest of the engine reads it.
  for (const name of ["value", "defaultValue"]) {
    accessor(HTMLTextAreaElement.prototype, name,
      function () { return this.textContent; },
      function (value) { this.textContent = value === null ? "" : String(value); });
  }

  // ---- Choice lists. Which options are chosen is kept in the `selected`
  // attribute, where the snapshot, the actions and FormData read it.
  const selectOf = (option) => {
    const parent = option.parentElement;
    const owner = parent?.localName === "optgroup" ? parent.parentElement : parent;
    return owner?.localName === "select" ? owner : null;
  };
  const optionsOf = (select) => Array.from(select.querySelectorAll("option")).filter((option) => selectOf(option) === select);
  const isDisabledOption = (option) => option.hasAttribute("disabled")
    || (option.parentElement?.localName === "optgroup" && option.parentElement.hasAttribute("disabled"));
  const chosenOptions = (select) => {
    const options = optionsOf(select);
    const marked = options.filter((option) => option.hasAttribute("selected"));
    if (select.hasAttribute("multiple")) return marked;
    if (marked.length) return marked.slice(-1);
    // A drop-down shows its first usable option; a list box shows none chosen.
    if (Number(select.getAttribute("size")) > 1) return [];
    return options.filter((option) => !isDisabledOption(option)).slice(0, 1);
  };
  const choose = (option, chosen) => {
    const select = selectOf(option);
    if (chosen && select && !select.hasAttribute("multiple")) {
      for (const other of optionsOf(select)) if (other !== option && other.hasAttribute("selected")) other.removeAttribute("selected");
    }
    if (chosen !== option.hasAttribute("selected")) option.toggleAttribute("selected", chosen);
  };
  accessor(HTMLOptionElement.prototype, "selected",
    function () { const select = selectOf(this); return select ? chosenOptions(select).includes(this) : this.hasAttribute("selected"); },
    function (chosen) { choose(this, Boolean(chosen)); });
  const optionText = (option) => option.textContent.replace(/[\t\n\f\r ]+/g, " ").trim();
  accessor(HTMLOptionElement.prototype, "text", function () { return optionText(this); }, function (text) { this.textContent = String(text); });
  accessor(HTMLOptionElement.prototype, "value",
    function () { return this.getAttribute("value") ?? optionText(this); },
    function (value) { this.setAttribute("value", String(value)); });
  accessor(HTMLOptionElement.prototype, "label",
    function () { return this.getAttribute("label") || optionText(this); },
    function (label) { this.setAttribute("label", String(label)); });
  getter(HTMLOptionElement.prototype, "index", function () { const select = selectOf(this); return select ? optionsOf(select).indexOf(this) : 0; });
  getter(HTMLOptionElement.prototype, "form", function () { const select = selectOf(this); return select && formOwner(select); });

  // `select.options` is live: scripts empty a list with
  // `while (list.options.length) list.remove(0)` or `list.options.length = 0`.
  class HTMLOptionsCollection {
    constructor(select) { define(this, "_select", select); }
    get length() { return optionsOf(this._select).length; }
    set length(length) {
      const options = optionsOf(this._select);
      for (const option of options.slice(length >>> 0)) option.remove();
      // The cap is the Standard's: a longer list is not made.
      for (let at = options.length; at < length && length <= 100000; at++) this._select.appendChild(document.createElement("option"));
    }
    item(index) { return optionsOf(this._select)[index >>> 0] ?? null; }
    namedItem(name) { return optionsOf(this._select).find((option) => name !== "" && (option.id === name || option.getAttribute("name") === name)) ?? null; }
    add(element, before = null) {
      const at = typeof before === "number" ? this.item(before) : before;
      if (at) at.parentNode.insertBefore(element, at);
      else this._select.appendChild(element);
    }
    remove(index) { optionsOf(this._select)[index]?.remove(); }
    get selectedIndex() { return optionsOf(this._select).indexOf(chosenOptions(this._select)[0]); }
    set selectedIndex(index) {
      const options = optionsOf(this._select);
      for (const option of options) if (option.hasAttribute("selected")) option.removeAttribute("selected");
      options[index]?.setAttribute("selected", "");
    }
  }
  define(HTMLOptionsCollection.prototype, Symbol.iterator, array[Symbol.iterator]);
  define(global, "HTMLOptionsCollection", HTMLOptionsCollection);
  const optionsHandler = {
    get(list, key) {
      if (isIndex(key)) return list.item(key) ?? undefined;
      if (typeof key === "symbol" || key in list) return Reflect.get(list, key, list);
      return list.namedItem(key) ?? undefined;
    },
    set(list, key, value) {
      if (!isIndex(key)) return Reflect.set(list, key, value, list);
      const old = list.item(key);
      if (value === null) old?.remove();
      else if (old) old.replaceWith(value);
      else { list.length = Number(key); list._select.appendChild(value); }
      return true;
    },
    has: (list, key) => (isIndex(key) ? Number(key) < list.length : key in list),
    ownKeys: (list) => [...Reflect.ownKeys(list), ...optionsOf(list._select).map((_, index) => String(index))],
    getOwnPropertyDescriptor(list, key) {
      if (!isIndex(key)) return Reflect.getOwnPropertyDescriptor(list, key);
      const value = list.item(key);
      return value ? { value, writable: true, enumerable: true, configurable: true } : undefined;
    },
  };
  const optionLists = new WeakMap();
  const selectPrototype = HTMLSelectElement.prototype;
  getter(selectPrototype, "options", function () {
    if (!optionLists.has(this)) optionLists.set(this, new Proxy(new HTMLOptionsCollection(this), optionsHandler));
    return optionLists.get(this);
  });
  getter(selectPrototype, "selectedOptions", function () { return chosenOptions(this); });
  getter(selectPrototype, "type", function () { return this.hasAttribute("multiple") ? "select-multiple" : "select-one"; });
  for (const name of ["length", "selectedIndex"]) {
    accessor(selectPrototype, name, function () { return this.options[name]; }, function (value) { this.options[name] = value; });
  }
  accessor(selectPrototype, "value",
    function () { return chosenOptions(this)[0]?.value ?? ""; },
    function (value) { this.selectedIndex = optionsOf(this).findIndex((option) => option.value === String(value)); });
  define(selectPrototype, "item", function item(index) { return this.options.item(index); });
  define(selectPrototype, "namedItem", function namedItem(name) { return this.options.namedItem(String(name)); });
  define(selectPrototype, "add", function add(element, before = null) { this.options.add(element, before); });
  define(selectPrototype, "remove", function remove(...index) {
    if (index.length) this.options.remove(index[0]);
    else Element.prototype.remove.call(this);
  });

  // HTML "constructing the entry list". Field state lives in content
  // attributes (value, checked, selected): that is what typing sets here.
  const disabledControl = (control) => control.hasAttribute("disabled") || Boolean(control.parentElement?.closest("fieldset[disabled]"));
  const formEntries = (form, submitter) => {
    const entries = [];
    for (const control of controlsOf(form)) {
      const name = control.getAttribute("name");
      const tag = control.localName;
      const type = (control.getAttribute("type") || "").toLowerCase();
      if (!name || disabledControl(control) || tag === "fieldset" || tag === "object" || tag === "output") continue;
      if (tag === "button" || (tag === "input" && ["submit", "button", "reset"].includes(type))) {
        if (control === submitter && type !== "button" && type !== "reset") entries.push([name, control.getAttribute("value") ?? ""]);
        continue;
      }
      if (tag === "select") {
        const options = Array.from(control.querySelectorAll("option"));
        let chosen = options.filter((option) => option.hasAttribute("selected") && !option.hasAttribute("disabled"));
        if (!chosen.length && !control.hasAttribute("multiple")) chosen = options.filter((option) => !option.hasAttribute("disabled")).slice(0, 1);
        for (const option of chosen) entries.push([name, option.getAttribute("value") ?? option.textContent.trim()]);
      } else if (tag === "textarea") {
        entries.push([name, control.textContent]);
      } else if (type === "checkbox" || type === "radio") {
        if (control.hasAttribute("checked")) entries.push([name, control.getAttribute("value") ?? "on"]);
      } else if (type === "file") {
        entries.push([name, new File([], "", { type: "application/octet-stream" })]);
      } else {
        entries.push([name, control.getAttribute("value") ?? ""]);
      }
    }
    return entries;
  };
  class FormData {
    constructor(form = undefined, submitter = null) {
      define(this, "_entries", []);
      if (form === undefined || form === null) return;
      if (!(form instanceof HTMLFormElement)) throw new TypeError("Failed to construct 'FormData': parameter 1 is not of type 'HTMLFormElement'.");
      for (const entry of formEntries(form, submitter)) this._entries.push(entry);
    }
    static _value(value, filename) {
      if (value instanceof Blob) return value instanceof File && filename === undefined ? value : new File([value], filename === undefined ? "blob" : String(filename), { type: value.type });
      return String(value);
    }
    append(name, value, filename) { this._entries.push([String(name), FormData._value(value, filename)]); }
    delete(name) { name = String(name); this._entries = this._entries.filter(([key]) => key !== name); }
    get(name) { const entry = this._entries.find(([key]) => key === String(name)); return entry ? entry[1] : null; }
    getAll(name) { return this._entries.filter(([key]) => key === String(name)).map(([, value]) => value); }
    has(name) { return this._entries.some(([key]) => key === String(name)); }
    set(name, value, filename) {
      name = String(name);
      const entry = [name, FormData._value(value, filename)];
      const first = this._entries.findIndex(([key]) => key === name);
      if (first < 0) { this._entries.push(entry); return; }
      this._entries = this._entries.filter(([key], index) => key !== name || index === first);
      this._entries[first] = entry;
    }
    entries() { return this._entries.map(([key, value]) => [key, value])[Symbol.iterator](); }
    keys() { return this._entries.map(([key]) => key)[Symbol.iterator](); }
    values() { return this._entries.map(([, value]) => value)[Symbol.iterator](); }
    forEach(callback, thisArg) { for (const [key, value] of this.entries()) callback.call(thisArg, value, key, this); }
    [Symbol.iterator]() { return this.entries(); }
    // multipart/form-data, as a form submission encodes it (file contents as text).
    _multipart() {
      const boundary = "----perceoFormBoundary" + Math.random().toString(16).slice(2, 14);
      const escape = (text) => String(text).replace(/\r\n|\r|\n/g, "\r\n").replace(/"/g, "%22");
      let body = "";
      for (const [name, value] of this._entries) {
        body += `--${boundary}\r\nContent-Disposition: form-data; name="${escape(name)}"`;
        if (value instanceof File) body += `; filename="${escape(value.name)}"\r\nContent-Type: ${value.type || "application/octet-stream"}\r\n\r\n${host.utf8Decode(value._bytes, false)}\r\n`;
        else body += `\r\n\r\n${String(value).replace(/\r\n|\r|\n/g, "\r\n")}\r\n`;
      }
      return { body: body + `--${boundary}--\r\n`, type: `multipart/form-data; boundary=${boundary}` };
    }
  }
  define(global, "FormData", FormData);

  // ---- DOMParser: HTML is parsed into a new, inert document (its scripts
  // never run). XML types are parsed with the HTML parser too: enough for
  // the SVG and simple XML pages parse, not a conforming XML parser.
  const parserTypes = ["text/html", "text/xml", "application/xml", "application/xhtml+xml", "image/svg+xml"];
  class DOMParser {
    parseFromString(markup, type) {
      if (!parserTypes.includes(type)) throw new TypeError(`Failed to execute 'parseFromString' on 'DOMParser': The provided value '${type}' is not a valid enum value of type DOMParserSupportedType.`);
      const parsed = document.implementation.createHTMLDocument("");
      const html = parsed.documentElement;
      if (type === "text/html") {
        html.innerHTML = String(markup).replace(/^\s*<!doctype[^>]*>/i, "");
        parsed.head = html.querySelector("head");
        parsed.body = html.querySelector("body");
        parsed.title = parsed.head?.querySelector("title")?.textContent.trim() ?? "";
        parsed.contentType = "text/html";
        return parsed;
      }
      const holder = document.createElement("div");
      holder.innerHTML = String(markup).replace(/^\s*<\?xml[^>]*\?>/i, "");
      const root = holder.firstElementChild;
      Object.assign(parsed, {
        documentElement: root, head: null, body: null, title: "", contentType: type,
        querySelector: (selectors) => holder.querySelector(selectors),
        querySelectorAll: (selectors) => holder.querySelectorAll(selectors),
        getElementById: (id) => holder.querySelector("#" + CSS.escape(id)),
        getElementsByTagName: (tag) => holder.getElementsByTagName(tag),
      });
      return parsed;
    }
  }
  define(global, "DOMParser", DOMParser);
  getter(Document.prototype, "doctype", function () {
    return this.firstChild && this.firstChild.nodeType === 10 ? this.firstChild : null;
  });

  // ---- Fonts: none are loaded (nothing is drawn), so every check passes at once.
  class FontFace {
    constructor(family, source, descriptors = {}) {
      Object.assign(this, { family: String(family), status: "loaded", style: descriptors.style || "normal", weight: descriptors.weight || "normal", display: descriptors.display || "auto" });
      define(this, "loaded", Promise.resolve(this));
    }
    load() { return Promise.resolve(this); }
  }
  define(global, "FontFace", FontFace);
  const fonts = Object.assign(new EventTarget(), {
    status: "loaded", size: 0,
    add() { return fonts; }, delete: () => false, clear() {}, has: () => false, forEach() {},
    check: () => true, load: () => Promise.resolve([]),
    values: () => [][Symbol.iterator](), [Symbol.iterator]: () => [][Symbol.iterator](),
  });
  define(fonts, "ready", Promise.resolve(fonts));
  define(fonts, "onloadingdone", null);
  getter(Document.prototype, "fonts", () => fonts);

  // ---- Attribute nodes, as far as libraries use them.
  define(Element.prototype, "getAttributeNode", function getAttributeNode(name) { return this.attributes.getNamedItem(name); });
  define(Element.prototype, "removeAttributeNode", function removeAttributeNode(attribute) {
    if (!attribute || this.getAttributeNode(attribute.name) !== attribute) {
      throw new DOMException("The node provided is not an attribute of this element.", "NotFoundError");
    }
    return detachAttribute(this, attribute);
  });
  define(Element.prototype, "setAttributeNode", function setAttributeNode(attribute) {
    if (attribute.ownerElement && attribute.ownerElement !== this) {
      throw new DOMException("The attribute is in use by another element.", "InUseAttributeError");
    }
    const old = this.getAttributeNode(attribute.name);
    if (old === attribute) return old;
    const value = attribute.value;
    if (old) detachAttribute(this, old);
    this.setAttribute(attribute.name, value);
    if (!attributeNodes.has(this)) attributeNodes.set(this, new Map());
    attributeNodes.get(this).set(attribute.name, attribute);
    attribute._element = this;
    return old;
  });
  define(Document.prototype, "createAttribute", (name) => new Attr(null, String(name).toLowerCase()));

  // ---- Names libraries test with instanceof or typeof, for objects this
  // engine makes differently (shadow roots are fragments; doctypes are
  // not exposed as nodes).
  class ShadowRoot {}
  define(ShadowRoot, Symbol.hasInstance, (value) => value instanceof DocumentFragment && "host" in value);
  define(global, "ShadowRoot", ShadowRoot);
  class DocumentType {}
  define(DocumentType, Symbol.hasInstance, (value) => value !== null && typeof value === "object" && value.nodeType === 10);
  define(global, "DocumentType", DocumentType);
  // Path2D records nothing: canvases draw nothing.
  define(global, "Path2D", class Path2D {
    addPath() {} closePath() {} moveTo() {} lineTo() {} bezierCurveTo() {} quadraticCurveTo() {}
    arc() {} arcTo() {} ellipse() {} rect() {} roundRect() {}
  });

  // ---- performance: no timeline is recorded, so there are no entries.
  const noEntries = () => [];
  for (const name of ["getEntries", "getEntriesByType", "getEntriesByName"]) define(performance, name, noEntries);
  for (const name of ["clearMarks", "clearMeasures", "clearResourceTimings", "setResourceTimingBufferSize"]) define(performance, name, () => {});
  define(performance, "mark", (name, options = {}) => ({ name: String(name), entryType: "mark", startTime: options.startTime ?? performance.now(), duration: 0, detail: options.detail ?? null }));
  define(performance, "measure", (name) => ({ name: String(name), entryType: "measure", startTime: 0, duration: 0, detail: null }));
  define(performance, "toJSON", () => ({ timeOrigin: performance.timeOrigin }));
  // The legacy navigation timing: every milestone at the time origin.
  const origin = Math.round(performance.timeOrigin);
  const timing = {};
  for (const name of ["navigationStart", "fetchStart", "domainLookupStart", "domainLookupEnd", "connectStart", "connectEnd",
    "requestStart", "responseStart", "responseEnd", "domLoading", "domInteractive", "domContentLoadedEventStart",
    "domContentLoadedEventEnd", "domComplete", "loadEventStart", "loadEventEnd"]) timing[name] = origin;
  Object.assign(timing, { unloadEventStart: 0, unloadEventEnd: 0, redirectStart: 0, redirectEnd: 0, secureConnectionStart: 0 });
  define(performance, "timing", Object.freeze(timing));
  define(performance, "navigation", Object.freeze({ type: 0, redirectCount: 0, TYPE_NAVIGATE: 0, TYPE_RELOAD: 1, TYPE_BACK_FORWARD: 2 }));

  // ---- The HTML Standard's legacy factory functions.
  const factory = (name, tag, init) => {
    const make = function (...args) {
      if (!new.target) throw new TypeError(`Failed to construct '${name}': Please use the 'new' operator.`);
      const element = document.createElement(tag);
      init(element, ...args);
      return element;
    };
    Object.defineProperty(make, "name", { value: name });
    make.prototype = document.createElement(tag).constructor.prototype;
    define(global, name, make);
  };
  factory("Image", "img", (img, width, height) => {
    if (width !== undefined) img.setAttribute("width", String(width));
    if (height !== undefined) img.setAttribute("height", String(height));
  });
  factory("Audio", "audio", (audio, src) => {
    audio.setAttribute("preload", "auto");
    if (src !== undefined) audio.setAttribute("src", String(src));
  });
  factory("Option", "option", (option, text = "", value, defaultSelected = false, selected = false) => {
    if (text !== "") option.textContent = String(text);
    if (value !== undefined) option.setAttribute("value", String(value));
    if (defaultSelected) option.setAttribute("selected", "");
    if (selected) option._selected = true;
  });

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
  // The root element's client box is the viewport (CSSOM View), and the body
  // spans it, so scripts that pick a layout by `document.body.clientWidth` or
  // `documentElement.clientWidth` (jQuery's window width) pick the desktop
  // one, as `innerWidth` says. Every other box stays 0 wide: there is no layout.
  getter(Element.prototype, "clientWidth", function () {
    return this === document.documentElement || this === document.body ? viewport.width : 0;
  });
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
    decode(input = new Uint8Array(0), options = {}) {
      let bytes = ArrayBuffer.isView(input) ? new Uint8Array(input.buffer, input.byteOffset, input.byteLength) : new Uint8Array(input);
      if (this._held?.length) {
        const joined = new Uint8Array(this._held.length + bytes.length);
        joined.set(this._held);
        joined.set(bytes, this._held.length);
        bytes = joined;
      }
      // With `stream`, a character cut off at the end waits for the rest.
      const whole = options.stream ? bytes.length - cutCharacter(bytes) : bytes.length;
      define(this, "_held", bytes.slice(whole));
      const text = host.utf8Decode(bytes.slice(0, whole), this.fatal);
      const first = !this._started;
      define(this, "_started", Boolean(options.stream) && (this._started || whole > 0));
      return first && !this.ignoreBOM && text.charCodeAt(0) === 0xfeff ? text.slice(1) : text;
    }
  }
  // How many bytes at the end of `bytes` start a UTF-8 character that they
  // do not finish.
  const cutCharacter = (bytes) => {
    for (let back = 1; back <= Math.min(3, bytes.length); back++) {
      const byte = bytes[bytes.length - back];
      if (byte < 0x80) return 0;
      if (byte >= 0xc0) return (byte >= 0xf0 ? 4 : byte >= 0xe0 ? 3 : 2) > back ? back : 0;
    }
    return 0;
  };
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
    if (body instanceof FormData) return body._multipart().body;
    if (body instanceof Blob) return host.utf8Decode(body._bytes, false);
    if (body instanceof ArrayBuffer || ArrayBuffer.isView(body)) return host.utf8Decode(body, false);
    return String(body);
  };

  // A request body as text, with the Content-Type it implies (the Fetch
  // standard's "extract a body"): FormData gets one boundary for both.
  const requestBody = (body) => {
    if (body instanceof FormData) return body._multipart();
    const type = body instanceof URLSearchParams ? "application/x-www-form-urlencoded;charset=UTF-8"
      : typeof body === "string" ? "text/plain;charset=UTF-8"
      : body instanceof Blob && body.type ? body.type : null;
    return { body: bodyText(body), type };
  };

  // Body reading shared by Request and Response; the body is kept as bytes.
  const bodyMixin = (cls) => {
    Object.assign(cls.prototype, {
      _take() {
        if (this.bodyUsed || this._body?.locked) return Promise.reject(new TypeError("Body has already been consumed."));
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
    // Looking at `body` does not use it up; reading from it does.
    getter(cls.prototype, "body", function () {
      const bytes = this._bytes;
      if (!bytes) return null;
      if (this._body) return this._body;
      const owner = this;
      define(this, "_body", new ReadableStream({
        pull(controller) {
          define(owner, "bodyUsed", true);
          if (bytes.length) controller.enqueue(bytes);
          controller.close();
        },
      }, { highWaterMark: 0 }));
      return this._body;
    });
  };

  class Request {
    constructor(input, init = {}) {
      const source = input instanceof Request ? input : null;
      define(this, "url", new URL(source ? source.url : String(input), document.baseURI).href);
      define(this, "method", String(init.method || (source && source.method) || "GET").toUpperCase());
      define(this, "headers", new Headers(init.headers || (source && source.headers) || undefined));
      define(this, "signal", init.signal || (source && source.signal) || new AbortSignal());
      define(this, "credentials", init.credentials || "same-origin");
      define(this, "mode", init.mode || "cors");
      define(this, "cache", init.cache || "default");
      define(this, "redirect", init.redirect || "follow");
      define(this, "referrer", "about:client");
      define(this, "bodyUsed", false);
      const { body: text, type } = requestBody(init.body !== undefined ? init.body : null);
      if (text !== null && type && !this.headers.has("content-type")) this.headers.set("content-type", type);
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
      this._url = new URL(String(url), document.baseURI).href;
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
      const encoded = this._method === "GET" || this._method === "HEAD" ? { body: null, type: null } : requestBody(body);
      if (encoded.body !== null && encoded.type && !this._headers.some(([name]) => name.toLowerCase() === "content-type")) this._headers.push(["Content-Type", encoded.type]);
      send(this._method, this._url, this._headers, encoded.body).then(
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

  // ---- Streams: chunks in order, errors, `pull`, and pipes. No byte
  // readers (BYOB), and a transform does not hold its writer back.
  const settled = () => {
    const out = {};
    out.promise = new Promise((resolve, reject) => { out.resolve = resolve; out.reject = reject; });
    out.promise.catch(() => {});
    return out;
  };
  class ReadableStream {
    constructor(source = {}, strategy = {}) {
      for (const [name, value] of Object.entries({
        _source: source ?? {}, _chunks: [], _waiting: [], _state: "readable", _error: undefined, _reader: null,
        _closing: false, _pulling: false, _again: false, _started: false, _high: strategy?.highWaterMark ?? 1, _closed: settled(),
      })) define(this, name, value);
      const stream = this;
      define(this, "_controller", {
        get desiredSize() { return stream._state === "errored" ? null : stream._state === "closed" ? 0 : stream._high - stream._chunks.length; },
        enqueue(chunk) {
          if (stream._closing || stream._state !== "readable") throw new TypeError("Cannot enqueue a chunk into a closed readable stream");
          if (stream._waiting.length) stream._waiting.shift().resolve({ value: chunk, done: false });
          else stream._chunks.push(chunk);
          stream._pull();
        },
        close() {
          if (stream._closing || stream._state !== "readable") throw new TypeError("Cannot close a readable stream twice");
          stream._closing = true;
          if (!stream._chunks.length) stream._end();
        },
        error(error) { stream._fail(error); },
      });
      const started = this._source.start?.(this._controller);
      Promise.resolve(started).then(() => { this._started = true; this._pull(); }, (error) => this._fail(error));
    }
    _pull() {
      if (!this._started || this._closing || this._state !== "readable" || !this._source.pull) return;
      if (!this._waiting.length && this._chunks.length >= this._high) return;
      // Asked again during a pull: one more after it. A pull that brought
      // nothing is not repeated by itself, or it would never end.
      if (this._pulling) { this._again = true; return; }
      this._pulling = true;
      new Promise((resolve) => resolve(this._source.pull(this._controller)))
        .then(() => {
          this._pulling = false;
          if (this._again) { this._again = false; this._pull(); }
        }, (error) => this._fail(error));
    }
    _end() {
      this._state = "closed";
      for (const read of this._waiting.splice(0)) read.resolve({ value: undefined, done: true });
      this._closed.resolve();
    }
    _fail(error) {
      if (this._state !== "readable") return;
      this._state = "errored";
      this._error = error;
      this._chunks.length = 0;
      for (const read of this._waiting.splice(0)) read.reject(error);
      this._closed.reject(error);
    }
    _read() {
      if (this._chunks.length) {
        const value = this._chunks.shift();
        if (this._closing && !this._chunks.length) this._end();
        else this._pull();
        return Promise.resolve({ value, done: false });
      }
      if (this._state === "errored") return Promise.reject(this._error);
      if (this._state === "closed") return Promise.resolve({ value: undefined, done: true });
      const read = settled();
      this._waiting.push(read);
      this._pull();
      return read.promise;
    }
    _cancel(reason) {
      if (this._state === "errored") return Promise.reject(this._error);
      if (this._state === "closed") return Promise.resolve();
      this._chunks.length = 0;
      this._end();
      return new Promise((resolve) => resolve(this._source.cancel?.(reason))).then(() => undefined);
    }
    get locked() { return this._reader !== null; }
    getReader() { return new ReadableStreamDefaultReader(this); }
    cancel(reason) {
      if (this.locked) return Promise.reject(new TypeError("Cannot cancel a locked stream"));
      return this._cancel(reason);
    }
    tee() {
      const reader = this.getReader();
      const controllers = [];
      let reading = false;
      const pull = () => {
        if (reading) return;
        reading = true;
        return reader.read().then(({ value, done }) => {
          reading = false;
          for (const controller of controllers) {
            try { if (done) controller.close(); else controller.enqueue(value); } catch { /* that branch was cancelled */ }
          }
        }, (error) => controllers.forEach((controller) => controller.error(error)));
      };
      const branch = () => new ReadableStream({ start(controller) { controllers.push(controller); }, pull });
      return [branch(), branch()];
    }
    async pipeTo(destination, options = {}) {
      const reader = this.getReader();
      const writer = destination.getWriter();
      try {
        for (;;) {
          options.signal?.throwIfAborted();
          const { value, done } = await reader.read().catch(async (error) => {
            if (!options.preventAbort) await writer.abort(error);
            throw error;
          });
          if (done) break;
          await writer.write(value).catch(async (error) => {
            if (!options.preventCancel) await reader.cancel(error);
            throw error;
          });
        }
        if (!options.preventClose) await writer.close();
      } finally {
        reader.releaseLock();
        writer.releaseLock();
      }
    }
    pipeThrough(transform, options) {
      this.pipeTo(transform.writable, options).catch(() => {});
      return transform.readable;
    }
    values({ preventCancel = false } = {}) {
      const reader = this.getReader();
      return {
        async next() {
          const result = await reader.read();
          if (result.done) reader.releaseLock();
          return result;
        },
        async return(value) {
          if (!preventCancel) await reader.cancel(value);
          reader.releaseLock();
          return { value, done: true };
        },
        [Symbol.asyncIterator]() { return this; },
      };
    }
    [Symbol.asyncIterator](options) { return this.values(options); }
    static from(items) {
      const iterator = items[Symbol.asyncIterator]?.() ?? items[Symbol.iterator]();
      return new ReadableStream({
        async pull(controller) {
          const { value, done } = await iterator.next();
          if (done) controller.close();
          else controller.enqueue(await value);
        },
        async cancel(reason) { await iterator.return?.(reason); },
      }, { highWaterMark: 0 });
    }
  }
  class ReadableStreamDefaultReader {
    constructor(stream) {
      if (stream.locked) throw new TypeError("The stream is already locked to a reader");
      define(this, "_stream", stream);
      define(this, "_closed", stream._closed.promise);
      stream._reader = this;
    }
    get closed() { return this._closed; }
    read() { return this._stream ? this._stream._read() : Promise.reject(new TypeError("The reader was released")); }
    cancel(reason) { return this._stream ? this._stream._cancel(reason) : Promise.reject(new TypeError("The reader was released")); }
    releaseLock() {
      if (!this._stream) return;
      for (const read of this._stream._waiting.splice(0)) read.reject(new TypeError("The reader was released"));
      this._stream._reader = null;
      this._stream = null;
    }
  }
  class WritableStream {
    constructor(sink = {}) {
      for (const [name, value] of Object.entries({
        _sink: sink ?? {}, _state: "writable", _error: undefined, _writer: null, _closed: settled(), _last: null,
      })) define(this, name, value);
      const stream = this;
      define(this, "_controller", { signal: new AbortSignal(), error(error) { stream._fail(error); } });
      const started = this._sink.start?.(this._controller);
      this._last = Promise.resolve(started).catch((error) => this._fail(error));
    }
    _fail(error) {
      if (this._state === "errored" || this._state === "closed") return;
      this._state = "errored";
      this._error = error;
      this._closed.reject(error);
    }
    // Runs `work` once what was written before it is done.
    _queue(work) {
      const done = this._last.then(() => {
        if (this._state === "errored") throw this._error;
        return work();
      });
      this._last = done.catch((error) => this._fail(error));
      return done.then(() => undefined);
    }
    _write(chunk) {
      if (this._state === "closing" || this._state === "closed") return Promise.reject(new TypeError("Cannot write to a closed stream"));
      return this._queue(() => this._sink.write?.(chunk, this._controller));
    }
    _close() {
      if (this._state === "closing" || this._state === "closed") return Promise.reject(new TypeError("Cannot close a stream twice"));
      const closing = this._queue(() => this._sink.close?.());
      if (this._state === "writable") this._state = "closing";
      return closing.then(() => { this._state = "closed"; this._closed.resolve(); });
    }
    _abort(reason) {
      if (this._state === "errored" || this._state === "closed") return Promise.resolve();
      this._fail(reason);
      return new Promise((resolve) => resolve(this._sink.abort?.(reason))).then(() => undefined);
    }
    get locked() { return this._writer !== null; }
    getWriter() { return new WritableStreamDefaultWriter(this); }
    abort(reason) { return this.locked ? Promise.reject(new TypeError("Cannot abort a locked stream")) : this._abort(reason); }
    close() { return this.locked ? Promise.reject(new TypeError("Cannot close a locked stream")) : this._close(); }
  }
  class WritableStreamDefaultWriter {
    constructor(stream) {
      if (stream.locked) throw new TypeError("The stream is already locked to a writer");
      define(this, "_stream", stream);
      define(this, "_closed", stream._closed.promise);
      stream._writer = this;
    }
    _use(act) { return this._stream ? act(this._stream) : Promise.reject(new TypeError("The writer was released")); }
    get closed() { return this._closed; }
    get ready() { return this._use((stream) => stream._last.then(() => undefined)); }
    get desiredSize() { return this._stream?._state === "errored" ? null : this._stream?._state === "writable" ? 1 : 0; }
    write(chunk) { return this._use((stream) => stream._write(chunk)); }
    close() { return this._use((stream) => stream._close()); }
    abort(reason) { return this._use((stream) => stream._abort(reason)); }
    releaseLock() { if (this._stream) { this._stream._writer = null; this._stream = null; } }
  }
  class TransformStream {
    constructor(transformer = {}) {
      const use = transformer ?? {};
      let out;
      define(this, "readable", new ReadableStream({ start(controller) { out = controller; } }));
      const readable = this.readable;
      const controller = {
        get desiredSize() { return out.desiredSize; },
        enqueue: (chunk) => out.enqueue(chunk),
        error: (error) => out.error(error),
        terminate: () => out.close(),
      };
      const orFail = async (work) => { try { await work(); } catch (error) { out.error(error); throw error; } };
      define(this, "writable", new WritableStream({
        start: () => use.start?.(controller),
        write: (chunk) => orFail(() => (use.transform ? use.transform(chunk, controller) : out.enqueue(chunk))),
        close: () => orFail(async () => { await use.flush?.(controller); if (readable._state === "readable" && !readable._closing) out.close(); }),
        abort: (reason) => out.error(reason),
      }));
    }
  }
  const textStream = (name, encoding, transformer) => ({
    [name]: class {
      constructor(...options) {
        const { readable, writable } = new TransformStream(transformer(...options));
        define(this, "readable", readable);
        define(this, "writable", writable);
      }
      get encoding() { return encoding; }
    },
  })[name];
  const TextDecoderStream = textStream("TextDecoderStream", "utf-8", (label, options) => {
    const decoder = new TextDecoder(label, options);
    const send = (text, controller) => { if (text) controller.enqueue(text); };
    return {
      transform: (chunk, controller) => send(decoder.decode(chunk, { stream: true }), controller),
      flush: (controller) => send(decoder.decode(), controller),
    };
  });
  const TextEncoderStream = textStream("TextEncoderStream", "utf-8", () => {
    const encoder = new TextEncoder();
    return { transform: (chunk, controller) => controller.enqueue(encoder.encode(String(chunk))) };
  });
  class CountQueuingStrategy {
    constructor({ highWaterMark }) { define(this, "highWaterMark", highWaterMark); }
    size() { return 1; }
  }
  class ByteLengthQueuingStrategy {
    constructor({ highWaterMark }) { define(this, "highWaterMark", highWaterMark); }
    size(chunk) { return chunk.byteLength; }
  }
  for (const cls of [
    ReadableStream, ReadableStreamDefaultReader, WritableStream, WritableStreamDefaultWriter, TransformStream,
    TextDecoderStream, TextEncoderStream, CountQueuingStrategy, ByteLengthQueuingStrategy,
  ]) define(global, cls.name, cls);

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
  // that waits to be scrolled into view should load. Scrolling (the host's
  // trusted `scroll` event, below) reports the elements still observed again.
  const watching = new Set(); // the observers that have targets
  class IntersectionObserver {
    constructor(callback, options = {}) {
      this._callback = callback;
      this.root = options.root || null;
      this.rootMargin = options.rootMargin || "0px";
      this.thresholds = [].concat(options.threshold || 0);
      this._targets = new Set();
    }
    observe(target) {
      this._targets.add(target);
      watching.add(this);
      setTimeout(() => {
        this._callback([visible(target)], this);
      }, 0);
    }
    unobserve(target) { this._targets.delete(target); }
    disconnect() {
      this._targets.clear();
      watching.delete(this);
    }
    takeRecords() { return []; }
  }
  const visible = (target) => ({ target, isIntersecting: true, intersectionRatio: 1, time: performance.now(), boundingClientRect: {}, intersectionRect: {}, rootBounds: null });
  // The agent's scroll: one screen further down, and everything still watched
  // for comes into view, which is how endless lists load their next part.
  // First in line on the window, so that the page's own listeners see the new position.
  // There is no layout, so a page cannot know where its end is: once the
  // agent scrolls, the page is as long as what has been scrolled past, so
  // every way of asking "is this the end?" says yes.
  const pageBoxes = () => {
    const page = document.documentElement;
    const height = () => global.scrollY + viewport.height;
    for (const box of [page, document.body]) {
      if (!box) continue;
      getter(box, "scrollHeight", height);
      getter(box, "offsetHeight", height);
    }
    if (!page) return;
    getter(page, "clientHeight", () => viewport.height);
    getter(page, "scrollTop", () => global.scrollY);
  };
  let reporting = false;
  global.addEventListener("scroll", (event) => {
    if (!event.isTrusted) return;
    if (event.target === document) {
      global.scrollY += viewport.height;
      global.pageYOffset = global.scrollY;
      pageBoxes();
    }
    if (reporting) return; // one scroll, however many boxes it passes through
    reporting = true;
    setTimeout(() => { reporting = false; }, 0);
    for (const observer of [...watching]) {
      setTimeout(() => {
        const entries = [...observer._targets].filter((target) => target.isConnected).map(visible);
        if (entries.length) observer._callback(entries, observer);
      }, 0);
    }
  }, true);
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

  // ---- Custom elements (autonomous ones, `<x-y>`).
  // An element is upgraded (its class's constructor runs on it) when its name
  // is defined, when a script makes it (`new`, createElement, importNode,
  // cloneNode) and when markup is parsed into the page (innerHTML, outerHTML,
  // insertAdjacentHTML). connectedCallback runs when an upgraded element is in
  // the document, at upgrade or when appendChild, insertBefore, replaceChild,
  // append, prepend, before, after, replaceWith, replaceChildren or
  // insertAdjacentElement puts it there. attributeChangedCallback runs for the
  // observed attributes present at upgrade and for setAttribute,
  // removeAttribute and toggleAttribute. An error in a constructor or callback
  // is reported as uncaught and does not reach the caller.
  // Not done: customized built-ins (`{ extends }`: defined, never upgraded),
  // disconnectedCallback and adoptedCallback, elements in shadow roots, and
  // attributes changed through properties (`el.id = ...`) or `attributes`.
  const HTML_NAMESPACE = "http://www.w3.org/1999/xhtml";
  const definitions = new Map(); // name -> definition
  const byConstructor = new Map(); // constructor -> definition
  const waiting = new Map();
  const upgraded = new WeakMap(); // element -> its definition, or null if its constructor failed
  const connected = new WeakSet(); // upgraded elements whose connectedCallback ran
  const ALREADY_CONSTRUCTED = Symbol("already constructed");
  const nativeCreateElement = Document.prototype.createElement;
  const reportLater = (error) => queueMicrotask(() => { throw error; });
  const VALID_NAME = /^[a-z][^A-Z\s/>]*-[^A-Z\s/>]*$/;
  const RESERVED_NAMES = new Set(["annotation-xml", "color-profile", "font-face", "font-face-src", "font-face-uri", "font-face-format", "font-face-name", "missing-glyph"]);
  let candidates = ""; // a selector for every defined name
  const cssName = (name) => name.replace(/[^a-z0-9_-]/g, (c) => `\\${c.codePointAt(0).toString(16)} `);

  const NativeHTMLElement = global.HTMLElement;
  // The constructor a custom element class extends: during an upgrade it
  // hands back the element being upgraded, otherwise it makes a new one.
  // A function expression, not a declaration: a declaration would be hoisted
  // over the whole prelude, and code above would see it instead of the native one.
  const PageHTMLElement = function HTMLElement() {
    const definition = new.target && byConstructor.get(new.target);
    if (!definition || definition.builtIn) throw new TypeError("Illegal constructor");
    const stack = definition.constructing;
    let element;
    if (stack.length) {
      element = stack[stack.length - 1];
      if (element === ALREADY_CONSTRUCTED) throw new TypeError("This instance is already constructed");
      stack[stack.length - 1] = ALREADY_CONSTRUCTED;
    } else {
      element = nativeCreateElement.call(document, definition.name);
      upgraded.set(element, definition);
    }
    Object.setPrototypeOf(element, new.target.prototype);
    return element;
  };
  PageHTMLElement.prototype = NativeHTMLElement.prototype;
  Object.setPrototypeOf(PageHTMLElement, Object.getPrototypeOf(NativeHTMLElement));
  define(NativeHTMLElement.prototype, "constructor", PageHTMLElement);
  define(global, "HTMLElement", PageHTMLElement);

  const callBack = (element, callback, args) => {
    if (typeof callback !== "function") return;
    try {
      callback.apply(element, args);
    } catch (error) {
      reportLater(error);
    }
  };
  const connect = (element, definition) => {
    connected.add(element);
    callBack(element, definition.connectedCallback, []);
  };
  const upgrade = (element, definition) => {
    upgraded.set(element, definition);
    definition.constructing.push(element);
    try {
      if (new definition.constructor() !== element) throw new TypeError("A custom element's constructor must not return another object");
    } catch (error) {
      upgraded.set(element, null);
      reportLater(error);
      return;
    } finally {
      definition.constructing.pop();
    }
    for (const name of definition.observed) {
      if (element.hasAttribute(name)) callBack(element, definition.attributeChangedCallback, [name, null, element.getAttribute(name), null]);
    }
    if (element.isConnected) connect(element, definition);
  };
  // Upgrades the defined elements at and under `node`, and connects the
  // upgraded ones that are now in the document.
  const settle = (node) => {
    if (!candidates || !node || typeof node.nodeType !== "number") return;
    const found = node.nodeType === 1 && node.matches(candidates) ? [node] : [];
    if (typeof node.querySelectorAll === "function") found.push(...node.querySelectorAll(candidates));
    for (const element of found) {
      const definition = definitions.get(element.localName);
      if (!definition || element.namespaceURI !== HTML_NAMESPACE) continue;
      if (!upgraded.has(element)) upgrade(element, definition);
      else if (upgraded.get(element) === definition && element.isConnected && !connected.has(element)) connect(element, definition);
    }
  };
  // The nodes an insertion moves: a fragment's children rather than the fragment.
  const inserted = (nodes) =>
    nodes.flatMap((node) => (node && node.nodeType === 11 ? Array.from(node.childNodes) : node && typeof node.nodeType === "number" ? [node] : []));
  const after = (prototype, name, collect) => {
    const descriptor = Object.getOwnPropertyDescriptor(prototype, name);
    if (!descriptor || typeof descriptor.value !== "function") return;
    const native = descriptor.value;
    const wrapped = {
      [name](...args) {
        if (!candidates) return native.apply(this, args);
        const nodes = collect.call(this, args);
        const result = native.apply(this, args);
        for (const node of nodes) settle(node === RESULT ? result : node);
        return result;
      },
    }[name];
    Object.defineProperty(prototype, name, { ...descriptor, value: wrapped });
  };
  const RESULT = Symbol("the call's result");
  const parentOrSelf = function () { return [this.parentNode || this]; };
  after(Node.prototype, "appendChild", (args) => inserted(args.slice(0, 1)));
  after(Node.prototype, "insertBefore", (args) => inserted(args.slice(0, 1)));
  after(Node.prototype, "replaceChild", (args) => inserted(args.slice(0, 1)));
  after(Node.prototype, "cloneNode", () => [RESULT]);
  after(Document.prototype, "importNode", () => [RESULT]);
  after(Element.prototype, "insertAdjacentElement", (args) => inserted(args.slice(1, 2)));
  after(Element.prototype, "insertAdjacentHTML", parentOrSelf);
  for (const prototype of [Element.prototype, Document.prototype, DocumentFragment.prototype]) {
    for (const name of ["append", "prepend", "replaceChildren"]) after(prototype, name, inserted);
  }
  for (const prototype of [Element.prototype, CharacterData.prototype]) {
    for (const name of ["before", "after", "replaceWith"]) after(prototype, name, inserted);
  }
  for (const name of ["innerHTML", "outerHTML"]) {
    const descriptor = Object.getOwnPropertyDescriptor(Element.prototype, name);
    if (!descriptor || !descriptor.set) continue;
    const set = descriptor.set;
    Object.defineProperty(Element.prototype, name, {
      ...descriptor,
      set(markup) {
        const root = name === "outerHTML" ? this.parentNode : this;
        set.call(this, markup);
        settle(root);
      },
    });
  }
  // Observed attributes of upgraded elements.
  for (const name of ["setAttribute", "removeAttribute", "toggleAttribute"]) {
    const descriptor = Object.getOwnPropertyDescriptor(Element.prototype, name);
    if (!descriptor || typeof descriptor.value !== "function") continue;
    const native = descriptor.value;
    const wrapped = {
      [name](...args) {
        const definition = upgraded.get(this);
        const attribute = String(args[0]).toLowerCase();
        if (!definition || !definition.observed.has(attribute)) return native.apply(this, args);
        const old = this.getAttribute(attribute);
        const result = native.apply(this, args);
        const value = this.getAttribute(attribute);
        if (old !== null || value !== null) callBack(this, definition.attributeChangedCallback, [attribute, old, value, null]);
        return result;
      },
    }[name];
    Object.defineProperty(Element.prototype, name, { ...descriptor, value: wrapped });
  }
  {
    const descriptor = Object.getOwnPropertyDescriptor(Document.prototype, "createElement");
    Object.defineProperty(Document.prototype, "createElement", {
      ...descriptor,
      value: function createElement(name, options) {
        const definition = definitions.get(String(name).toLowerCase());
        if (definition && !definition.builtIn && this === document) return new definition.constructor();
        return nativeCreateElement.call(this, name, options);
      },
    });
  }

  define(global, "customElements", {
    define(name, constructor, options = {}) {
      name = String(name);
      if (typeof constructor !== "function") throw new TypeError("The constructor of a custom element must be a function");
      if (!VALID_NAME.test(name) || RESERVED_NAMES.has(name)) throw new DOMException(`'${name}' is not a valid custom element name`, "SyntaxError");
      if (definitions.has(name)) throw new DOMException(`'${name}' has already been defined`, "NotSupportedError");
      if (byConstructor.has(constructor)) throw new DOMException("This constructor has already been used with this registry", "NotSupportedError");
      const prototype = constructor.prototype;
      const definition = {
        name,
        constructor,
        builtIn: options && options.extends !== undefined,
        observed: new Set(typeof prototype.attributeChangedCallback === "function" ? [].concat(constructor.observedAttributes || []).map(String) : []),
        connectedCallback: prototype.connectedCallback,
        attributeChangedCallback: prototype.attributeChangedCallback,
        constructing: [],
      };
      definitions.set(name, definition);
      byConstructor.set(constructor, definition);
      if (!definition.builtIn) {
        candidates = [candidates, cssName(name)].filter(Boolean).join(",");
        settle(document);
      }
      (waiting.get(name) || []).forEach((resolve) => resolve(constructor));
      waiting.delete(name);
    },
    get: (name) => definitions.get(String(name))?.constructor,
    getName: (constructor) => byConstructor.get(constructor)?.name ?? null,
    whenDefined: (name) =>
      definitions.has(String(name))
        ? Promise.resolve(definitions.get(String(name)).constructor)
        : new Promise((resolve) => waiting.set(String(name), [...(waiting.get(String(name)) || []), resolve])),
    upgrade(root) {
      if (!candidates || !root || typeof root.nodeType !== "number") return;
      const found = root.nodeType === 1 && root.matches(candidates) ? [root] : [];
      if (typeof root.querySelectorAll === "function") found.push(...root.querySelectorAll(candidates));
      for (const element of found) {
        const definition = definitions.get(element.localName);
        if (definition && !upgraded.has(element) && element.namespaceURI === HTML_NAMESPACE) upgrade(element, definition);
      }
    },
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

  // ---- Type names: `Object.prototype.toString.call(node)` names the node's
  // interface ("[object HTMLDivElement]"). Libraries tell page objects from
  // plain ones by it: Vue wraps anything named "Object" in a proxy.
  // The language's own objects keep the names it gives them. Typed arrays get
  // theirs from an accessor on the prototype they share: a second name on top
  // breaks libraries that look for the accessor (which-typed-array, call-bind).
  const language = [Object, Function, Array, Number, Boolean, String, Date, RegExp];
  const TypedArray = Object.getPrototypeOf(Uint8Array);
  const nameType = (target, name) => Object.defineProperty(target, Symbol.toStringTag, { value: name, configurable: true });
  for (const name of Object.getOwnPropertyNames(global)) {
    if (!/^[A-Z]/.test(name)) continue;
    const { value: type } = Object.getOwnPropertyDescriptor(global, name);
    const prototype = typeof type === "function" ? type.prototype : null;
    if (!prototype || language.includes(type) || type === Error || Object.getPrototypeOf(type) === Error) continue;
    if (Object.getPrototypeOf(type) === TypedArray) continue;
    // `Image` and the like share the prototype of the element they make.
    if (Object.hasOwn(prototype, Symbol.toStringTag) || (Object.hasOwn(prototype, "constructor") && prototype.constructor.name !== name)) continue;
    nameType(prototype, name);
  }
  for (const [name, object] of Object.entries({ Crypto: global.crypto, CustomElementRegistry: global.customElements, History: global.history, Navigator: global.navigator, Screen: global.screen, Selection: selection })) {
    nameType(object, name);
  }
})(globalThis);
