// What a page finds when its scripts begin. The tree itself is in Rust, every node has a number.
(() => {
'use strict';
const G = globalThis;
const hide = (o, all) => { for (const k of Object.keys(all)) Object.defineProperty(o, k, { value: all[k], writable: true, configurable: true, enumerable: false }); };
const wraps = new Map();
let upgrading = 0;

class Event {
  constructor(type, o = {}) { this.type = String(type); this.bubbles = !!o.bubbles; this.cancelable = !!o.cancelable; this.composed = !!o.composed; this.defaultPrevented = false; this.target = null; this.currentTarget = null; this.timeStamp = clock; this.isTrusted = false; this.eventPhase = 0; this._stop = 0; }
  preventDefault() { if (this.cancelable) this.defaultPrevented = true; }
  stopPropagation() { this._stop = Math.max(this._stop, 1); }
  stopImmediatePropagation() { this._stop = 2; }
  composedPath() { const out = []; for (let n = this.target; n; n = n.parentNode) out.push(n); out.push(G); return out; }
  initEvent(t, b, c) { this.type = t; this.bubbles = !!b; this.cancelable = !!c; }
  get returnValue() { return !this.defaultPrevented; } set returnValue(v) { if (!v) this.preventDefault(); }
}
class CustomEvent extends Event { constructor(t, o = {}) { super(t, o); this.detail = o.detail === undefined ? null : o.detail; } initCustomEvent(t, b, c, d) { this.initEvent(t, b, c); this.detail = d; } }
const more = (name, base = Event) => ({ [name]: class extends base { constructor(t, o = {}) { super(t, o); for (const k of Object.keys(o)) if (!(k in this)) this[k] = o[k]; } } })[name];
const listeners = new WeakMap();
class EventTarget {
  addEventListener(type, call, o) {
    if (!call) return;
    if (this instanceof Node && this._ !== undefined) { if (/^(click|mousedown|mouseup|pointerdown|pointerup)$/.test(type)) $listens(this._, 0); else if (type === 'submit') $listens(this._, 1); }
    const once = !!(o && o.once), capture = o === true || !!(o && o.capture);
    let all = listeners.get(this); if (!all) listeners.set(this, all = {});
    const list = all[type] || (all[type] = []);
    if (!list.some(l => l.call === call && l.capture === capture)) list.push({ call, once, capture });
    if (o && o.signal && o.signal.addEventListener) o.signal.addEventListener('abort', () => this.removeEventListener(type, call, o));
  }
  removeEventListener(type, call, o) {
    const all = listeners.get(this), capture = o === true || !!(o && o.capture);
    if (all && all[type]) all[type] = all[type].filter(l => l.call !== call || l.capture !== capture);
  }
  dispatchEvent(e) {
    e.target = this; e._stop = 0;
    const path = [this];
    for (let n = this.parentNode; n; n = n.parentNode) path.push(n);
    if (this !== G && this instanceof Node && e.type !== 'load') path.push(G);
    const run = (n, capture) => {
      e.currentTarget = n;
      const all = listeners.get(n), list = all && all[e.type] ? all[e.type].slice() : [];
      if (!capture) { const own = n['on' + e.type] || inline(n, e.type); if (typeof own === 'function') list.push({ call: own, capture: false }); }
      for (const l of list) {
        if (l.capture !== capture && n !== this) continue;
        if (n === this && capture !== l.capture) continue;
        if (l.once) n.removeEventListener(e.type, l.call, l.capture);
        try { const r = typeof l.call === 'function' ? l.call.call(n, e) : l.call.handleEvent(e); if (r === false && l.call === n['on' + e.type]) e.preventDefault(); } catch (x) { report(x); }
        if (e._stop === 2) return;
      }
    };
    for (let i = path.length - 1; i >= 0 && !e._stop; i--) run(path[i], true);
    for (let i = 0; i < (e.bubbles ? path.length : 1) && !e._stop; i++) run(path[i], false);
    e.currentTarget = null;
    return !e.defaultPrevented;
  }
}
// What is written in an attribute like onclick
const inline = (n, type) => { const code = n instanceof Element && n.getAttribute('on' + type); if (!code) return null; try { return new Function('event', code); } catch (x) { report(x); return null; } };
const report = x => { $log('error', x && x.stack ? String(x) + ' ' + x.stack : String(x)); };

const wrap = id => {
  if (id < 0) return null;
  let n = wraps.get(id);
  if (n) return n;
  const tag = $tag(id);
  const kind = tag === '#text' ? Text : tag === '#document' ? HTMLDocument : tag === '#fragment' ? DocumentFragment : tag === '#comment' ? Comment : kinds[tag] || (tag.includes('-') ? HTMLElement : /^(svg|path|g|use|circle|rect)$/.test(tag) ? SVGElement : HTMLElement);
  n = Object.create(kind.prototype); n._ = id; wraps.set(id, n);
  return n;
};
const list = ids => { const a = ids.map(wrap); a.item = i => a[i] || null; return a; };
const named = a => { for (const n of a) { const k = n.id || n.getAttribute('name'); if (k && !(k in a)) a[k] = n; } a.namedItem = k => a[k] || null; return a; };
const asNode = n => n instanceof Node ? n : wrap($text(String(n)));
class Node extends EventTarget {
  get nodeType() { const t = $tag(this._); return t === '#text' ? 3 : t === '#document' ? 9 : t === '#fragment' ? 11 : t === '#comment' ? 8 : 1; }
  get nodeName() { const t = $tag(this._); return t[0] === '#' ? t : t.toUpperCase(); }
  get nodeValue() { return this.nodeType === 3 || this.nodeType === 8 ? $data(this._) : null; } set nodeValue(v) { if (this.nodeType !== 1) $setData(this._, String(v)); }
  get parentNode() { return wrap($parent(this._)); }
  get parentElement() { const p = this.parentNode; return p && p.nodeType === 1 ? p : null; }
  get childNodes() { return list($kids(this._)); }
  get firstChild() { const k = $kids(this._); return k.length ? wrap(k[0]) : null; }
  get lastChild() { const k = $kids(this._); return k.length ? wrap(k[k.length - 1]) : null; }
  get nextSibling() { return wrap($beside(this._, 1)); }
  get previousSibling() { return wrap($beside(this._, -1)); }
  get ownerDocument() { return document; }
  get isConnected() { return $connected(this._); }
  getRootNode() { let n = this; while (n.parentNode) n = n.parentNode; return n; }
  get baseURI() { return document.baseURI; }
  hasChildNodes() { return $kids(this._).length > 0; }
  get textContent() { return this.nodeType === 9 ? null : $content(this._); }
  set textContent(v) { if (this.nodeType === 3 || this.nodeType === 8) $setData(this._, String(v)); else { $clear(this._); if (v !== null && v !== undefined && String(v) !== '') $insert(this._, $text(String(v)), -1); } }
  insertBefore(n, before) {
    if (!(n instanceof Node)) throw new TypeError('not a node');
    if (n.contains(this)) throw new DOMException('A node cannot be inside of itself', 'HierarchyRequestError');
    const at = before ? before._ : -1;
    if (n.nodeType === 11) { for (const k of n.childNodes) { $insert(this._, k._, at); attached(k); } } else { $insert(this._, n._, at); attached(n); }
    return n;
  }
  appendChild(n) { return this.insertBefore(n, null); }
  removeChild(n) { if (!n || n.parentNode !== this) throw new DOMException('Not a child of this node', 'NotFoundError'); const was = n.isConnected; $remove(n._); if (was) detached(n); return n; }
  replaceChild(n, old) { this.insertBefore(n, old); this.removeChild(old); return old; }
  cloneNode(deep) { return wrap($clone(this._, !!deep)); }
  contains(n) { for (; n; n = n.parentNode) if (n === this) return true; return false; }
  isSameNode(n) { return n === this; }
  isEqualNode(n) { return !!n && $outer(this._) === $outer(n._); }
  compareDocumentPosition(n) { return n === this ? 0 : this.contains(n) ? 20 : n.contains(this) ? 10 : $order(this._, n._) ? 4 : 2; }
  normalize() {}
  remove() { const p = this.parentNode; if (p) p.removeChild(this); }
  before(...a) { const p = this.parentNode; if (p) for (const n of a) p.insertBefore(asNode(n), this); }
  after(...a) { const p = this.parentNode, next = this.nextSibling; if (p) for (const n of a) p.insertBefore(asNode(n), next); }
  replaceWith(...a) { const p = this.parentNode; if (p) { for (const n of a) p.insertBefore(asNode(n), this); if (!a.includes(this)) this.remove(); } }
}
Object.assign(Node, { ELEMENT_NODE: 1, TEXT_NODE: 3, COMMENT_NODE: 8, DOCUMENT_NODE: 9, DOCUMENT_FRAGMENT_NODE: 11 });
Object.assign(Node.prototype, { ELEMENT_NODE: 1, TEXT_NODE: 3, COMMENT_NODE: 8, DOCUMENT_NODE: 9, DOCUMENT_FRAGMENT_NODE: 11 });
const query = (n, q, all) => { const r = $find(n._, String(q), all); if (r === null) throw new DOMException("'" + q + "' is not a valid selector", 'SyntaxError'); return r; };
class ParentNode extends Node {
  querySelector(q) { const r = query(this, q, false); return r.length ? wrap(r[0]) : null; }
  querySelectorAll(q) { return list(query(this, q, true)); }
  getElementsByTagName(t) { return named(list($find(this._, t === '*' ? '*' : CSS.escape(t), true) || [])); }
  getElementsByTagNameNS(n, t) { return this.getElementsByTagName(t); }
  getElementsByClassName(c) { return named(list($find(this._, String(c).trim().split(/\s+/).map(c => '.' + CSS.escape(c)).join(''), true) || [])); }
  get children() { return named(list($kids(this._).filter(k => $tag(k)[0] !== '#'))); }
  get childElementCount() { return this.children.length; }
  get firstElementChild() { return this.children[0] || null; }
  get lastElementChild() { const c = this.children; return c[c.length - 1] || null; }
  append(...a) { for (const n of a) this.appendChild(asNode(n)); }
  prepend(...a) { const f = this.firstChild; for (const n of a) this.insertBefore(asNode(n), f); }
  replaceChildren(...a) { $clear(this._); this.append(...a); }
}
class CharacterData extends Node {
  get data() { return $data(this._); } set data(v) { $setData(this._, String(v)); }
  get length() { return this.data.length; }
  appendData(v) { this.data += v; }
  get nextElementSibling() { let n = this.nextSibling; while (n && n.nodeType !== 1) n = n.nextSibling; return n; }
}
class Text extends CharacterData { constructor(v = '') { super(); return wrap($text(String(v))); } splitText(i) { const d = this.data, n = wrap($text(d.slice(i))); this.data = d.slice(0, i); if (this.parentNode) this.parentNode.insertBefore(n, this.nextSibling); return n; } get wholeText() { return this.data; } }
class Comment extends CharacterData {}
class DocumentFragment extends ParentNode { constructor() { super(); return wrap($create('#fragment')); } getElementById(id) { return this.querySelector('#' + CSS.escape(id)); } }
class ShadowRoot extends DocumentFragment {}

class DOMTokenList {
  constructor(n, a) { hide(this, { _n: n, _a: a }); }
  get _l() { return (this._n.getAttribute(this._a) || '').split(/\s+/).filter(Boolean); }
  _s(l) { this._n.setAttribute(this._a, l.join(' ')); }
  get length() { return this._l.length; } get value() { return this._n.getAttribute(this._a) || ''; } set value(v) { this._n.setAttribute(this._a, v); }
  item(i) { return this._l[i] || null; } contains(c) { return this._l.includes(String(c)); }
  add(...c) { const l = this._l; for (const x of c) if (!l.includes(String(x))) l.push(String(x)); this._s(l); }
  remove(...c) { c = c.map(String); const l = this._l; if (l.some(x => c.includes(x))) this._s(l.filter(x => !c.includes(x))); }
  toggle(c, force) { const has = this.contains(c), want = force === undefined ? !has : !!force; if (want && !has) this.add(c); else if (!want && has) this.remove(c); return want; }
  replace(a, b) { const has = this.contains(a); if (has) { this.remove(a); this.add(b); } return has; }
  supports() { return true; } forEach(f, t) { this._l.forEach(f, t); } toString() { return this.value; } [Symbol.iterator]() { return this._l[Symbol.iterator](); }
}
const dashed = k => k === 'cssFloat' ? 'float' : k.replace(/[A-Z]/g, c => '-' + c.toLowerCase());
const readStyle = s => { const m = new Map(); for (const d of $declarations(s || '')) m.set(d[0], d); return m; };
class CSSStyleDeclaration {
  constructor(n) { hide(this, { _n: n }); }
  get cssText() { return (this._n && this._n.getAttribute('style')) || ''; } set cssText(v) { if (this._n) this._n.setAttribute('style', v); }
  get length() { return readStyle(this.cssText).size; }
  getPropertyValue(k) { const d = readStyle(this.cssText).get(k); return d ? d[1] : ''; }
  getPropertyPriority(k) { const d = readStyle(this.cssText).get(k); return d && d[2] ? 'important' : ''; }
  setProperty(k, v, p) { const m = readStyle(this.cssText); if (v === null || v === undefined || v === '') m.delete(k); else m.set(k, [k, String(v), p === 'important']); this.cssText = [...m.values()].map(d => d[0] + ': ' + d[1] + (d[2] ? ' !important' : '') + ';').join(' '); }
  removeProperty(k) { const v = this.getPropertyValue(k); this.setProperty(k, ''); return v; }
}
const styleOf = n => new Proxy(new CSSStyleDeclaration(n), {
  get(t, k) { return typeof k !== 'string' || k in t ? Reflect.get(t, k, t) : t.getPropertyValue(dashed(k)); },
  set(t, k, v) { if (k === 'cssText') t.cssText = v; else t.setProperty(dashed(String(k)), v); return true; },
  has() { return true; },
});
const dataOf = n => new Proxy({}, {
  get(t, k) { if (typeof k !== 'string') return undefined; const v = n.getAttribute('data-' + dashed(k)); return v === null ? undefined : v; },
  set(t, k, v) { n.setAttribute('data-' + dashed(String(k)), v); return true; },
  has(t, k) { return n.hasAttribute('data-' + dashed(String(k))); },
  deleteProperty(t, k) { n.removeAttribute('data-' + dashed(String(k))); return true; },
  ownKeys() { return n.getAttributeNames().filter(a => a.startsWith('data-')).map(a => a.slice(5).replace(/-([a-z])/g, (_, c) => c.toUpperCase())); },
  getOwnPropertyDescriptor(t, k) { return { value: this.get(t, k), enumerable: true, configurable: true, writable: true }; },
});
const box = () => ({ x: 0, y: 0, top: 0, left: 0, right: 0, bottom: 0, width: 0, height: 0, toJSON() { return this; } });
class Element extends ParentNode {
  get tagName() { return this.nodeName; } get localName() { return $tag(this._); } get namespaceURI() { return 'http://www.w3.org/1999/xhtml'; } get prefix() { return null; }
  getAttribute(k) { return $attr(this._, String(k).toLowerCase()); }
  hasAttribute(k) { return $attr(this._, String(k).toLowerCase()) !== null; }
  setAttribute(k, v) { k = String(k).toLowerCase(); const old = this.getAttribute(k); $setAttr(this._, k, String(v)); changed(this, k, old, String(v)); }
  removeAttribute(k) { k = String(k).toLowerCase(); const old = this.getAttribute(k); $delAttr(this._, k); if (old !== null) changed(this, k, old, null); }
  toggleAttribute(k, f) { const has = this.hasAttribute(k), want = f === undefined ? !has : !!f; if (want && !has) this.setAttribute(k, ''); else if (!want && has) this.removeAttribute(k); return want; }
  getAttributeNS(n, k) { return this.getAttribute(k); } setAttributeNS(n, k, v) { this.setAttribute(k, v); } removeAttributeNS(n, k) { this.removeAttribute(k); } hasAttributeNS(n, k) { return this.hasAttribute(k); }
  getAttributeNames() { return $attrs(this._); } hasAttributes() { return $attrs(this._).length > 0; }
  get attributes() { const a = $attrs(this._).map(name => ({ name, localName: name, value: this.getAttribute(name), specified: true, ownerElement: this })); a.getNamedItem = k => a.find(x => x.name === k) || null; a.item = i => a[i] || null; return a; }
  getAttributeNode(k) { return this.attributes.getNamedItem(k); }
  get id() { return this.getAttribute('id') || ''; } set id(v) { this.setAttribute('id', v); }
  get className() { return this.getAttribute('class') || ''; } set className(v) { this.setAttribute('class', v); }
  get classList() { return new DOMTokenList(this, 'class'); } set classList(v) { this.className = v; }
  get part() { return new DOMTokenList(this, 'part'); }
  get slot() { return this.getAttribute('slot') || ''; } set slot(v) { this.setAttribute('slot', v); }
  get innerHTML() { return $inner(this._); }
  set innerHTML(v) { $setInner(this._, v === null ? '' : String(v)); for (const k of this.childNodes) upgradeAll(k); }
  get outerHTML() { return $outer(this._); }
  set outerHTML(v) { const t = document.createElement('div'); t.innerHTML = v; this.replaceWith(...t.childNodes); }
  insertAdjacentHTML(where, html) { const t = document.createElement(this.localName === 'table' || this.localName === 'tbody' || this.localName === 'tr' ? this.localName : 'div'); t.innerHTML = html; this._adjacent(where, t.childNodes); }
  insertAdjacentElement(where, n) { this._adjacent(where, [n]); return n; } insertAdjacentText(where, s) { this._adjacent(where, [s]); }
  _adjacent(where, all) { switch (String(where).toLowerCase()) { case 'beforebegin': this.before(...all); break; case 'afterbegin': this.prepend(...all); break; case 'beforeend': this.append(...all); break; default: this.after(...all); } }
  matches(q) { const r = $matches(this._, String(q)); if (r === null) throw new DOMException("'" + q + "' is not a valid selector", 'SyntaxError'); return r; }
  webkitMatchesSelector(q) { return this.matches(q); }
  closest(q) { for (let n = this; n && n.nodeType === 1; n = n.parentNode) if (n.matches(q)) return n; return null; }
  get nextElementSibling() { let n = this.nextSibling; while (n && n.nodeType !== 1) n = n.nextSibling; return n; }
  get previousElementSibling() { let n = this.previousSibling; while (n && n.nodeType !== 1) n = n.previousSibling; return n; }
  getBoundingClientRect() { return box(); } getClientRects() { return [box()]; } checkVisibility() { return true; }
  scrollIntoView() {} scrollTo() {} scrollBy() {} scroll() {} setPointerCapture() {} releasePointerCapture() {} hasPointerCapture() { return false; } requestFullscreen() { return Promise.reject(new TypeError('not allowed')); }
  animate() { return { finished: Promise.resolve(), cancel() {}, finish() {}, play() {}, pause() {}, addEventListener() {}, onfinish: null }; } getAnimations() { return []; }
  attachShadow() { return this; } get shadowRoot() { return null; }
  get assignedSlot() { return null; }
}
for (const k of ['clientTop', 'clientLeft', 'scrollTop', 'scrollLeft', 'scrollWidth', 'scrollHeight', 'clientWidth', 'clientHeight']) Object.defineProperty(Element.prototype, k, { get() { return this === document.documentElement ? (k === 'clientWidth' ? innerWidth : k === 'clientHeight' ? innerHeight : 0) : 0; }, set() {}, configurable: true });
const reflect = (c, all) => { for (const [k, kind] of Object.entries(all)) { const a = kind.a || k.toLowerCase(), t = kind.t || kind; Object.defineProperty(c.prototype, k, {
  get() { const v = this.getAttribute(a); return t === 'bool' ? v !== null : t === 'number' ? (parseInt(v, 10) || 0) : t === 'url' ? (v === null ? '' : resolve(v)) : v === null ? (kind.d || '') : v; },
  set(v) { if (t === 'bool') this.toggleAttribute(a, !!v); else this.setAttribute(a, v); }, configurable: true, enumerable: true }); } };
class HTMLElement extends Element {
  constructor() { super(); if (upgrading) { const id = upgrading; upgrading = 0; const old = wraps.get(id); this._ = id; wraps.set(id, this); if (old && old !== this) { const l = listeners.get(old); if (l) listeners.set(this, l); } return; } const name = names.get(new.target); if (!name) throw new TypeError('Illegal constructor'); this._ = $create(name); wraps.set(this._, this); done.add(this); }
  get style() { return this._style || (hide(this, { _style: styleOf(this) }), this._style); } set style(v) { this.setAttribute('style', v); }
  get dataset() { return this._data || (hide(this, { _data: dataOf(this) }), this._data); }
  get innerText() { return this.textContent; } set innerText(v) { this.textContent = v; } get outerText() { return this.textContent; }
  get offsetParent() { if (this === document.body || this === document.documentElement || !this.isConnected) return null; for (let n = this.parentElement; n; n = n.parentElement) if (n === document.body || $computed(n._, 'position') !== 'static') return n; return null; }
  focus() { focused = this; this.dispatchEvent(new Event('focus')); } blur() { focused = null; this.dispatchEvent(new Event('blur')); }
  click() { press(this); }
  attachInternals() { return { setFormValue() {}, setValidity() {}, states: new Set(), form: null }; }
  showPopover() { this.setAttribute('data-popover-open', ''); } hidePopover() { this.removeAttribute('data-popover-open'); } togglePopover() { this.toggleAttribute('data-popover-open'); }
}
for (const k of ['offsetTop', 'offsetLeft', 'offsetWidth', 'offsetHeight']) Object.defineProperty(HTMLElement.prototype, k, { get() { return 0; }, configurable: true });
reflect(HTMLElement, { title: 'text', lang: 'text', dir: 'text', hidden: 'bool', tabIndex: 'number', accessKey: 'text', role: 'text', draggable: 'bool', inert: 'bool', nonce: 'text', ariaLabel: { a: 'aria-label', t: 'text' }, ariaHidden: { a: 'aria-hidden', t: 'text' }, ariaExpanded: { a: 'aria-expanded', t: 'text' } });
class SVGElement extends HTMLElement { constructor() { super(); } get className() { return { baseVal: this.getAttribute('class') || '', animVal: this.getAttribute('class') || '' }; } getBBox() { return box(); } getComputedTextLength() { return 0; } get ownerSVGElement() { return this.closest('svg'); } }
const kinds = {};
const kind = (tags, name, all = {}, more) => { const c = { [name]: class extends HTMLElement {} }[name]; reflect(c, all); if (more) Object.defineProperties(c.prototype, Object.getOwnPropertyDescriptors(more)); for (const t of tags.split(' ')) kinds[t] = c; G[name] = c; return c; };
const linkParts = {}; for (const k of ['protocol', 'host', 'hostname', 'port', 'pathname', 'search', 'hash', 'origin']) Object.defineProperty(linkParts, k, { get() { try { return new URL(this.href)[k]; } catch { return ''; } }, configurable: true, enumerable: true });
linkParts.toString = function () { return this.href; };
kind('a area', 'HTMLAnchorElement', { href: 'url', target: 'text', rel: 'text', download: 'text', type: 'text', hreflang: 'text' }, linkParts);
kind('img', 'HTMLImageElement', { src: 'url', srcset: 'text', sizes: 'text', alt: 'text', width: 'number', height: 'number', loading: 'text', decoding: 'text', crossOrigin: 'text' }, { get complete() { return true; }, get naturalWidth() { return this.width || 1; }, get naturalHeight() { return this.height || 1; }, get currentSrc() { return this.src; }, decode() { return Promise.resolve(); } });
kind('script', 'HTMLScriptElement', { src: 'url', type: 'text', async: 'bool', defer: 'bool', crossOrigin: 'text', noModule: 'bool', integrity: 'text' }, { get text() { return this.textContent; }, set text(v) { this.textContent = v; } });
HTMLScriptElement.supports = t => t === 'classic';
kind('link', 'HTMLLinkElement', { href: 'url', rel: 'text', type: 'text', media: 'text', as: 'text', disabled: 'bool', crossOrigin: 'text' }, { get relList() { return new DOMTokenList(this, 'rel'); }, get sheet() { return null; } });
kind('style', 'HTMLStyleElement', { media: 'text', type: 'text' }, { get sheet() { const n = this; return { cssRules: [], insertRule(r) { n.appendChild(document.createTextNode(r)); return 0; }, deleteRule() {} }; } });
kind('meta', 'HTMLMetaElement', { name: 'text', content: 'text', httpEquiv: { a: 'http-equiv', t: 'text' } });
const field = {
  get value() { if (this._value !== undefined) return this._value; if (this.localName === 'textarea') return this.textContent; if (this.localName === 'select') { const o = this.selectedOptions[0]; return o ? o.value : ''; } return this.getAttribute('value') || (/^(checkbox|radio)$/.test(this.type) ? 'on' : ''); },
  set value(v) { v = v === null ? '' : String(v); if (this.localName === 'select') { for (const o of this.options) o.toggleAttribute('selected', o.value === v); return; } hide(this, { _value: v }); if (this.localName === 'textarea') this.textContent = v; else this.setAttribute('value', v); },
  get defaultValue() { return this.getAttribute('value') || ''; }, set defaultValue(v) { this.setAttribute('value', v); },
  get form() { return this.closest('form'); }, get labels() { return this.id ? document.querySelectorAll('label[for="' + this.id + '"]') : list([]); },
  get validity() { return { valid: true }; }, get willValidate() { return true; }, get validationMessage() { return ''; }, checkValidity() { return true; }, reportValidity() { return true; }, setCustomValidity() {}, select() {}, setSelectionRange() {}, get selectionStart() { return this.value.length; }, get selectionEnd() { return this.value.length; }, get files() { return []; },
};
kind('input', 'HTMLInputElement', { type: { a: 'type', t: 'text', d: 'text' }, name: 'text', placeholder: 'text', checked: 'bool', disabled: 'bool', required: 'bool', readOnly: 'bool', min: 'text', max: 'text', step: 'text', pattern: 'text', autocomplete: 'text', maxLength: 'number', multiple: 'bool', autofocus: 'bool', src: 'url', alt: 'text', indeterminate: { a: 'data-indeterminate', t: 'bool' } }, field);
kind('textarea', 'HTMLTextAreaElement', { name: 'text', placeholder: 'text', disabled: 'bool', required: 'bool', readOnly: 'bool', rows: 'number', cols: 'number', maxLength: 'number' }, { ...Object.create(null), __proto__: null });
Object.defineProperties(HTMLTextAreaElement.prototype, Object.getOwnPropertyDescriptors(field));
kind('select', 'HTMLSelectElement', { name: 'text', disabled: 'bool', required: 'bool', multiple: 'bool', size: 'number' }, Object.create(null));
Object.defineProperties(HTMLSelectElement.prototype, Object.getOwnPropertyDescriptors(field));
Object.defineProperties(HTMLSelectElement.prototype, Object.getOwnPropertyDescriptors({
  get options() { return this.querySelectorAll('option'); }, get length() { return this.options.length; },
  get selectedIndex() { const o = this.options, i = o.findIndex(x => x.hasAttribute('selected')); return i < 0 && o.length ? 0 : i; }, set selectedIndex(i) { this.options.forEach((o, k) => o.toggleAttribute('selected', k === i)); },
  get selectedOptions() { const o = this.options[this.selectedIndex]; return list(o ? [o._] : []); }, add(o, b) { this.insertBefore(o, b || null); }, get type() { return 'select-one'; } }));
kind('option', 'HTMLOptionElement', { disabled: 'bool', label: 'text', defaultSelected: { a: 'selected', t: 'bool' } }, { get value() { const v = this.getAttribute('value'); return v === null ? this.text : v; }, set value(v) { this.setAttribute('value', v); }, get text() { return this.textContent.trim().replace(/\s+/g, ' '); }, set text(v) { this.textContent = v; }, get selected() { return this.hasAttribute('selected'); }, set selected(v) { this.toggleAttribute('selected', !!v); }, get index() { const s = this.closest('select'); return s ? s.options.indexOf(this) : 0; } });
kind('button', 'HTMLButtonElement', { type: { a: 'type', t: 'text', d: 'submit' }, name: 'text', value: 'text', disabled: 'bool' }, { get form() { return this.closest('form'); } });
kind('form', 'HTMLFormElement', { action: 'url', method: { a: 'method', t: 'text', d: 'get' }, name: 'text', target: 'text', enctype: 'text', noValidate: 'bool' }, { get elements() { return named(this.querySelectorAll('input,select,textarea,button')); }, get length() { return this.elements.length; }, submit() { leave(this, null); }, requestSubmit() { send(this, null); }, reset() {}, checkValidity() { return true; }, reportValidity() { return true; } });
kind('label', 'HTMLLabelElement', { htmlFor: { a: 'for', t: 'text' } }, { get control() { return this.htmlFor ? document.getElementById(this.htmlFor) : this.querySelector('input,select,textarea,button'); } });
kind('iframe', 'HTMLIFrameElement', { src: 'url', name: 'text', width: 'text', height: 'text', allow: 'text', sandbox: 'text' }, { get contentWindow() { return null; }, get contentDocument() { return null; } });
kind('template', 'HTMLTemplateElement', {}, { get content() { if (!this._content) { const f = document.createDocumentFragment(); $setInner(f._, $data(this._)); hide(this, { _content: f }); } return this._content; }, get innerHTML() { return $data(this._); }, set innerHTML(v) { $setData(this._, String(v)); hide(this, { _content: undefined }); } });
kind('canvas', 'HTMLCanvasElement', { width: 'number', height: 'number' }, { getContext() { return null; }, toDataURL() { return 'data:,'; } });
const media = { play() { return Promise.reject(new DOMException('No sound', 'NotSupportedError')); }, pause() {}, load() {}, canPlayType() { return ''; }, get paused() { return true; }, get duration() { return NaN; }, currentTime: 0, volume: 1, get readyState() { return 0; } };
kind('video', 'HTMLVideoElement', { src: 'url', poster: 'url', autoplay: 'bool', loop: 'bool', controls: 'bool', muted: 'bool', preload: 'text' }, media); kind('audio', 'HTMLAudioElement', { src: 'url', autoplay: 'bool', loop: 'bool', controls: 'bool', muted: 'bool' }, media);
G.HTMLMediaElement = class HTMLMediaElement extends HTMLElement {};
kind('details', 'HTMLDetailsElement', { open: 'bool' }); kind('dialog', 'HTMLDialogElement', { open: 'bool' }, { show() { this.open = true; }, showModal() { this.open = true; }, close() { this.open = false; this.dispatchEvent(new Event('close')); } });
kind('slot', 'HTMLSlotElement', { name: 'text' }, { assignedNodes() { return list([]); }, assignedElements() { return list([]); } });
for (const [t, n] of [['div', 'Div'], ['span', 'Span'], ['p', 'Paragraph'], ['ul', 'UList'], ['ol', 'OList'], ['li', 'LI'], ['table', 'Table'], ['tr', 'TableRow'], ['td th', 'TableCell'], ['tbody thead tfoot', 'TableSection'], ['h1 h2 h3 h4 h5 h6', 'Heading'], ['body', 'Body'], ['head', 'Head'], ['html', 'Html'], ['br', 'BR'], ['hr', 'HR'], ['pre', 'Pre'], ['title', 'Title'], ['picture', 'Picture'], ['source', 'Source'], ['fieldset', 'FieldSet'], ['optgroup', 'OptGroup'], ['progress', 'Progress'], ['object', 'Object'], ['base', 'Base']]) kind(t, 'HTML' + n + 'Element', n === 'Title' ? {} : n === 'Base' ? { href: 'url' } : n === 'Source' ? { src: 'url', srcset: 'text', type: 'text', media: 'text' } : {}, n === 'Title' ? { get text() { return this.textContent; }, set text(v) { this.textContent = v; } } : undefined);
G.HTMLUnknownElement = class HTMLUnknownElement extends HTMLElement {};
for (const k of 'click dblclick change input submit load error focus blur keydown keyup keypress mouseover mouseout mouseenter mouseleave mousedown mouseup scroll resize touchstart touchend pointerdown pointerup toggle'.split(' ')) Object.defineProperty(HTMLElement.prototype, 'on' + k, {
  get() { const own = this['_on' + k]; if (own !== undefined) return own; const v = this.getAttribute('on' + k); if (!v) return null; let f = null; try { f = new Function('event', v); } catch (x) { report(x); } hide(this, { ['_on' + k]: f }); return f; },
  set(f) { hide(this, { ['_on' + k]: typeof f === 'function' ? f : null }); }, configurable: true });

const defined = new Map(), names = new Map(), done = new WeakSet(), waiting = new Map();
const upgrade = n => {
  const c = defined.get(n.localName);
  if (!c || done.has(n)) return n;
  upgrading = n._; let made;
  try { made = new c(); } catch (x) { upgrading = 0; done.add(n); report(x); return n; }
  upgrading = 0; done.add(made); done.add(n);
  try { for (const k of c.observedAttributes || []) { const v = made.getAttribute(k); if (v !== null && made.attributeChangedCallback) made.attributeChangedCallback(k, null, v, null); } } catch (x) { report(x); }
  return made;
};
const connect = n => { n = upgrade(n); if (typeof n.connectedCallback === 'function' && n.isConnected && done.has(n)) try { n.connectedCallback(); } catch (x) { report(x); } };
const upgradeAll = n => { if (n.nodeType !== 1) return; if (defined.size) { if (defined.has(n.localName)) connect(n); for (const [name] of defined) for (const k of $find(n._, name, true) || []) connect(wrap(k)); } };
const attached = n => {
  if (n.nodeType !== 1 || !n.isConnected) return;
  upgradeAll(n);
  const scripts = n.localName === 'script' ? [n] : n.querySelectorAll('script');
  for (const s of scripts) $script(s._);
  if (n.localName === 'link' || n.localName === 'img') setTimeout(() => n.dispatchEvent(new Event('load')), 1);
};
const detached = n => { if (n.nodeType === 1 && defined.size) for (const k of [n, ...n.querySelectorAll('*')]) if (typeof k.disconnectedCallback === 'function') try { k.disconnectedCallback(); } catch (x) { report(x); } };
const changed = (n, k, old, v) => { if (!done.has(n) || typeof n.attributeChangedCallback !== 'function') return; const c = defined.get(n.localName); if (c && (c.observedAttributes || []).includes(k)) try { n.attributeChangedCallback(k, old, v, null); } catch (x) { report(x); } };
G.customElements = { define(name, c, o) { if (o && o.extends) return; if (defined.has(name)) throw new DOMException(name + ' is already defined', 'NotSupportedError'); defined.set(name, c); names.set(c, name); for (const k of $find(document._, name, true) || []) connect(wrap(k)); const w = waiting.get(name); if (w) w.done(c); }, get(n) { return defined.get(n); }, getName(c) { return names.get(c) || null; }, upgrade: upgradeAll, whenDefined(n) { if (defined.has(n)) return Promise.resolve(defined.get(n)); let w = waiting.get(n); if (!w) { w = {}; w.promise = new Promise(r => { w.done = r; }); waiting.set(n, w); } return w.promise; } };

let focused = null, ready = 'loading', jar = '';
class Document extends ParentNode {
  get documentElement() { return this.children[0] || null; } get head() { return this.querySelector('head'); } get body() { return this.querySelector('body'); }
  get title() { const t = this.querySelector('title'); return t ? t.textContent.trim() : ''; } set title(v) { let t = this.querySelector('title'); if (!t && this.head) this.head.appendChild(t = this.createElement('title')); if (t) t.textContent = v; }
  get readyState() { return ready; } get activeElement() { return focused || this.body; } get defaultView() { return G; } get location() { return location; } set location(v) { location.href = v; }
  get URL() { return location.href; } get documentURI() { return location.href; } get baseURI() { const b = this.querySelector('base[href]'); return b ? $url(b.getAttribute('href'), $address())[0] || location.href : location.href; } get domain() { return location.hostname; } get referrer() { return ''; } get compatMode() { return 'CSS1Compat'; } get characterSet() { return 'UTF-8'; } get charset() { return 'UTF-8'; } get contentType() { return 'text/html'; } get visibilityState() { return 'visible'; } get hidden() { return false; } get cookie() { return jar; } set cookie(v) { const c = String(v).split(';')[0]; if (!c.includes('=')) return; const k = c.split('=')[0].trim(); jar = [...jar.split('; ').filter(x => x && x.split('=')[0] !== k), c.trim()].join('; '); }
  get scripts() { return this.querySelectorAll('script'); } get images() { return this.querySelectorAll('img'); } get links() { return this.querySelectorAll('a[href]'); } get forms() { return named(this.querySelectorAll('form')); } get styleSheets() { return []; } get currentScript() { return wrap($current()); } get scrollingElement() { return this.documentElement; } get fonts() { return { ready: Promise.resolve(), load() { return Promise.resolve([]); }, check() { return true; }, add() {}, addEventListener() {}, status: 'loaded', forEach() {} }; } get implementation() { return { createHTMLDocument(t) { return other('', t); }, createDocument() { return wrap($create('#document')); }, createDocumentType() { return doctype; }, hasFeature() { return true; } }; } get doctype() { return doctype; } get fullscreenElement() { return null; } get adoptedStyleSheets() { return []; } set adoptedStyleSheets(v) {}
  getElementById(id) { return this === document ? wrap($id(String(id))) : this.querySelector('#' + CSS.escape(String(id))); } getElementsByName(n) { return this.querySelectorAll('[name="' + n + '"]'); }
  createElement(t) { t = String(t).toLowerCase(); const c = defined.get(t); if (c) try { return new c(); } catch (x) { report(x); } return wrap($create(t)); }
  createElementNS(n, t) { return this.createElement(t); } createTextNode(s) { return wrap($text(String(s))); } createComment() { return wrap($create('#comment')); } createDocumentFragment() { return wrap($create('#fragment')); }
  createEvent(t) { return new (events[t] || (t === 'CustomEvent' ? CustomEvent : Event))(''); } createRange() { return { selectNodeContents() {}, selectNode() {}, setStart() {}, setEnd() {}, collapse() {}, getBoundingClientRect: box, getClientRects() { return []; }, createContextualFragment(h) { const f = document.createDocumentFragment(); $setInner(f._, h); return f; }, cloneRange() { return this; }, detach() {} }; }
  createTreeWalker(root, what = 0xffffffff, filter) { const all = []; const go = n => { for (const k of n.childNodes) { const t = k.nodeType, bit = 1 << (t - 1); const f = filter && (filter.acceptNode || filter); if ((what & bit) && (!f || f(k) === 1)) all.push(k); go(k); } }; go(root); let i = -1; return { root, currentNode: root, nextNode() { return i + 1 < all.length ? (this.currentNode = all[++i]) : null; }, previousNode() { return i > 0 ? (this.currentNode = all[--i]) : null; } }; }
  createNodeIterator(r, w, f) { return this.createTreeWalker(r, w, f); } importNode(n, d) { return n.cloneNode(d); } adoptNode(n) { n.remove(); return n; } hasFocus() { return true; } execCommand() { return false; } getSelection() { return G.getSelection(); } elementFromPoint() { return null; } elementsFromPoint() { return []; }
  write(...s) { const t = this.createElement('div'); t.innerHTML = s.join(''); const at = this.currentScript; if (at && at.parentNode) at.after(...t.childNodes); else if (this.body) this.body.append(...t.childNodes); } writeln(...s) { this.write(...s, '\n'); } open() { return this; } close() {} startViewTransition(f) { if (f) f(); return { finished: Promise.resolve(), ready: Promise.resolve(), updateCallbackDone: Promise.resolve() }; }
}
class HTMLDocument extends Document {}
class DocumentType extends Node { get nodeType() { return 10; } get nodeName() { return 'html'; } }
const doctype = Object.create(DocumentType.prototype); hide(doctype, { name: 'html', publicId: '', systemId: '', parentNode: null });
// A document next to the one of the page, with a root, a head and a body
const other = (html, title) => {
  const d = wrap($create('#document')), root = wrap($create('html')), head = wrap($create('head')), body = wrap($create('body')), f = wrap($create('#fragment'));
  d.appendChild(root); root.append(head, body); $setInner(f._, html);
  const had = f.querySelector('html');
  for (const n of [...(had || f).childNodes]) { const t = n.nodeName; if (t === 'HEAD') head.append(...n.childNodes); else if (t === 'BODY') { for (const k of n.getAttributeNames()) body.setAttribute(k, n.getAttribute(k)); body.append(...n.childNodes); } else body.append(n); }
  if (title !== undefined) { const t = wrap($create('title')); t.textContent = String(title); head.append(t); }
  return d;
};

const resolve = v => { const u = $url(String(v), document.baseURI); return u.length ? u[0] : String(v); };
class URLSearchParams {
  constructor(v = '') { hide(this, { _l: [], _u: null }); if (typeof v === 'string') { for (const p of v.replace(/^\?/, '').split('&')) if (p) { const i = p.indexOf('='), d = s => { try { return decodeURIComponent(s.replace(/\+/g, ' ')); } catch { return s; } }; this._l.push(i < 0 ? [d(p), ''] : [d(p.slice(0, i)), d(p.slice(i + 1))]); } } else if (v && v[Symbol.iterator]) for (const [a, b] of v) this._l.push([String(a), String(b)]); else if (v) for (const k of Object.keys(v)) this._l.push([k, String(v[k])]); }
  _c() { if (this._u) this._u.search = this.toString(); }
  get(k) { const e = this._l.find(e => e[0] === String(k)); return e ? e[1] : null; } getAll(k) { return this._l.filter(e => e[0] === String(k)).map(e => e[1]); } has(k) { return this._l.some(e => e[0] === String(k)); }
  set(k, v) { const i = this._l.findIndex(e => e[0] === String(k)); if (i < 0) this._l.push([String(k), String(v)]); else { this._l[i][1] = String(v); this._l = this._l.filter((e, j) => j <= i || e[0] !== String(k)); } this._c(); } append(k, v) { this._l.push([String(k), String(v)]); this._c(); } delete(k) { this._l = this._l.filter(e => e[0] !== String(k)); this._c(); } sort() { this._l.sort((a, b) => a[0] < b[0] ? -1 : 1); }
  get size() { return this._l.length; } keys() { return this._l.map(e => e[0])[Symbol.iterator](); } values() { return this._l.map(e => e[1])[Symbol.iterator](); } entries() { return this._l.map(e => [...e])[Symbol.iterator](); } [Symbol.iterator]() { return this.entries(); } forEach(f, t) { for (const [k, v] of this._l) f.call(t, v, k, this); }
  toString() { const e = s => encodeURIComponent(s).replace(/%20/g, '+').replace(/[!'()~]/g, c => '%' + c.charCodeAt(0).toString(16).toUpperCase()); return this._l.map(([k, v]) => e(k) + '=' + e(v)).join('&'); }
}
const parts = ['href', 'protocol', 'hostname', 'port', 'pathname', 'search', 'hash', 'origin', 'username', 'password'];
class URL {
  constructor(v, base) { const u = $url(String(v), base === undefined ? '' : String(base)); if (!u.length) throw new TypeError('Invalid URL: ' + v); hide(this, { _u: u, _q: null }); }
  get host() { return this._u[2] + (this._u[3] ? ':' + this._u[3] : ''); } set host(v) { this._set('host', v); }
  get searchParams() { if (!this._q) { const q = new URLSearchParams(this.search); q._u = this; this._q = q; } return this._q; }
  _set(k, v) { const u = $setUrl(this._u[0], k, String(v)); if (u.length) this._u = u; }
  toString() { return this._u[0]; } toJSON() { return this._u[0]; }
  static canParse(v, b) { return $url(String(v), b === undefined ? '' : String(b)).length > 0; } static parse(v, b) { try { return new URL(v, b); } catch { return null; } } static createObjectURL() { return 'blob:null'; } static revokeObjectURL() {}
}
parts.forEach((k, i) => Object.defineProperty(URL.prototype, k, { get() { return this._u[i]; }, set(v) { this._set(k, v); }, configurable: true, enumerable: true }));
const location = {}; parts.slice(0, 8).concat('host').forEach(k => Object.defineProperty(location, k, { get() { return new URL($address())[k]; }, set(v) { if (k === 'href') $go(resolve(v)); else if (k === 'hash') $setAddress($setUrl($address(), 'hash', String(v))[0]); }, enumerable: true }));
Object.assign(location, { assign(v) { $go(resolve(v)); }, replace(v) { $go(resolve(v)); }, reload() {}, toString() { return $address(); }, ancestorOrigins: [] });

let clock = 0, last = 0, limit = 5000; let timers = [];
const start = Date.now();
// What a click does besides its events
const leave = (form, by) => {
  const method = String(form.method || 'get').toLowerCase();
  if (method === 'dialog') return;
  const to = new URL(form.action || location.href), data = new URLSearchParams();
  for (const [k, v] of new FormData(form)) if (typeof v === 'string') { const e = form.elements.find(e => e.name === k && /^(submit|button|image|reset)$/.test(e.type)); if (!e || e === by) data.append(k, v); }
  if (method === 'post') return $post(to.href, data.toString());
  to.search = data.toString(); $go(to.href);
};
// Libraries can lay a property of their own over the one of an element, and only notice changes of the real one
const put = (n, key, value) => { let p = Object.getPrototypeOf(n), d; while (p && !(d = Object.getOwnPropertyDescriptor(p, key))) p = Object.getPrototypeOf(p); if (d && d.set) d.set.call(n, value); else n[key] = value; };
const send = (form, by) => { if (form.dispatchEvent(new events.SubmitEvent('submit', { bubbles: true, cancelable: true, submitter: by }))) leave(form, by); };
const press = n => {
  if (n.disabled) return;
  const input = n.localName === 'input' ? n.type : '', box = input === 'checkbox' || input === 'radio', before = box && n.checked;
  const group = input === 'radio' && n.name ? (n.form || document).querySelectorAll('input').filter(e => e.type === 'radio' && e.name === n.name) : [n], were = group.map(e => e.checked);
  if (box) { if (input === 'radio') for (const e of group) put(e, 'checked', e === n); else put(n, 'checked', !before); }
  if (!n.dispatchEvent(new events.MouseEvent('click', { bubbles: true, cancelable: true, composed: true, button: 0, detail: 1, clientX: 0, clientY: 0 }))) { if (box) group.forEach((e, i) => { e.checked = were[i]; }); return; }
  if (box && n.checked !== before) for (const t of ['input', 'change']) n.dispatchEvent(new Event(t, { bubbles: true }));
  const label = n.closest('label');
  if (label && !box && !/^(input|select|textarea|button|a)$/.test(n.localName)) { const c = label.control; if (c && c !== n) return press(c); }
  const button = n.closest('button') || (/^(submit|image)$/.test(input) ? n : null);
  if (button && button.form && !/^(button|reset)$/.test(button.type)) return send(button.form, button);
  const link = n.closest('a[href]');
  if (link && !link.getAttribute('href').startsWith('javascript:')) $go(link.href);
};
G.$click = (id, fields, enter) => {
  const n = wrap(id); limit = clock + 2000;
  for (const [field, value] of fields) {
    const f = wrap(field);
    if (f.value === value) continue;
    put(f, 'value', value);
    f.dispatchEvent(new events.InputEvent('input', { bubbles: true, inputType: 'insertText', data: value }));
    f.dispatchEvent(new Event('change', { bubbles: true }));
  }
  if (enter) {
    const key = t => n.dispatchEvent(new events.KeyboardEvent(t, { bubbles: true, cancelable: true, composed: true, key: 'Enter', code: 'Enter', keyCode: 13, which: 13 }));
    if (key('keydown') && key('keypress') && n.form) { const b = n.form.elements.find(e => /^(submit|image)$/.test(e.type)); if (b) press(b); else send(n.form, null); }
    key('keyup');
    return;
  }
  for (const [t, kind] of [['pointerdown', 'PointerEvent'], ['mousedown', 'MouseEvent'], ['pointerup', 'PointerEvent'], ['mouseup', 'MouseEvent']]) n.dispatchEvent(new events[kind](t, { bubbles: true, cancelable: true, composed: true, button: 0, isPrimary: true, pointerId: 1, pointerType: 'mouse' }));
  press(n);
};
// Elements that got their function without addEventListener
G.$marks = () => { for (const [id, n] of wraps) if (typeof n.onclick === 'function') $listens(id, 0); };
G.$tick = () => { if (!timers.length) return -1; let b = 0; for (let i = 1; i < timers.length; i++) if (timers[i].at < timers[b].at) b = i; const t = timers[b]; if (t.at > limit) return -1; clock = Math.max(clock, t.at); if (t.every === undefined) timers.splice(b, 1); else t.at = clock + Math.max(t.every, 10); try { if (typeof t.call === 'function') t.call(...t.args); else (0, eval)(String(t.call)); } catch (x) { report(x); } return clock; };
const later = (call, ms, args, every) => { const id = ++last; timers.push({ id, call, at: clock + Math.max(0, +ms || 0), every, args }); return id; };
const stop = id => { timers = timers.filter(t => t.id !== id); };
G.$ready = state => { ready = state; document.dispatchEvent(new Event('readystatechange')); if (state === 'interactive') document.dispatchEvent(new Event('DOMContentLoaded', { bubbles: true })); else { for (const i of document.images) i.dispatchEvent(new Event('load')); G.dispatchEvent(new Event('load')); if (typeof G.onload === 'function' && !(listeners.get(G) || {}).load) {} G.dispatchEvent(new events.PageTransitionEvent('pageshow', { persisted: false })); } };

const events = {}; for (const [n, b] of [['UIEvent'], ['MouseEvent', 'UIEvent'], ['PointerEvent', 'MouseEvent'], ['KeyboardEvent', 'UIEvent'], ['FocusEvent', 'UIEvent'], ['InputEvent', 'UIEvent'], ['TouchEvent', 'UIEvent'], ['WheelEvent', 'MouseEvent'], ['MessageEvent'], ['ErrorEvent'], ['StorageEvent'], ['PopStateEvent'], ['HashChangeEvent'], ['PageTransitionEvent'], ['ProgressEvent'], ['SubmitEvent'], ['AnimationEvent'], ['TransitionEvent'], ['ClipboardEvent'], ['DragEvent', 'MouseEvent'], ['PromiseRejectionEvent'], ['ToggleEvent']]) events[n] = more(n, b ? events[b] : Event);
class DOMException extends Error { constructor(m = '', n = 'Error') { super(m); Object.defineProperty(this, 'name', { value: n, configurable: true }); } get code() { return 0; } }
class Storage { constructor() { hide(this, { _m: new Map() }); } get length() { return this._m.size; } key(i) { return [...this._m.keys()][i] ?? null; } getItem(k) { return this._m.has(String(k)) ? this._m.get(String(k)) : null; } setItem(k, v) { this._m.set(String(k), String(v)); } removeItem(k) { this._m.delete(String(k)); } clear() { this._m.clear(); } }
const store = () => new Proxy(new Storage(), { get(t, k) { if (typeof k !== 'string' || k in t) { const v = Reflect.get(t, k, t); return typeof v === 'function' ? v.bind(t) : v; } const v = t.getItem(k); return v === null ? undefined : v; }, set(t, k, v) { t.setItem(k, v); return true; }, deleteProperty(t, k) { t.removeItem(k); return true; }, ownKeys(t) { return [...t._m.keys()]; }, getOwnPropertyDescriptor(t, k) { return t._m.has(k) ? { value: t._m.get(k), enumerable: true, configurable: true, writable: true } : undefined; } });
class AbortSignal extends EventTarget { constructor() { super(); this.aborted = false; this.reason = undefined; } throwIfAborted() { if (this.aborted) throw this.reason; } static timeout() { return new AbortSignal(); } static any() { return new AbortSignal(); } static abort(r) { const s = new AbortSignal(); s.aborted = true; s.reason = r; return s; } }
class AbortController { constructor() { this.signal = new AbortSignal(); } abort(r) { if (this.signal.aborted) return; this.signal.aborted = true; this.signal.reason = r || new DOMException('Aborted', 'AbortError'); this.signal.dispatchEvent(new Event('abort')); } }
class Headers { constructor(v) { hide(this, { _m: new Map() }); if (v instanceof Headers) for (const [k, x] of v) this.append(k, x); else if (v && v[Symbol.iterator]) for (const [k, x] of v) this.append(k, x); else if (v) for (const k of Object.keys(v)) this.append(k, v[k]); } append(k, v) { k = String(k).toLowerCase(); this._m.set(k, this._m.has(k) ? this._m.get(k) + ', ' + v : String(v)); } set(k, v) { this._m.set(String(k).toLowerCase(), String(v)); } get(k) { return this._m.get(String(k).toLowerCase()) ?? null; } has(k) { return this._m.has(String(k).toLowerCase()); } delete(k) { this._m.delete(String(k).toLowerCase()); } forEach(f) { this._m.forEach((v, k) => f(v, k, this)); } entries() { return this._m.entries(); } keys() { return this._m.keys(); } values() { return this._m.values(); } [Symbol.iterator]() { return this._m.entries(); } }
class Response { constructor(body = '', o = {}) { this.status = o.status ?? 200; this.statusText = o.statusText || ''; this.ok = this.status >= 200 && this.status < 300; this.headers = new Headers(o.headers); this.url = o.url || ''; this.type = 'basic'; this.redirected = false; this.bodyUsed = false; hide(this, { _b: String(body ?? '') }); } text() { this.bodyUsed = true; return Promise.resolve(this._b); } json() { this.bodyUsed = true; return Promise.resolve().then(() => JSON.parse(this._b)); } arrayBuffer() { return Promise.resolve(new TextEncoder().encode(this._b).buffer); } blob() { return Promise.resolve(new Blob([this._b])); } clone() { return new Response(this._b, this); } }
class Request { constructor(u, o = {}) { this.url = typeof u === 'string' || u instanceof URL ? resolve(u) : u.url; this.method = (o.method || u.method || 'GET').toUpperCase(); this.headers = new Headers(o.headers || u.headers); this.signal = o.signal || new AbortSignal(); this.credentials = 'same-origin'; } clone() { return new Request(this); } }
class Blob { constructor(p = [], o = {}) { hide(this, { _t: p.map(String).join('') }); this.size = this._t.length; this.type = o.type || ''; } text() { return Promise.resolve(this._t); } slice() { return this; } }
class FormData { constructor(f) { hide(this, { _l: [] }); if (f) for (const e of f.elements) if (e.name && !e.disabled && !(/^(checkbox|radio)$/.test(e.type) && !e.checked)) this.append(e.name, e.value); } append(k, v) { this._l.push([String(k), v]); } set(k, v) { this.delete(k); this.append(k, v); } get(k) { const e = this._l.find(e => e[0] === k); return e ? e[1] : null; } getAll(k) { return this._l.filter(e => e[0] === k).map(e => e[1]); } has(k) { return this._l.some(e => e[0] === k); } delete(k) { this._l = this._l.filter(e => e[0] !== k); } entries() { return this._l[Symbol.iterator](); } [Symbol.iterator]() { return this.entries(); } forEach(f) { for (const [k, v] of this._l) f(v, k, this); } }
class TextEncoder { get encoding() { return 'utf-8'; } encode(s = '') { const b = unescape(encodeURIComponent(String(s))); const a = new Uint8Array(b.length); for (let i = 0; i < b.length; i++) a[i] = b.charCodeAt(i); return a; } }
class TextDecoder { get encoding() { return 'utf-8'; } decode(a) { if (!a) return ''; const v = a instanceof ArrayBuffer ? new Uint8Array(a) : new Uint8Array(a.buffer, a.byteOffset, a.byteLength); let s = ''; for (const b of v) s += String.fromCharCode(b); try { return decodeURIComponent(escape(s)); } catch { return s; } } }
const get = (method, address) => { const u = resolve(address); const r = method === 'GET' ? $fetch(u) : null; return r === null ? null : { url: u, status: r[0], type: r[1], body: r[2] }; };
class XMLHttpRequest extends EventTarget {
  constructor() { super(); this.readyState = 0; this.status = 0; this.statusText = ''; this.responseText = ''; this.response = null; this.responseType = ''; this.responseURL = ''; this.withCredentials = false; this.timeout = 0; this.upload = new EventTarget(); hide(this, { _h: null }); }
  open(m, u) { hide(this, { _m: String(m).toUpperCase(), _a: u }); this.readyState = 1; } setRequestHeader() {} overrideMimeType() {} getResponseHeader(k) { return this._h ? this._h.get(k) : null; } getAllResponseHeaders() { return this._h ? [...this._h].map(e => e.join(': ')).join('\r\n') : ''; } abort() { hide(this, { _off: true }); }
  send() { setTimeout(() => { if (this._off) return; const r = get(this._m, this._a); this.readyState = 4; if (r) { this.status = r.status; this.responseText = r.body; this.responseURL = r.url; this._h = new Headers({ 'content-type': r.type }); try { this.response = this.responseType === 'json' ? JSON.parse(r.body) : r.body; } catch { this.response = null; } } this.dispatchEvent(new Event('readystatechange')); this.dispatchEvent(new events.ProgressEvent(r ? 'load' : 'error')); this.dispatchEvent(new events.ProgressEvent('loadend')); }, 1); }
}
Object.assign(XMLHttpRequest, { UNSENT: 0, OPENED: 1, HEADERS_RECEIVED: 2, LOADING: 3, DONE: 4 }); XMLHttpRequest.prototype.DONE = 4;
class Watch { constructor(f) { hide(this, { _f: f }); } observe() {} unobserve() {} disconnect() {} takeRecords() { return []; } }
class IntersectionObserver extends Watch { get root() { return null; } get rootMargin() { return '0px'; } get thresholds() { return [0]; } observe(n) { setTimeout(() => { try { this._f([{ target: n, isIntersecting: true, intersectionRatio: 1, boundingClientRect: box(), intersectionRect: box(), rootBounds: box(), time: clock }], this); } catch (x) { report(x); } }, 5); } }
class Storm extends EventTarget { constructor() { super(); this.readyState = 3; setTimeout(() => this.dispatchEvent(new Event('error')), 5); } send() {} close() {} postMessage() {} terminate() {} }
const matcher = q => ({ matches: $media(String(q)), media: String(q), onchange: null, addListener() {}, removeListener() {}, addEventListener() {}, removeEventListener() {}, dispatchEvent() { return true; } });
const log = {}; for (const k of ['log', 'info', 'warn', 'error', 'debug', 'trace', 'dir', 'table', 'assert']) log[k] = (...a) => { if (k === 'assert' && a[0]) return; $log(k, a.map(x => { try { return typeof x === 'object' && x !== null && !(x instanceof Error) ? JSON.stringify(x) : String(x); } catch { return String(x); } }).join(' ')); }; for (const k of ['group', 'groupEnd', 'groupCollapsed', 'time', 'timeEnd', 'timeLog', 'count', 'clear']) log[k] = () => {};
const CSS = { escape: s => String(s).replace(/[^a-zA-Z0-9_\u0080-\uffff-]/g, c => '\\' + c).replace(/^(-?)([0-9])/, (_, a, d) => a + '\\3' + d + ' '), supports: () => true };
const code = 'ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/';
hide(G, {
  window: G, self: G, top: G, parent: G, frames: G, opener: null, frameElement: null, length: 0, name: '', closed: false, origin: '', status: '',
  Event, CustomEvent, EventTarget, Node, Element, HTMLElement, SVGElement, Text, Comment, CharacterData, DocumentFragment, ShadowRoot, Document, HTMLDocument, DocumentType, DOMTokenList, CSSStyleDeclaration, DOMException, URL, URLSearchParams, Storage, AbortController, AbortSignal, Headers, Response, Request, Blob, File: Blob, FormData, TextEncoder, TextDecoder, XMLHttpRequest, IntersectionObserver, MutationObserver: Watch, ResizeObserver: Watch, PerformanceObserver: Watch, ReportingObserver: Watch, WebSocket: Storm, EventSource: Storm, Worker: Storm, BroadcastChannel: Storm, NodeList: Array, HTMLCollection: Array, NamedNodeMap: Array, ...events, CSS,
  NodeFilter: { SHOW_ALL: 0xffffffff, SHOW_ELEMENT: 1, SHOW_TEXT: 4, SHOW_COMMENT: 128, FILTER_ACCEPT: 1, FILTER_REJECT: 2, FILTER_SKIP: 3 }, Image: function (w, h) { const i = document.createElement('img'); if (w) i.width = w; if (h) i.height = h; return i; }, Option: function (t, v) { const o = document.createElement('option'); if (t !== undefined) o.text = t; if (v !== undefined) o.value = v; return o; }, Audio: function () { return document.createElement('audio'); }, MessageChannel: class { constructor() { const make = () => { const p = new EventTarget(); p.start = p.close = () => {}; return p; }; this.port1 = make(); this.port2 = make(); const tie = (a, b) => { a.postMessage = data => setTimeout(() => b.dispatchEvent(new events.MessageEvent('message', { data })), 0); }; tie(this.port1, this.port2); tie(this.port2, this.port1); } }, DOMParser: class { parseFromString(s, type) { if (!/xml/.test(type)) return other(String(s)); const d = wrap($create('#document')); $setInner(d._, String(s).replace(/^\s*<\?xml[^>]*>/, '')); return d; } }, XMLSerializer: class { serializeToString(n) { return $outer(n._); } }, CSSStyleSheet: class { constructor() { this.cssRules = []; } replaceSync() {} replace() { return Promise.resolve(this); } insertRule() { return 0; } deleteRule() {} },
  setTimeout: (f, ms, ...a) => later(f, ms, a), setInterval: (f, ms, ...a) => later(f, ms, a, +ms || 0), clearTimeout: stop, clearInterval: stop, setImmediate: (f, ...a) => later(f, 0, a), requestAnimationFrame: f => later(() => f(clock), 16, []), cancelAnimationFrame: stop, requestIdleCallback: f => later(() => f({ didTimeout: false, timeRemaining: () => 20 }), 20, []), cancelIdleCallback: stop, queueMicrotask: f => { Promise.resolve().then(f).catch(report); }, structuredClone: v => v === undefined ? undefined : JSON.parse(JSON.stringify(v)), reportError: report,
  navigator: { userAgent: $agent(), appName: 'Netscape', appVersion: '5.0', product: 'Gecko', vendor: '', platform: $agent().includes('Windows') ? 'Win32' : 'Linux x86_64', language: 'de-DE', languages: ['de-DE', 'de', 'en'], onLine: true, cookieEnabled: true, doNotTrack: '1', hardwareConcurrency: 4, maxTouchPoints: 0, webdriver: false, plugins: [], mimeTypes: [], sendBeacon: () => false, javaEnabled: () => false, clipboard: { writeText: () => Promise.reject(new DOMException('Not allowed', 'NotAllowedError')), readText: () => Promise.reject(new DOMException('Not allowed', 'NotAllowedError')) }, permissions: { query: () => Promise.resolve({ state: 'denied', addEventListener() {} }) }, storage: { estimate: () => Promise.resolve({ quota: 0, usage: 0 }) }, mediaDevices: undefined },
  history: { length: 1, state: null, scrollRestoration: 'auto', pushState(s, t, u) { this.state = s; if (u !== undefined && u !== null) $setAddress(resolve(u)); }, replaceState(s, t, u) { this.state = s; if (u !== undefined && u !== null) $setAddress(resolve(u)); }, back() {}, forward() {}, go() {} },
  screen: { width: 1920, height: 1080, availWidth: 1920, availHeight: 1040, colorDepth: 24, pixelDepth: 24, orientation: { type: 'landscape-primary', angle: 0, addEventListener() {} } }, innerWidth: $size(0), innerHeight: $size(1), outerWidth: $size(0), outerHeight: $size(1), devicePixelRatio: 1, scrollX: 0, scrollY: 0, pageXOffset: 0, pageYOffset: 0, screenX: 0, screenY: 0, visualViewport: Object.assign(new EventTarget(), { width: $size(0), height: $size(1), scale: 1, offsetTop: 0, offsetLeft: 0 }),
  performance: Object.assign(new EventTarget(), { now: () => clock + 0.1, timeOrigin: start, timing: { navigationStart: start, fetchStart: start, domLoading: start, responseStart: start }, navigation: { type: 0 }, mark: () => ({}), measure: () => ({ duration: 0 }), clearMarks() {}, clearMeasures() {}, getEntriesByType: () => [], getEntriesByName: () => [], getEntries: () => [] }),
  crypto: { getRandomValues(a) { if (a.byteLength > 65536) throw new RangeError('Too many random numbers'); new Uint8Array(a.buffer, a.byteOffset, a.byteLength).set($random(a.byteLength)); return a; }, randomUUID() { const b = $random(16); b[6] = b[6] & 15 | 64; b[8] = b[8] & 63 | 128; return b.map((v, i) => ([4, 6, 8, 10].includes(i) ? '-' : '') + v.toString(16).padStart(2, '0')).join(''); }, subtle: undefined }, localStorage: store(), sessionStorage: store(), console: log, matchMedia: matcher,
  getComputedStyle: n => new Proxy(new CSSStyleDeclaration(n), { get(t, k) { if (typeof k !== 'string') return undefined; if (k === 'getPropertyValue') return p => $computed(n._, p); if (k in t) return Reflect.get(t, k, t); return $computed(n._, dashed(k)); } }), getSelection: () => ({ rangeCount: 0, isCollapsed: true, type: 'None', anchorNode: null, removeAllRanges() {}, addRange() {}, getRangeAt() { return document.createRange(); }, toString: () => '' }),
  fetch: (u, o = {}) => new Promise((ok, no) => { const r = new Request(u, o); setTimeout(() => { if (r.signal.aborted) return no(r.signal.reason); const x = get(r.method, r.url); if (x) ok(new Response(x.body, { status: x.status, url: x.url, headers: { 'content-type': x.type } })); else no(new TypeError('NetworkError when attempting to fetch resource.')); }, 1); }),
  atob: s => { s = String(s).replace(/[\s=]/g, ''); let out = '', bits = 0, n = 0; for (const c of s) { const i = code.indexOf(c); if (i < 0) throw new DOMException('Not base64', 'InvalidCharacterError'); bits = bits << 6 | i; n += 6; if (n >= 8) { n -= 8; out += String.fromCharCode(bits >> n & 255); } } return out; }, btoa: s => { s = String(s); let out = ''; for (let i = 0; i < s.length; i += 3) { const a = s.charCodeAt(i), b = s.charCodeAt(i + 1), c = s.charCodeAt(i + 2); out += code[a >> 2] + code[(a & 3) << 4 | (b || 0) >> 4] + (i + 1 < s.length ? code[(b & 15) << 2 | (c || 0) >> 6] : '=') + (i + 2 < s.length ? code[c & 63] : '='); } return out; },
  alert() {}, confirm: () => false, prompt: () => null, open: () => null, close() {}, stop() {}, focus() {}, blur() {}, print() {}, postMessage(data) { later(() => G.dispatchEvent(new events.MessageEvent('message', { data, origin: location.origin, source: G })), 0, []); }, scrollTo() {}, scrollBy() {}, scroll() {}, moveTo() {}, resizeTo() {}, getMatchedCSSRules: () => null, trustedTypes: undefined, isSecureContext: true, crossOriginIsolated: false,
});
for (const k of ['addEventListener', 'removeEventListener', 'dispatchEvent']) hide(G, { [k]: function (...a) { return EventTarget.prototype[k].apply(G, a); } });
Object.defineProperty(G, 'location', { get: () => location, set: v => { location.href = v; }, configurable: true });
hide(G, { document: wrap(0) });
hide(G, { origin: location.origin });
// Elements with an id are variables too, as long as nothing else has the name
for (const n of document.querySelectorAll('[id]').slice(0, 3000)) { const id = n.id; if (id && !(id in G)) Object.defineProperty(G, id, { get: () => document.getElementById(id) || undefined, set(v) { Object.defineProperty(G, id, { value: v, writable: true, configurable: true, enumerable: true }); }, configurable: true }); }
})();
