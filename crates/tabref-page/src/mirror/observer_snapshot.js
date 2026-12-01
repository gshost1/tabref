  function shownValue(node, value) {
    const facts = secretFacts(node);
    if (secretInputTypes.includes(facts.inputType)) passwordFields.add(node);
    const secret = passwordFields.has(node) ||
      (facts.inputType !== null && facts.autocomplete?.toLowerCase().split(/[\t\n\f\r ]+/).includes(secretAutocomplete)) ||
      (facts.textSecurity?.trim() && facts.textSecurity.trim().toLowerCase() !== 'none');
    return value && secret ? hiddenValue : value.toWellFormed();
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
    if (node instanceof HTMLLabelElement && node.control && !node.contains(node.control)) {
      value.forwardingLabel = true;
    }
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

  const sentFacts = new WeakMap();
  let trackFacts = false;
  let visibilityCursor = 0;
  let uncheckedVisibility = 0;
  let visibilityRemaining = null;
  let visibilityStyle = '';
  let checkedEnvironment;
  let checkedSeq;
  let checkedAnimations = 0;
  let hasInvalidation = false;
  const mediaQueries = new Map();
  const visibilityEvents = ['scroll', 'input', 'change', 'pointerover', 'pointerout', 'pointerdown', 'pointerup',
    'focusin', 'focusout', 'animationstart', 'animationend', 'animationcancel',
    'transitionrun', 'transitionend', 'transitioncancel', 'fullscreenchange', 'toggle',
    'popstate', 'hashchange'];

  function invalidated() {
    hasInvalidation = true;
    layoutChanged();
  }

  function sheetLoaded(event) {
    if (event.target?.localName === 'link' || event.target?.localName === 'img') layoutChanged();
  }

  function watchPage(start) {
    const method = start ? 'addEventListener' : 'removeEventListener';
    globalThis[method]('resize', layoutChanged);
    for (const type of visibilityEvents) globalThis[method](type, layoutChanged, true);
    document[method]('load', sheetLoaded, true);
    document.fonts?.[method]('loadingdone', layoutChanged);
    document[method](invalidation, invalidated, true);
    document.dispatchEvent(new Event(invalidation + (start ? ':ready' : ':stop')));
    if (!start) {
      for (const query of mediaQueries.values()) query.removeEventListener('change', layoutChanged);
    }
  }

  function mediaMatches() {
    const current = new Set();
    const matches = [];
    const read = text => {
      current.add(text);
      let query = mediaQueries.get(text);
      if (!query) {
        query = matchMedia(text);
        query.addEventListener('change', layoutChanged);
        mediaQueries.set(text, query);
      }
      matches.push(query.matches);
    };
    const readRules = rules => {
      for (const rule of rules) {
        if (rule instanceof CSSMediaRule) read(rule.conditionText);
        if (rule.cssRules) readRules(rule.cssRules);
      }
    };
    for (const sheet of [...document.styleSheets, ...document.adoptedStyleSheets]) {
      if (sheet.media.length) read(sheet.media.mediaText);
      try { readRules(sheet.cssRules); } catch (_) {}
    }
    for (const [text, query] of mediaQueries) {
      if (current.has(text)) continue;
      query.removeEventListener('change', layoutChanged);
      mediaQueries.delete(text);
    }
    return matches;
  }

  function visibilityStyleState(layout) {
    const sheets = [];
    for (const id of roots) {
      const root = node(id);
      if (!root || (root !== document && !root.host.isConnected)) continue;
      const owned = root.styleSheets ?? Array.from(root.querySelectorAll('style,link'), el => el.sheet).filter(Boolean);
      for (const sheet of [...owned, ...root.adoptedStyleSheets]) {
        let rules;
        try { rules = Array.from(sheet.cssRules, rule => rule.cssText); } catch (_) {}
        sheets.push([sheet.disabled, sheet.media.mediaText, rules]);
      }
    }
    return JSON.stringify([layout, location.href, sheets]);
  }

  function signature() {
    return JSON.stringify([layout, location.href, innerWidth, innerHeight, document.styleSheets.length,
      document.adoptedStyleSheets.length, idOf(document.activeElement)]);
  }

  function lookCoverage() {
    const records = observer.takeRecords();
    if (records.length) collect(records);
    if (!hasInvalidation ||
        queue.length || overflow || fresh.size || checkedSeq !== seq ||
        checkedAnimations || uncheckedVisibility || signature() !== checkedEnvironment) {
      const [nextSeq, skipped] = flushCoverage();
      return [nextSeq, skipped, true];
    }
    return [seq, 0, false];
  }

  function visibilityFacts(element) {
    const style = getComputedStyle(element);
    return [style.display, style.visibility, style.contentVisibility, element.hasAttribute('hidden')];
  }

  function sweepFacts() {
    const changed = [];
    uncheckedVisibility = 0;
    if (!trackFacts) return changed;
    const style = visibilityStyleState(environment().layout);
    if (style !== visibilityStyle) {
      visibilityRemaining = null;
      visibilityStyle = style;
    }
    const lists = [];
    let total = 0;
    for (const id of roots) {
      const root = node(id);
      if (!root || (root !== document && !root.host.isConnected)) continue;
      const elements = root.querySelectorAll('*');
      lists.push(elements);
      total += elements.length;
    }
    const checked = Math.min(total, 6_000);
    const check = (from, to) => {
      let offset = 0;
      for (const elements of lists) {
        for (let i = Math.max(0, from - offset); i < Math.min(elements.length, to - offset); i++) {
          const element = elements[i];
          const next = visibilityFacts(element);
          const previous = sentFacts.get(element);
          if (!previous) continue;
          if (next.some((value, i) => value !== previous[i])) {
            sentFacts.set(element, next);
            changed.push([idOf(element), ...next]);
          }
        }
        offset += elements.length;
      }
    };
    const start = total ? visibilityCursor % total : 0;
    check(start, Math.min(total, start + checked));
    check(0, Math.max(0, start + checked - total));
    visibilityCursor = start + checked;
    visibilityRemaining = Math.max(0, (visibilityRemaining ?? total) - checked);
    uncheckedVisibility = visibilityRemaining;
    return changed;
  }

  function facts(ids) {
    if (!trackFacts) checkedEnvironment = undefined;
    trackFacts = true;
    return ids.flatMap(id => {
      const element = node(id);
      if (element?.nodeType !== Node.ELEMENT_NODE || !element.isConnected) return [];
      const visibilityFactsForElement = visibilityFacts(element);
      sentFacts.set(element, visibilityFactsForElement);
      const [display, visibility, content_visibility, hidden] = visibilityFactsForElement;
      const {x, y, width, height} = element.getBoundingClientRect();
      return [{id, display, visibility, content_visibility, rect: {x, y, width, height},
        inert: element.hasAttribute('inert'), hidden}];
    });
  }
