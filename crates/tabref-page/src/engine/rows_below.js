function () {
  const list = this;
  const tag = list.localName;
  const rows = tag === 'table' ? [...list.rows] :
    [...list.children].filter(row => /^(li|dt|dd)$/.test(row.localName));
  if (!rows.length || list.getClientRects().length === 0) return null;
  const declared = Number(list.getAttribute('aria-rowcount') ?? rows[0].getAttribute('aria-setsize'));
  if (declared < 0 || declared > rows.length || rows.some((row, i) => {
    const position = row.getAttribute('aria-rowindex') ?? row.getAttribute('aria-posinset');
    return position !== null && Number(position) !== i + 1;
  })) return null;
  for (let box = list; box && box !== list.ownerDocument.scrollingElement;
       box = box.assignedSlot ?? box.parentElement ?? box.getRootNode().host) {
    if (!/^(auto|scroll|overlay)$/.test(getComputedStyle(box).overflowY) ||
        box.clientHeight === 0 || box.scrollHeight <= box.clientHeight) continue;
    const bottom = box.getBoundingClientRect().top + box.clientTop + box.clientHeight;
    return rows.filter(row => {
      const rect = row.getBoundingClientRect();
      return rect.height > 0 && rect.top >= bottom &&
        getComputedStyle(row).visibility === 'visible';
    }).length;
  }
  return null;
}
