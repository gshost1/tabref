(() => {
  const signal = __TABREF_INVALIDATION__;
  const key = Symbol.for('tabref.mirror.invalidation.v1');
  if (typeof globalThis[key] === 'function') {
    globalThis[key](signal);
    return;
  }
  const subscribers = new Set();
  const dispatch = EventTarget.prototype.dispatchEvent;
  const makeEvent = Event;
  const reflect = Reflect.apply;
  const emit = name => reflect(dispatch, document, [new makeEvent(name)]);
  const notify = () => { for (const name of subscribers) emit(name); };
  const restorers = [];

  function wrap(proto, name, property, changed = notify) {
    if (!proto) return;
    const original = Object.getOwnPropertyDescriptor(proto, name);
    const native = original?.[property];
    if (typeof native !== 'function' || !original.configurable) return;
    const wrapped = new Proxy(native, {
      apply(target, receiver, args) {
        const value = reflect(target, receiver, args);
        try { changed(receiver, value); } catch (_) {}
        return value;
      },
    });
    Object.defineProperty(proto, name, {...original, [property]: wrapped});
    restorers.push(() => {
      if (Object.getOwnPropertyDescriptor(proto, name)?.[property] === wrapped) {
        Object.defineProperty(proto, name, original);
      }
    });
  }
  function methods(proto, ...names) {
    for (const name of names) wrap(proto, name, 'value');
  }
  function setters(proto, ...names) {
    for (const name of names) wrap(proto, name, 'set');
  }

  setters(HTMLInputElement.prototype, 'value', 'valueAsNumber', 'valueAsDate', 'checked', 'indeterminate');
  setters(HTMLTextAreaElement.prototype, 'value');
  setters(HTMLSelectElement.prototype, 'value', 'selectedIndex');
  setters(HTMLOptionElement.prototype, 'selected');
  methods(HTMLInputElement.prototype, 'setRangeText', 'stepUp', 'stepDown', 'setCustomValidity');
  methods(HTMLTextAreaElement.prototype, 'setRangeText', 'setCustomValidity');
  methods(HTMLSelectElement.prototype, 'setCustomValidity');
  methods(HTMLFormElement.prototype, 'reset');
  methods(HTMLElement.prototype, 'focus', 'blur');
  if (globalThis.SVGElement) methods(SVGElement.prototype, 'focus', 'blur');
  methods(History.prototype, 'pushState', 'replaceState');
  methods(CustomElementRegistry.prototype, 'define', 'upgrade');
  methods(Element.prototype, 'attachShadow', 'animate');
  methods(Animation.prototype, 'play', 'reverse', 'pause', 'finish', 'cancel', 'updatePlaybackRate');
  setters(Animation.prototype, 'currentTime', 'startTime', 'effect', 'timeline', 'playbackRate');
  methods(AnimationEffect.prototype, 'updateTiming');
  methods(KeyframeEffect.prototype, 'setKeyframes');
  methods(CSSStyleSheet.prototype, 'insertRule', 'deleteRule', 'addRule', 'removeRule', 'replaceSync');
  wrap(CSSStyleSheet.prototype, 'replace', 'value', (_, value) => {
    Promise.prototype.then.call(value, notify, () => {});
  });
  methods(globalThis.CSSGroupingRule?.prototype, 'insertRule', 'deleteRule');
  setters(StyleSheet.prototype, 'disabled');
  setters(Document.prototype, 'adoptedStyleSheets');
  setters(ShadowRoot.prototype, 'adoptedStyleSheets');
  setters(MediaList.prototype, 'mediaText');
  methods(MediaList.prototype, 'appendMedium', 'deleteMedium');
  const stylesheet = declaration => { if (declaration.parentRule) notify(); };
  for (const prototype of [CSSStyleDeclaration.prototype, globalThis.CSSStyleProperties?.prototype]) {
    if (!prototype) continue;
    for (const name of Object.getOwnPropertyNames(prototype)) {
      wrap(prototype, name, 'set', stylesheet);
      if (name === 'setProperty' || name === 'removeProperty') {
        wrap(prototype, name, 'value', stylesheet);
      }
    }
  }

  function subscribe(name) {
    if (subscribers.has(name)) return;
    subscribers.add(name);
    const ready = () => emit(name);
    document.addEventListener(name + ':ready', ready, true);
    document.addEventListener(name + ':stop', () => {
      document.removeEventListener(name + ':ready', ready, true);
      subscribers.delete(name);
      if (subscribers.size) return;
      for (const restore of restorers.reverse()) restore();
      if (globalThis[key] === subscribe) delete globalThis[key];
    }, {once: true, capture: true});
    ready();
  }
  Object.defineProperty(globalThis, key, {value: subscribe, configurable: true});
  subscribe(signal);
})();
