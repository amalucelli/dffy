// Turns the generated reference tables of docs/config.md and docs/keys.md
// (first column `Key` or `Action`, each row one name in code) into a section
// per name: the name as a heading, the middle columns as short facts, and the
// last column as prose. A five-column table squeezes its descriptions into a
// narrow column; as headings, every name gets an anchor and a place in the
// page's table of contents. Other tables stay tables.

const text = (node) => (node.type === 'text' ? node.value : (node.children ?? []).map(text).join(''));
const el = (tagName, properties, children) => ({ type: 'element', tagName, properties, children });
const kids = (node, tag) => (node.children ?? []).filter((c) => c.type === 'element' && c.tagName === tag);
const rowsOf = (table, section) => kids(table, section).flatMap((s) => kids(s, 'tr'));

export function referenceTables() {
  return {
    name: 'reference-tables',
    element: {
      filter: ['table'],
      visit(table, ctx) {
        const [head] = rowsOf(table, 'thead');
        const body = rowsOf(table, 'tbody');
        if (!head || !body.length) return;
        const titles = kids(head, 'th').map((th) => text(th).trim());
        if (!['Key', 'Action'].includes(titles[0]) || titles.at(-1) !== 'Description') return;
        const named = body.every((tr) => {
          const first = kids(tr, 'td')[0];
          const parts = (first?.children ?? []).filter((c) => c.type !== 'text' || c.value.trim());
          return parts.length === 1 && parts[0].tagName === 'code';
        });
        if (!named) return;
        const sections = body.map((tr) => {
          const cells = kids(tr, 'td');
          const facts = cells.slice(1, -1).flatMap((cell, i) =>
            text(cell).trim() ? [el('div', {}, [el('dt', {}, [{ type: 'text', value: titles[i + 1] }]), el('dd', {}, cell.children)])] : [],
          );
          // A level below any group heading the table sits under (keys.md's
          // ### Navigation), so the table of contents can tell them apart.
          return el('section', { className: ['ref'] }, [
            el('h4', {}, cells[0].children),
            ...(facts.length ? [el('dl', {}, facts)] : []),
            el('p', {}, cells.at(-1).children),
          ]);
        });
        ctx.replaceNode(table, el('div', { className: ['refs'] }, sections));
      },
    },
  };
}
