(() => {
  const key = Symbol.for('tabref.mirror.v1');
  if (globalThis[key]) return;
  const binding = globalThis[__TABREF_BINDING_NAME__];
  const hiddenValue = __TABREF_HIDDEN_VALUE__;
  const doc = Array.from(crypto.getRandomValues(new Uint8Array(16)),
    byte => byte.toString(16).padStart(2, '0')).join('');
  const ids = new WeakMap([[document, 0]]);
  const nodes = new Map();
  const reclaimed = new FinalizationRegistry(id => { nodes.delete(id); roots.delete(id); });
  const observed = new WeakSet();
  const fresh = new Set();
  const roots = new Set();
  const late = new Map();
  const controls = new Map();
  const encoder = new TextEncoder();
  const maxRecords = 5_000;
  const nodeBudget = 20_000;
  const maxBytes = 1024 * 1024;
  const interval = 50;
  let nextId = 1;
  let seq = 0;
  let queue = [];
  let overflow = false;
  let last = -Infinity;
  let timer;
  let layout = 0;
  let lastUrl = location.href;

  function layoutChanged() { layout++; }
  function sheetLoaded(event) {
    if (event.target?.localName === 'link') layoutChanged();
  }

  function environment() {
    const media = [];
    const read = rules => {
      for (const rule of rules) {
        if (rule instanceof CSSMediaRule) media.push(matchMedia(rule.conditionText).matches);
        if (rule.cssRules) read(rule.cssRules);
      }
    };
    for (const sheet of [...document.styleSheets, ...document.adoptedStyleSheets]) {
      if (sheet.media.length) media.push(matchMedia(sheet.media.mediaText).matches);
      try { read(sheet.cssRules); } catch (_) {}
    }
    let active = document.activeElement;
    while (active?.shadowRoot?.activeElement) active = active.shadowRoot.activeElement;
    return {layout: JSON.stringify([layout, innerWidth, innerHeight, media]), active: active ? idOf(active) : null,
      viewport: [document.documentElement?.clientWidth ?? innerWidth, document.documentElement?.clientHeight ?? innerHeight]};
  }

  function node(id) {
    return id === 0 ? document : nodes.get(id)?.deref() ?? null;
  }

  function idOf(node) {
    return ids.get(node) ?? null;
  }

  function identify(node) {
    let id = ids.get(node);
    if (id === undefined) {
      id = nextId++;
      ids.set(node, id);
      nodes.set(id, new WeakRef(node));
      reclaimed.register(node, id);
    }
    return id;
  }

  function included(node) {
    return node.nodeType === Node.ELEMENT_NODE || node.nodeType === Node.TEXT_NODE;
  }

  function shownValue(node, value) {
    return value && node instanceof HTMLInputElement && node.type === 'password'
      ? hiddenValue : value.toWellFormed();
  }

  function attributeValue(node, namespace, name, value) {
    return value === null ? null
      : (!namespace && name === 'value' ? shownValue(node, value) : value.toWellFormed());
  }

  function properties(node) {
    const value = {};
    if (typeof node.value === 'string') value.value = shownValue(node, node.value);
    if (typeof node.checked === 'boolean') value.checked = node.checked;
    if (typeof node.selectedIndex === 'number') value.selectedIndex = node.selectedIndex;
    if (node instanceof HTMLSelectElement && node.multiple) {
      value.selectedIndexes = Array.from(node.selectedOptions, option => option.index);
    }
    if (typeof node.open === 'boolean') value.open = node.open;
    if (node instanceof HTMLSlotElement) {
      value.assigned = node.assignedNodes({flatten: true}).filter(included).map(identify);
    }
    return value;
  }

  function attrKey(namespace, name) {
    return (namespace ? '{' + namespace + '}' + name : name).toWellFormed();
  }

  function snapshot(node, id) {
    if (node.nodeType === Node.TEXT_NODE) return {id, k: 'text', text: node.data.toWellFormed(), kids: []};
    if (node.nodeType !== Node.ELEMENT_NODE) return {id, k: 'shadow', kids: []};
    return {
      id, k: 'el', tag: node.localName.toWellFormed(), kids: [],
      attrs: Object.fromEntries(Array.from(node.attributes,
        attr => [attrKey(attr.namespaceURI, attr.localName),
          attributeValue(node, attr.namespaceURI, attr.localName, attr.value)])),
      ...properties(node),
    };
  }

  function readTree(roots, maxNodes, history) {
    const nodes = [];
    const rootIds = [];
    const stack = roots.slice().reverse().map(node => ({node}));
    let nodes_left = 0;
    while (stack.length) {
      const {node, parent, shadow} = stack.pop();
      const root = node.nodeType === Node.ELEMENT_NODE && node.shadowRoot;
      const children = history?.get(node) ?? node.childNodes;
      let value;
      if (nodes.length === maxNodes) {
        nodes_left++;
      } else {
        value = snapshot(node, identify(node));
        nodes.push(value);
        if (!parent) rootIds.push(value.id);
        else if (shadow) parent.shadow = value.id;
        else parent.kids.push(value.id);
      }
      if (root && (!history || (observed.has(root) && !fresh.has(root)))) {
        stack.push({node: root, parent: value, shadow: true});
      }
      for (let index = children.length - 1; index >= 0; index--) {
        if (included(children[index])) stack.push({node: children[index], parent: value});
      }
    }
    return {roots: rootIds, nodes, nodes_left};
  }

  function dump(maxNodes = nodeBudget) {
    flush();
    scan(document);
    return {doc, seq, url: location.href.toWellFormed(), title: document.title.toWellFormed(),
      ...readTree(Array.from(document.childNodes).filter(included), maxNodes)};
  }

  function facts(ids) {
    return ids.flatMap(id => {
      const element = node(id);
      if (element?.nodeType !== Node.ELEMENT_NODE || !element.isConnected) return [];
      const style = getComputedStyle(element);
      const {x, y, width, height} = element.getBoundingClientRect();
      return [{id, display: style.display.toWellFormed(), visibility: style.visibility.toWellFormed(),
        content_visibility: style.contentVisibility.toWellFormed(), rect: {x, y, width, height},
        inert: element.hasAttribute('inert'), hidden: element.hasAttribute('hidden')}];
    });
  }

  function schedule() {
    if (timer === undefined) {
      timer = setTimeout(drain, Math.max(0, interval - (performance.now() - last)));
    }
  }

  function append(item) {
    if (!overflow) {
      queue.push(item);
      if (queue.length > maxRecords) {
        overflow = true;
        queue = [];
      }
    }
    schedule();
  }

  function observe(root) {
    if (observed.has(root)) return;
    observed.add(root);
    if (root !== document) fresh.add(root);
    roots.add(identify(root));
    observer.observe(root, {subtree: true, childList: true, attributes: true, characterData: true});
    for (const type of ['input', 'change', 'toggle', 'slotchange']) root.addEventListener(type, onProp, true);
  }

  function onProp(event) {
    const target = event.composedPath()[0];
    if (target?.nodeType !== Node.ELEMENT_NODE || target.getRootNode() !== event.currentTarget) return;
    const fields = properties(target);
    if (!Object.keys(fields).length) return;
    collect(observer.takeRecords());
    const id = identify(target);
    if (controls.has(id)) controls.set(id, fields);
    append({propTarget: target, record: {t: 'prop', id, ...fields}});
  }

  const controlTags = new Set(['input', 'textarea', 'select', 'details', 'dialog']);
  function scan(root, restartLate = false) {
    const todo = [root];
    while (todo.length) {
      const node = todo.pop();
      if (node.nodeType === Node.ELEMENT_NODE) {
        if (controlTags.has(node.localName)) {
          const id = identify(node);
          if (!controls.has(id)) controls.set(id, properties(node));
        }
        const shadow = node.shadowRoot;
        if (shadow) {
          if (observed.has(shadow)) todo.push(shadow);
        } else if (node.localName.includes('-') && (restartLate || !late.has(identify(node)))) {
          late.set(identify(node), null);
        }
      }
      for (let child = node.lastElementChild; child; child = child.previousElementSibling) {
        todo.push(child);
      }
    }
    if (late.size || controls.size) schedule();
  }

  function checkControls() {
    for (const [id, previous] of controls) {
      const control = node(id);
      if (!control?.isConnected) {
        controls.delete(id);
        continue;
      }
      const fields = properties(control);
      if (JSON.stringify(fields) !== JSON.stringify(previous)) {
        controls.set(id, fields);
        append({propTarget: control, record: {t: 'prop', id, ...fields}});
      }
    }
  }

  function checkLate() {
    const now = performance.now();
    for (const [id, until] of late) {
      const host = node(id);
      if (!host?.isConnected) {
        late.delete(id);
      } else if (host.shadowRoot) {
        late.delete(id);
        if (!observed.has(host.shadowRoot)) sweepShadows(host);
      } else if (host.matches(':defined')) {
        if (until === null) late.set(id, now + 1_000);
        else if (now >= until) late.delete(id);
      }
    }
  }

  function sweepShadows(root) {
    const todo = [root];
    while (todo.length) {
      const tree = todo.pop();
      const walker = document.createTreeWalker(tree, NodeFilter.SHOW_ELEMENT);
      let host = tree.nodeType === Node.ELEMENT_NODE ? tree : walker.nextNode();
      for (; host; host = walker.nextNode()) {
        const shadow = host.shadowRoot;
        if (!shadow) continue;
        if (!observed.has(shadow)) {
          observe(shadow);
          scan(shadow);
        }
        todo.push(shadow);
      }
    }
  }

  function collect(mutations) {
    for (const mutation of mutations) {
      if (mutation.type === 'childList') {
        for (const child of mutation.addedNodes) {
          if (child.nodeType === Node.ELEMENT_NODE) scan(child, true);
        }
      }
      append({mutation});
    }
  }

  const observer = new MutationObserver(collect);

  function changeChildren(list, mutation, backward) {
    const stay = mutation.nextSibling ? list.indexOf(mutation.nextSibling) : list.length;
    const remove = backward ? mutation.addedNodes : mutation.removedNodes;
    const add = backward ? mutation.removedNodes : mutation.addedNodes;
    const start = stay - remove.length;
    if (start < 0) throw new RangeError('missing child-list anchor');
    list.splice(start, remove.length, ...add);
    return start;
  }

  function historicalChildren(queue) {
    const history = new Map();
    for (let i = queue.length - 1; i >= 0; i--) {
      const mutation = queue[i].mutation;
      if (mutation?.type !== 'childList') continue;
      let children = history.get(mutation.target);
      if (!children) {
        children = Array.from(mutation.target.childNodes);
        history.set(mutation.target, children);
      }
      changeChildren(children, mutation, true);
    }
    return history;
  }

  function subtree(node, history) {
    const {roots, nodes, nodes_left} = readTree([node], nodeBudget, history);
    if (nodes_left) throw new RangeError('oversize subtree');
    return {root: roots[0], nodes};
  }

  function recordFor(entry, history) {
    if (entry.record) {
      const {record, propTarget} = entry;
      if (typeof record.value === 'string') record.value = shownValue(propTarget, record.value);
      return record;
    }
    const {mutation} = entry;
    const {target} = mutation;
    switch (mutation.type) {
      case 'attributes': {
        const {attributeNamespace: ns, attributeName: name} = mutation;
        return {t: 'attr', id: identify(target), name: attrKey(ns, name),
          value: attributeValue(target, ns, name, target.getAttributeNS(ns, name))};
      }
      case 'characterData':
        return included(target) ? {t: 'text', id: identify(target), text: target.data.toWellFormed()} : null;
      case 'childList': {
        const list = history.get(target);
        const start = changeChildren(list, mutation, false);
        let before = start - 1;
        while (before >= 0 && !included(list[before])) before--;
        const added = Array.from(mutation.addedNodes).filter(included)
          .map(node => {
            if (node.nodeType === Node.ELEMENT_NODE) sweepShadows(node);
            return subtree(node, history);
          });
        const removed = Array.from(mutation.removedNodes).filter(included).map(identify);
        return added.length || removed.length ? {t: 'children', target: identify(target),
          added, removed, prev: before < 0 ? null : identify(list[before])} : null;
      }
      default:
        return null;
    }
  }

  function* batchRecords(entries) {
    const history = historicalChildren(entries);
    for (const entry of entries) {
      const record = recordFor(entry, history);
      if (record) yield record;
      const mutation = entry.mutation;
      if (mutation?.type === 'attributes' && !mutation.attributeNamespace &&
          mutation.attributeName === 'type' && mutation.target instanceof HTMLInputElement) {
        const target = mutation.target;
        const id = identify(target);
        yield {t: 'attr', id, name: 'value',
          value: attributeValue(target, null, 'value', target.getAttribute('value'))};
        yield {t: 'prop', id, ...properties(target)};
      }
    }
    for (const root of fresh) {
      let ancestor = root.host.getRootNode();
      while (ancestor instanceof ShadowRoot && !fresh.has(ancestor)) {
        ancestor = ancestor.host.getRootNode();
      }
      if (fresh.has(ancestor)) continue;
      yield {t: 'children', target: identify(root.host),
        added: [subtree(root)], removed: [], prev: null};
    }
  }

  function send() {
    const entries = queue;
    queue = [];
    const reset = reason => binding(JSON.stringify({t: 'resync', doc, seq: ++seq, reason}));
    if (overflow) {
      overflow = false;
      reset('record_overflow');
      return true;
    }
    const urlChanged = lastUrl !== location.href;
    if (!entries.length && !fresh.size && !urlChanged) return false;
    const prefix = JSON.stringify({t: 'batch', v: 1, doc, seq: seq + 1, url: location.href.toWellFormed(), title: document.title.toWellFormed()});
    let bytes = encoder.encode(prefix).length + 13;
    const records = [];
    try {
      for (const record of batchRecords(entries)) {
        if (records.length === maxRecords) return reset('record_overflow'), true;
        const json = JSON.stringify(record);
        bytes += encoder.encode(json).length + 1;
        if (bytes > maxBytes) {
          reset('byte_overflow');
          return true;
        }
        records.push(json);
      }
    } catch {
      reset('record_serialization');
      return true;
    }
    if (!records.length && !urlChanged) return false;
    lastUrl = location.href;
    seq++;
    binding(prefix.slice(0, -1) + ',"records":[' + records.join(',') + ']}');
    return true;
  }

  function flush() {
    return drain(true);
  }

  function drain(sweep = false) {
    clearTimeout(timer);
    timer = undefined;
    collect(observer.takeRecords());
    if (sweep) sweepShadows(document);
    checkLate();
    checkControls();
    clearTimeout(timer);
    timer = undefined;
    if (send()) last = performance.now();
    fresh.clear();
    if (late.size || controls.size) timer = setTimeout(drain, interval);
    return seq;
  }

  function stop() {
    clearTimeout(timer);
    observer.disconnect();
    removeEventListener('resize', layoutChanged);
    document.removeEventListener('load', sheetLoaded, true);
    for (const id of roots) {
      const root = node(id);
      for (const type of ['input', 'change', 'toggle', 'slotchange']) root?.removeEventListener(type, onProp, true);
    }
    delete globalThis[key];
  }

  globalThis[key] = {dump, facts, flush, node, idOf, doc, stop, environment};
  addEventListener('resize', layoutChanged);
  document.addEventListener('load', sheetLoaded, true);
  observe(document);
  sweepShadows(document);
  fresh.clear();
  scan(document);
  binding(JSON.stringify({t: 'hello', v: 1, doc, seq, url: location.href.toWellFormed(), title: document.title.toWellFormed()}));
})();
